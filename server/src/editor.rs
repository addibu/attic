//! Several people writing in the same text file. The server keeps the open text and the order of the changes;
//! each one is adjusted to those that arrived before it, so that everyone ends up with the same text.
//! Positions are counted in UTF-16 units, as in a browser.
use crate::{
    Error, Result, State,
    auth::User,
    files::{self, Arrival, Partial},
    full, hex,
    items::{self, Content, Item, Role},
    language::Language,
    now, random, versions,
};
use axum::{
    Json,
    extract::{Path as UrlPath, Query, State as Ax},
    http::{HeaderMap, StatusCode},
    response::sse::{Event, KeepAlive, Sse},
};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    convert::Infallible,
    fs,
    time::{Duration, Instant},
};
use tokio::sync::watch;

const LARGEST: i64 = 2_000_000;
/// Saves after this much quiet, or after `LATEST` at most.
const CALM: Duration = Duration::from_millis(1500);
const LATEST: Duration = Duration::from_secs(10);
/// One stretch of work gives one version per ten minutes, not one per save.
const SLICE: Duration = Duration::from_secs(600);

// ---------- Changes ----------

/// A sequence of: keep n characters, remove n, add some. In JSON: `[5, -2, "abc", 10]`.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Keep(usize),
    Cut(usize),
    Add(Vec<u16>),
}
pub type Op = Vec<Part>;
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum Wire {
    Count(i64),
    Text(String),
}
fn from_wire(w: Vec<Wire>) -> Op {
    let mut op = vec![];
    for p in w {
        add(&mut op, match p {
            Wire::Count(n) if n >= 0 => Part::Keep(n as usize),
            Wire::Count(n) => Part::Cut(n.unsigned_abs() as usize),
            Wire::Text(t) => Part::Add(t.encode_utf16().collect()),
        });
    }
    op
}
fn to_wire(op: &Op) -> Vec<Wire> {
    op.iter()
        .map(|p| match p {
            Part::Keep(n) => Wire::Count(*n as i64),
            Part::Cut(n) => Wire::Count(-(*n as i64)),
            Part::Add(t) => Wire::Text(String::from_utf16_lossy(t)),
        })
        .collect()
}
/// Adds a piece, merging those of the same kind.
fn add(op: &mut Op, p: Part) {
    match (op.last_mut(), p) {
        (_, Part::Keep(0) | Part::Cut(0)) => {}
        (_, Part::Add(t)) if t.is_empty() => {}
        (Some(Part::Keep(a)), Part::Keep(b)) | (Some(Part::Cut(a)), Part::Cut(b)) => *a += b,
        (Some(Part::Add(a)), Part::Add(b)) => a.extend(b),
        (_, p) => op.push(p),
    }
}
/// `None` if the change was not made for this text.
pub fn apply(text: &[u16], op: &Op) -> Option<Vec<u16>> {
    let (mut out, mut at) = (Vec::with_capacity(text.len()), 0usize);
    for p in op {
        match p {
            Part::Keep(n) => {
                out.extend_from_slice(text.get(at..at.checked_add(*n)?)?);
                at += n;
            }
            Part::Cut(n) => at = at.checked_add(*n).filter(|e| *e <= text.len())?,
            Part::Add(t) => out.extend_from_slice(t),
        }
    }
    (at == text.len()).then_some(out)
}
/// Two changes to the same text, made at the same time: returns each one adjusted to apply after the other.
/// At the same place, what `a` adds goes before what `b` adds.
pub fn transform(a: &Op, b: &Op) -> Option<(Op, Op)> {
    let (mut a, mut b) = (a.iter().cloned(), b.iter().cloned());
    let (mut x, mut y) = (a.next(), b.next());
    let (mut left, mut right) = (vec![], vec![]);
    loop {
        match (x.take(), y.take()) {
            (None, None) => return Some((left, right)),
            (Some(Part::Add(t)), other) => {
                add(&mut right, Part::Keep(t.len()));
                add(&mut left, Part::Add(t));
                (x, y) = (a.next(), other);
            }
            (other, Some(Part::Add(t))) => {
                add(&mut left, Part::Keep(t.len()));
                add(&mut right, Part::Add(t));
                (x, y) = (other, b.next());
            }
            (Some(p), Some(q)) => {
                let (Part::Keep(m) | Part::Cut(m), Part::Keep(n) | Part::Cut(n)) = (&p, &q) else { unreachable!() };
                let (m, n) = (*m, *n);
                let both = m.min(n);
                let (cut_a, cut_b) = (matches!(p, Part::Cut(_)), matches!(q, Part::Cut(_)));
                match (cut_a, cut_b) {
                    (false, false) => {
                        add(&mut left, Part::Keep(both));
                        add(&mut right, Part::Keep(both));
                    }
                    (true, false) => add(&mut left, Part::Cut(both)),
                    (false, true) => add(&mut right, Part::Cut(both)),
                    (true, true) => {}
                }
                let rest = |left: usize, cut: bool| if cut { Part::Cut(left) } else { Part::Keep(left) };
                x = if m > both { Some(rest(m - both, cut_a)) } else { a.next() };
                y = if n > both { Some(rest(n - both, cut_b)) } else { b.next() };
            }
            // The two are not about the same text.
            _ => return None,
        }
    }
}
/// The change that leads from one text to the other: what differs between the common start and end.
pub fn diff(from: &[u16], to: &[u16]) -> Op {
    let high = |c: u16| (0xd800..0xdc00).contains(&c);
    let short = from.len().min(to.len());
    let mut start = (0..short).take_while(|n| from[*n] == to[*n]).count();
    // Never cuts a character written as two units.
    if start > 0 && high(from[start - 1]) {
        start -= 1;
    }
    let mut end = (0..short - start).take_while(|n| from[from.len() - 1 - n] == to[to.len() - 1 - n]).count();
    if end > 0 && (0xdc00..0xe000).contains(&from[from.len() - end]) {
        end -= 1;
    }
    let mut op = vec![];
    add(&mut op, Part::Keep(start));
    add(&mut op, Part::Cut(from.len() - start - end));
    add(&mut op, Part::Add(to[start..to.len() - end].to_vec()));
    add(&mut op, Part::Keep(end));
    op
}

// ---------- Open texts ----------

pub type Desk = HashMap<String, Doc>;
pub struct Doc {
    /// Tells apart two successive openings of the same file: numbers start again from zero.
    session: String,
    text: Vec<u16>,
    ops: Vec<(String, Op)>,
    /// The content on disk this text is based on, and the number of changes already saved.
    base: String,
    base_text: Vec<u16>,
    saved: usize,
    style: Style,
    seats: BTreeMap<String, Seat>,
    /// The last person to have written.
    author: String,
    edited: Instant,
    waiting: Option<Instant>,
    /// The version saved by this stretch of work, and when its ten minutes started.
    own: Option<String>,
    slice: Instant,
    problem: Option<String>,
    empty_since: Instant,
    tick: watch::Sender<u64>,
}
struct Seat {
    user: String,
    name: String,
    /// Their last change received: the same one sent twice only counts once.
    last: i64,
    present: bool,
}
/// What was peculiar to the file, and which we give back to it.
#[derive(Clone, Copy, PartialEq)]
struct Style {
    bom: bool,
    crlf: bool,
}
fn decode(bytes: &[u8]) -> Option<(Vec<u16>, Style)> {
    let text = std::str::from_utf8(bytes).ok().filter(|t| !t.contains('\0'))?;
    let bom = text.starts_with('\u{feff}');
    let text = text.trim_start_matches('\u{feff}');
    let crlf = text.contains("\r\n");
    // A text field only knows "\n".
    Some((text.replace("\r\n", "\n").replace('\r', "\n").encode_utf16().collect(), Style { bom, crlf }))
}
fn encode(text: &[u16], s: Style) -> Vec<u8> {
    let text = String::from_utf16_lossy(text);
    let text = if s.crlf { text.replace('\n', "\r\n") } else { text };
    if s.bom { format!("\u{feff}{text}") } else { text }.into_bytes()
}
impl Doc {
    fn wake(&self) {
        self.tick.send_modify(|n| *n += 1);
    }
    /// Stores a change made to the text as it was at `rev`.
    fn take(&mut self, seat: &str, rev: usize, mut op: Op) -> Option<()> {
        for (_, done) in self.ops.get(rev..)? {
            op = transform(done, &op)?.1;
        }
        let text = apply(&self.text, &op)?;
        if text.len() as i64 > LARGEST {
            return None;
        }
        self.text = text;
        self.ops.push((seat.into(), op));
        self.edited = Instant::now();
        self.waiting.get_or_insert(self.edited);
        self.wake();
        Some(())
    }
}

fn writable(state: &State, me: &str, id: &str) -> Result<Item> {
    let i = items::readable(&state.db(), me, id)?;
    if i.role < Role::Edit { Err(items::read_only()) } else { Ok(i) }
}
fn not_text() -> Error {
    Error::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "This file isn’t text that Attic can edit.")
}
fn closed() -> Error {
    Error::new(StatusCode::CONFLICT, "This text was closed. It will reopen by itself.")
}
async fn load(state: &State, item: &Item) -> Result<(String, Vec<u16>, Style)> {
    let content = item.content.clone().ok_or_else(not_text)?;
    if item.size > LARGEST {
        return Err(Error::new(StatusCode::PAYLOAD_TOO_LARGE, "This text is over 2 MB: edit it on your computer."));
    }
    full::bring(state, &content).await?;
    let (text, style) = decode(&tokio::fs::read(items::path_of(&state.dir, &content)).await?).ok_or_else(not_text)?;
    Ok((content, text, style))
}

pub async fn open(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<Json<serde_json::Value>> {
    let item = writable(&state, &user.id, &id)?;
    let known = state.editor().contains_key(&id);
    let fresh = if known { None } else { Some(load(&state, &item).await?) };
    let mut desk = state.editor();
    if !desk.contains_key(&id) {
        // Closed while we were looking: the page asks again.
        let (base, text, style) = fresh.ok_or_else(closed)?;
        let doc = Doc {
            session: random::<8>(),
            base_text: text.clone(),
            text,
            ops: vec![],
            base,
            saved: 0,
            style,
            seats: BTreeMap::new(),
            author: user.id.clone(),
            edited: Instant::now(),
            waiting: None,
            own: None,
            slice: Instant::now(),
            problem: None,
            empty_since: Instant::now(),
            tick: watch::Sender::new(0),
        };
        desk.insert(id.clone(), doc);
        tokio::spawn(keep(state.clone(), id.clone()));
    }
    let doc = desk.get_mut(&id).ok_or_else(closed)?;
    let seat = random::<8>();
    doc.seats.insert(seat.clone(), Seat { user: user.id, name: user.name, last: 0, present: false });
    doc.empty_since = Instant::now();
    Ok(Json(json!({ "session": doc.session, "seat": seat, "rev": doc.ops.len(), "text": String::from_utf16_lossy(&doc.text) })))
}

#[derive(Deserialize)]
pub struct Change {
    session: String,
    seat: String,
    rev: usize,
    /// A number given by the page, always increasing.
    number: i64,
    op: Vec<Wire>,
}
pub async fn change(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Json(c): Json<Change>) -> Result<StatusCode> {
    writable(&state, &user.id, &id)?;
    let mut desk = state.editor();
    let doc = desk.get_mut(&id).filter(|d| d.session == c.session).ok_or_else(closed)?;
    let seat = doc.seats.get_mut(&c.seat).filter(|s| s.user == user.id).ok_or_else(closed)?;
    if c.number <= seat.last {
        return Ok(StatusCode::NO_CONTENT);
    }
    let last = std::mem::replace(&mut seat.last, c.number);
    if doc.take(&c.seat, c.rev, from_wire(c.op)).is_none() {
        doc.seats.get_mut(&c.seat).expect("checked").last = last;
        return Err(Error::new(StatusCode::BAD_REQUEST, "This change doesn’t match the text, or makes it too long."));
    }
    doc.author = user.id;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Listen {
    session: String,
    seat: String,
    rev: usize,
}
/// A person's seat, given back when their page closes.
struct Chair {
    state: State,
    id: String,
    session: String,
    seat: String,
}
impl Drop for Chair {
    fn drop(&mut self) {
        if let Some(d) = self.state.editor().get_mut(&self.id).filter(|d| d.session == self.session) {
            if let Some(s) = d.seats.get_mut(&self.seat) {
                s.present = false;
            }
            d.empty_since = Instant::now();
            d.wake();
        }
    }
}
/// Other people's changes, who is here and saves, as they happen.
pub async fn listen(Ax(state): Ax<State>, user: User, language: Language, headers: HeaderMap, UrlPath(id): UrlPath<String>, Query(l): Query<Listen>) -> Result<Sse<impl Stream<Item = std::result::Result<Event, Infallible>>>> {
    writable(&state, &user.id, &id)?;
    // After a dropped connection, the browser says where it was.
    let mut rev = headers.get("last-event-id").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(l.rev);
    let news = {
        let mut desk = state.editor();
        let doc = desk.get_mut(&id).filter(|d| d.session == l.session && rev <= d.ops.len()).ok_or_else(closed)?;
        doc.seats.get_mut(&l.seat).filter(|s| s.user == user.id).ok_or_else(closed)?.present = true;
        doc.wake();
        doc.tick.subscribe()
    };
    let chair = Chair { state: state.clone(), id: id.clone(), session: l.session, seat: l.seat };
    let mut status = String::new();
    let mut over = false;
    let stream = follow(move || {
        // Returns the next message to send, or nothing if we must wait.
        if over {
            return Next::End;
        }
        if writable(&chair.state, &user.id, &chair.id).is_err() {
            over = true;
            return Next::Send(Event::default().event("gone").data(""));
        }
        let desk = chair.state.editor();
        let Some(doc) = desk.get(&chair.id).filter(|d| d.session == chair.session) else {
            over = true;
            return Next::Send(Event::default().event("closed").data(""));
        };
        if let Some((seat, op)) = doc.ops.get(rev) {
            rev += 1;
            let data = json!({ "rev": rev, "mine": *seat == chair.seat, "op": to_wire(op) });
            return Next::Send(Event::default().event("change").id(rev.to_string()).data(data.to_string()));
        }
        let people: Vec<_> = doc.seats.iter().filter(|(k, s)| s.present && **k != chair.seat).map(|(_, s)| s.name.as_str()).collect();
        let data = json!({ "people": people, "saved": doc.saved, "problem": doc.problem.clone().map(|p| language.say(p)) }).to_string();
        if data != status {
            status.clone_from(&data);
            return Next::Send(Event::default().event("status").data(data));
        }
        Next::Wait
    }, news);
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}
enum Next {
    Send(Event),
    Wait,
    End,
}
/// Sends everything `next` has to say, then waits for the text to change.
fn follow(next: impl FnMut() -> Next + Send, news: watch::Receiver<u64>) -> impl Stream<Item = std::result::Result<Event, Infallible>> {
    futures_util::stream::unfold((next, news), |(mut next, mut news)| async move {
        loop {
            match next() {
                Next::Send(e) => return Some((Ok(e), (next, news))),
                Next::End => return None,
                // When nothing happens, checks from time to time that the person is still allowed to be here.
                Next::Wait => {
                    let _ = tokio::time::timeout(Duration::from_secs(20), news.changed()).await;
                }
            }
        }
    })
}

/// Saves an open text as work goes on, and closes it when nobody is left.
async fn keep(state: State, id: String) {
    let mut retry = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let (due, leave) = {
            let desk = state.editor();
            let Some(d) = desk.get(&id) else { return };
            let empty = !d.seats.values().any(|s| s.present) && d.empty_since.elapsed() > Duration::from_secs(5);
            let due = d.waiting.is_some_and(|w| empty || d.edited.elapsed() > CALM || w.elapsed() > LATEST);
            (due, empty && d.waiting.is_none() && d.empty_since.elapsed() > Duration::from_secs(30))
        };
        if leave {
            state.editor().remove(&id);
            return;
        }
        if !due || Instant::now() < retry {
            continue;
        }
        match save(&state, &id).await {
            Ok(true) => {}
            Ok(false) => {
                state.editor().remove(&id);
                return;
            }
            Err(e) => {
                // The text stays open: we try again, and the people present are told.
                retry = Instant::now() + Duration::from_secs(5);
                let mut desk = state.editor();
                if let Some(d) = desk.get_mut(&id) {
                    if !d.seats.values().any(|s| s.present) && d.empty_since.elapsed() > Duration::from_secs(3600) {
                        eprintln!("Text closed without being saved: {}", e.1);
                        desk.remove(&id);
                        return;
                    }
                    d.problem = Some(e.1);
                    d.wake();
                }
            }
        }
    }
}
/// Before the server stops: nothing that was written may be lost.
pub async fn save_all(state: &State) {
    let open: Vec<String> = state.editor().iter().filter(|(_, d)| d.waiting.is_some()).map(|(k, _)| k.clone()).collect();
    for id in open {
        if let Err(e) = save(state, &id).await {
            eprintln!("Text not saved: {}", e.1);
        }
    }
}
/// False if the file no longer exists or nobody here can write to it any more.
async fn save(state: &State, id: &str) -> Result<bool> {
    let (author, base) = {
        let desk = state.editor();
        let Some(d) = desk.get(id) else { return Ok(false) };
        (d.author.clone(), d.base.clone())
    };
    let Ok(item) = writable(state, &author, id) else { return Ok(false) };
    if item.content.as_deref() != Some(base.as_str()) {
        // The file changed by other means (upload, WebDAV…): that change enters the open text, like a person's.
        let other = load(state, &item).await;
        let mut desk = state.editor();
        let Some(d) = desk.get_mut(id) else { return Ok(false) };
        if let Ok((content, text, style)) = other {
            let op = diff(&d.base_text, &text);
            if !op.iter().all(|p| matches!(p, Part::Keep(_))) {
                d.take("", d.saved, op);
            }
            d.style = style;
            d.base = content;
            d.base_text = text;
        } else {
            // No longer a text: it stays in the history.
            d.base = item.content.clone().unwrap_or_default();
        }
        d.own = None;
    }
    let (rev, text, bytes) = {
        let desk = state.editor();
        let Some(d) = desk.get(id) else { return Ok(false) };
        (d.ops.len(), d.text.clone(), encode(&d.text, d.style))
    };
    let partial = Partial(state.dir.join("uploads").join(random::<16>()));
    fs::write(&partial.0, &bytes)?;
    fs::File::open(&partial.0)?.sync_all()?;
    let content = Content { id: random::<16>(), size: bytes.len() as i64, sha256: Some(hex(&Sha256::digest(&bytes))) };
    let to = Arrival { name: &item.name, parent: None, replace: Some(id), modified: now() };
    let new = files::arrive(state, &author, &partial.0, content, &to, |db, i| if i.id == id { items::readable(db, &author, id).map(|_| ()) } else { Err(Error::missing()) });
    let new = match new {
        Err(e) if e.0 == StatusCode::NOT_FOUND => return Ok(false),
        done => done?,
    };
    let old = {
        let mut desk = state.editor();
        let Some(d) = desk.get_mut(id) else { return Ok(false) };
        let before = std::mem::replace(&mut d.base, new.content.unwrap_or_default());
        d.base_text = text;
        d.saved = rev;
        d.waiting = (d.ops.len() > rev).then(Instant::now);
        d.problem = None;
        let intermediate = d.own.as_ref() == Some(&before) && d.slice.elapsed() < SLICE && before != d.base;
        if !intermediate {
            d.slice = Instant::now();
        }
        d.own = Some(d.base.clone());
        d.wake();
        intermediate.then_some(before)
    };
    if let Some(v) = old {
        versions::forget(state, id, &v)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn u(t: &str) -> Vec<u16> {
        t.encode_utf16().collect()
    }
    /// A sequence of numbers that is always the same, to replay a failure.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, below: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % below
        }
        fn op(&mut self, len: usize) -> Op {
            let (mut op, mut left) = (vec![], len);
            while left > 0 {
                let n = 1 + self.roll(left.min(4));
                match self.roll(4) {
                    0 => add(&mut op, Part::Cut(n)),
                    1 => {
                        add(&mut op, Part::Add(u(["a", "é", "👋", "\n"][self.roll(4)])));
                        continue;
                    }
                    _ => add(&mut op, Part::Keep(n)),
                }
                left -= n;
            }
            op
        }
    }
    #[test]
    fn everyone_ends_with_the_same_text() {
        let mut d = Dice(7);
        for _ in 0..5000 {
            let text: Vec<u16> = (0..d.roll(12)).map(|n| 97 + n as u16).collect();
            let (a, b) = (d.op(text.len()), d.op(text.len()));
            let (a2, b2) = transform(&a, &b).unwrap();
            let one = apply(&apply(&text, &a).unwrap(), &b2).unwrap();
            assert_eq!(one, apply(&apply(&text, &b).unwrap(), &a2).unwrap(), "{a:?} {b:?}");
        }
    }
    #[test]
    fn a_difference_never_splits_a_character() {
        for (a, b) in [("", "a"), ("a", ""), ("👋", "👍"), ("x👋y", "x👍y"), ("aaa", "aa"), ("ab", "ab"), ("👋👋", "👋"), ("café", "cafés")] {
            let op = diff(&u(a), &u(b));
            assert_eq!(apply(&u(a), &op).unwrap(), u(b));
            assert!(op.iter().all(|p| if let Part::Add(t) = p { String::from_utf16(t).is_ok() } else { true }), "{a} {b}");
        }
        assert!(apply(&u("abc"), &vec![Part::Keep(usize::MAX)]).is_none() && apply(&u("abc"), &vec![Part::Keep(2)]).is_none());
        assert!(transform(&vec![Part::Keep(2)], &vec![Part::Keep(3)]).is_none());
    }
    #[test]
    fn a_file_keeps_its_line_endings() {
        for t in ["a\r\nb\r\n", "\u{feff}a\nb", "a\nb"] {
            let (text, style) = decode(t.as_bytes()).unwrap();
            assert_eq!(encode(&text, style), t.as_bytes());
        }
        assert!(decode(b"a\0b").is_none() && decode(&[0xff, 0xfe]).is_none());
    }
}
