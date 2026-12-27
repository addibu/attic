//! WebDAV: Attic as a drive in the file manager, or in a phone app.
//! People connect with an app password. Deleting moves to the trash, overwriting keeps the old version.
use crate::{
    Error, Result, State, accounts,
    auth::{Ip, User},
    files::{self, Arrival, escape, unescape},
    items::{self, Action, Copy, Item, New, Role},
    news, now, passwords, random,
};
use axum::{
    body::{Body, Bytes, to_bytes},
    extract::{Request, State as Ax},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use rusqlite::Connection;
use std::{
    collections::HashMap,
    fmt::Write,
    time::{Duration, Instant, UNIX_EPOCH},
};

const LOCK_TIME: Duration = Duration::from_secs(600);
const METHODS: &str = "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, PROPPATCH, MKCOL, COPY, MOVE, LOCK, UNLOCK";

/// What WebDAV asks us to remember, and which does not survive a restart.
#[derive(Default)]
pub struct Desk {
    locks: HashMap<String, Lock>,
    /// The Finder's "._x" and ".DS_Store" files: kept in memory for it, never stored among the real ones.
    ghosts: HashMap<(String, String), Bytes>,
}
struct Lock {
    token: String,
    until: Instant,
    /// Also applies to what the folder contains.
    deep: bool,
}

enum Node {
    Root,
    /// A folder that does not exist in Attic: it gathers what others share.
    Shared,
    Item(Box<Item>),
}
impl Node {
    fn folder(&self) -> bool {
        !matches!(self, Node::Item(i) if !i.folder)
    }
}

/// macOS and Windows do not write accents the same way.
fn same(text: &str) -> String {
    icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(text).into_owned()
}
fn ghost(name: &str) -> bool {
    name.starts_with("._") || name == ".DS_Store"
}
/// `/dav/Photos/café.jpg` → `["Photos", "café.jpg"]`.
fn steps(path: &str) -> Result<Vec<String>> {
    let rest = path.strip_prefix("/dav").filter(|r| r.is_empty() || r.starts_with('/')).ok_or_else(Error::missing)?;
    let all: Vec<String> = rest.split('/').filter(|s| !s.is_empty()).map(|s| same(&unescape(s))).collect();
    if all.iter().any(|s| s == "." || s == ".." || s.contains('/')) { Err(Error::missing()) } else { Ok(all) }
}
fn href(steps: &[String], folder: bool) -> String {
    let mut out = String::from("/dav");
    for s in steps {
        out.push('/');
        out += &escape(s);
    }
    if folder {
        out.push('/');
    }
    out
}

fn content(db: &Connection, me: &str, node: &Node) -> Result<Vec<(String, Node)>> {
    let named = |i: Item| (i.name.clone(), Node::Item(Box::new(i)));
    Ok(match node {
        Node::Root => {
            let (mine, given) = items::roots(db, me)?;
            let mut all: Vec<_> = mine.into_iter().map(named).collect();
            if !given.is_empty() {
                let name = items::free_name("Shared with me", |n| Ok(all.iter().any(|(x, _)| same(x) == same(n))))?;
                all.push((name, Node::Shared));
            }
            all
        }
        Node::Shared => {
            let mut all: Vec<(String, Node)> = vec![];
            // Two people may share the same name: the order is fixed, so that "(2)" always means the same one.
            for i in items::roots(db, me)?.1 {
                let name = items::free_name(&i.name, |n| Ok(all.iter().any(|(x, _)| same(x) == same(n))))?;
                all.push((name, Node::Item(Box::new(i))));
            }
            all
        }
        Node::Item(i) if i.folder => items::children(db, me, i)?.into_iter().map(named).collect(),
        Node::Item(_) => vec![],
    })
}
fn walk(db: &Connection, me: &str, steps: &[String]) -> Result<Option<Node>> {
    let mut node = Node::Root;
    for s in steps {
        match content(db, me, &node)?.into_iter().find(|(n, _)| same(n) == *s) {
            Some((_, next)) => node = next,
            None => return Ok(None),
        }
    }
    Ok(Some(node))
}
/// The folder to store into, and what already has that name there.
struct Spot {
    parent: Option<String>,
    name: String,
    old: Option<Item>,
}
fn spot(db: &Connection, me: &str, steps: &[String]) -> Result<Spot> {
    let refused = || Error::new(StatusCode::FORBIDDEN, "Nothing can be put here.");
    let (name, above) = steps.split_last().ok_or_else(refused)?;
    let parent = match walk(db, me, above)? {
        Some(Node::Root) => None,
        Some(Node::Item(i)) if i.folder => Some(i.id),
        // A shared file is changed where it is; nothing is added next to it.
        Some(Node::Shared) => match walk(db, me, steps)? {
            Some(Node::Item(i)) => return Ok(Spot { parent: None, name: i.name.clone(), old: Some(*i) }),
            _ => return Err(refused()),
        },
        _ => return Err(Error::new(StatusCode::CONFLICT, "This folder is no longer available.")),
    };
    let old = match walk(db, me, steps)? {
        Some(Node::Item(i)) => Some(*i),
        Some(_) => return Err(refused()),
        None => {
            items::target(db, me, parent.as_deref())?;
            None
        }
    };
    Ok(Spot { parent, name: items::check_name(name)?.to_owned(), old })
}

pub async fn handle(Ax(state): Ax<State>, Ip(ip): Ip, req: Request) -> Response {
    if req.method() == "OPTIONS" {
        // Windows asks this question before asking for a password.
        return ([("dav", "1, 2"), ("ms-author-via", "DAV"), ("allow", METHODS)], StatusCode::OK).into_response();
    }
    let user = match passwords::check(&state, ip, req.headers()) {
        Ok(Some(u)) => u,
        Ok(None) => return ask(Error::new(StatusCode::UNAUTHORIZED, "Sign in with an app password, created in Attic’s settings.")),
        Err(e) if e.0 == StatusCode::UNAUTHORIZED => return ask(e),
        Err(e) => return e.into_response(),
    };
    answer(&state, &user, req).await.unwrap_or_else(IntoResponse::into_response)
}
fn ask(e: Error) -> Response {
    ([(header::WWW_AUTHENTICATE, "Basic realm=\"Attic\", charset=\"UTF-8\"")], e).into_response()
}

async fn answer(state: &State, user: &User, req: Request) -> Result<Response> {
    let me = user.id.as_str();
    let steps = steps(req.uri().path())?;
    let method = req.method().as_str().to_owned();
    if steps.last().is_some_and(|n| ghost(n)) {
        return haunted(state, me, &method, steps, req).await;
    }
    match method.as_str() {
        "PROPFIND" => {
            let depth = req.headers().get("depth").and_then(|d| d.to_str().ok()).unwrap_or("1").to_owned();
            if depth == "infinity" {
                return Err(Error::new(StatusCode::FORBIDDEN, "List one folder at a time."));
            }
            let db = state.db();
            let node = walk(&db, me, &steps)?.ok_or_else(Error::missing)?;
            let mut xml = Xml::new();
            let place = place(state, &db, me)?;
            xml.entry(state, &steps, &node, place);
            if depth != "0" {
                for (name, child) in content(&db, me, &node)? {
                    let mut at = steps.clone();
                    at.push(name);
                    xml.entry(state, &at, &child, place);
                }
            }
            Ok(xml.end())
        }
        "GET" | "HEAD" => {
            let item = match walk(&state.db(), me, &steps)?.ok_or_else(Error::missing)? {
                Node::Item(i) if !i.folder => *i,
                _ => return Ok((StatusCode::OK, "Attic: WebDAV address. Open it with your file manager or a file app.\n").into_response()),
            };
            read(state, item, req).await
        }
        "PUT" => put(state, me, &steps, req).await,
        "MKCOL" => {
            if req.headers().get(header::CONTENT_LENGTH).is_some_and(|l| l != "0") {
                return Ok(StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response());
            }
            let mut db = state.db();
            let tx = db.transaction()?;
            let to = spot(&tx, me, &steps)?;
            if to.old.is_some() {
                return Ok(StatusCode::METHOD_NOT_ALLOWED.into_response());
            }
            free(state, &tx, req.headers(), to.parent.as_deref())?;
            let made = items::insert(&tx, me, New { id: &random::<16>(), parent: to.parent.as_deref(), name: &to.name, modified: now(), content: None })?;
            news::record(&tx, me, "add", &made.id, None)?;
            tx.commit()?;
            drop(db);
            state.touch();
            Ok(StatusCode::CREATED.into_response())
        }
        "DELETE" => {
            let item = real(&state.db(), me, &steps)?;
            free(state, &state.db(), req.headers(), Some(&item.id))?;
            items::apply(state, me, Action::Trash { ids: vec![item.id.clone()] })?;
            state.dav().locks.remove(&item.id);
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        "MOVE" | "COPY" => transfer(state, me, &steps, req).await,
        "LOCK" => lock(state, me, &steps, req).await,
        "UNLOCK" => {
            let item = real(&state.db(), me, &steps)?;
            let token = req.headers().get("lock-token").and_then(|t| t.to_str().ok()).unwrap_or_default();
            let mut desk = state.dav();
            if desk.locks.get(&item.id).is_some_and(|l| token.contains(&l.token)) {
                desk.locks.remove(&item.id);
                return Ok(StatusCode::NO_CONTENT.into_response());
            }
            Ok(StatusCode::CONFLICT.into_response())
        }
        "PROPPATCH" => {
            let headers = req.headers().clone();
            let body = to_bytes(req.into_body(), 100_000).await.map_err(|_| Error::new(StatusCode::BAD_REQUEST, "Invalid request."))?;
            let db = state.db();
            let node = walk(&db, me, &steps)?.ok_or_else(Error::missing)?;
            if let Node::Item(i) = &node {
                if i.role < Role::Edit {
                    return Err(items::read_only());
                }
                free(state, &db, &headers, Some(&i.id))?;
                // The date is the only property we keep. The others are accepted with no effect: File Explorer insists on them.
                if let Some(date) = date_in(&String::from_utf8_lossy(&body)) {
                    db.execute("UPDATE items SET modified = ? WHERE id = ?", rusqlite::params![date, i.id])?;
                    state.touch();
                }
            }
            let mut xml = Xml::new();
            let _ = write!(xml.0, "<D:response><D:href>{}</D:href><D:propstat><D:prop/><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>", href(&steps, node.folder()));
            Ok(xml.end())
        }
        _ => Ok(([(header::ALLOW, METHODS)], StatusCode::METHOD_NOT_ALLOWED).into_response()),
    }
}

/// An item that really exists: neither the root nor "Shared with me".
fn real(db: &Connection, me: &str, steps: &[String]) -> Result<Item> {
    match walk(db, me, steps)?.ok_or_else(Error::missing)? {
        Node::Item(i) => Ok(*i),
        _ => Err(Error::new(StatusCode::FORBIDDEN, "This folder can’t be changed.")),
    }
}
/// Refuses if other software has locked this item, or a folder above it.
fn free(state: &State, db: &Connection, headers: &HeaderMap, id: Option<&str>) -> Result<()> {
    let Some(id) = id else { return Ok(()) };
    let mut desk = state.dav();
    desk.locks.retain(|_, l| l.until > Instant::now());
    if desk.locks.is_empty() {
        return Ok(());
    }
    let known: Vec<&str> = headers.get_all("if").iter().filter_map(|v| v.to_str().ok()).collect();
    for (n, s) in items::lineage(db, id)?.iter().enumerate() {
        if desk.locks.get(&s.id).is_some_and(|l| (n == 0 || l.deep) && !known.iter().any(|k| k.contains(&l.token))) {
            return Err(Error::new(StatusCode::LOCKED, "This file is open in another program."));
        }
    }
    Ok(())
}

async fn read(state: &State, item: Item, mut req: Request) -> Result<Response> {
    let content = item.content.clone().ok_or_else(Error::missing)?;
    let tag = format!("\"{content}\"");
    let h = req.headers_mut();
    if h.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains(&tag)) {
        return Ok(([(header::ETAG, tag)], StatusCode::NOT_MODIFIED).into_response());
    }
    // Resuming a download: only if the content is still the same.
    if h.get(header::IF_RANGE).and_then(|v| v.to_str().ok()).is_some_and(|v| v != tag) {
        h.remove(header::RANGE);
    }
    for k in [header::IF_NONE_MATCH, header::IF_MODIFIED_SINCE, header::IF_MATCH, header::IF_UNMODIFIED_SINCE, header::IF_RANGE] {
        h.remove(k);
    }
    let mut res = files::serve(state, &item.name, &content, true, req).await?;
    res.headers_mut().insert(header::ETAG, HeaderValue::from_str(&tag).map_err(crate::internal)?);
    res.headers_mut().insert(header::LAST_MODIFIED, HeaderValue::from_str(&http_date(item.modified)).map_err(crate::internal)?);
    Ok(res)
}

async fn put(state: &State, me: &str, steps: &[String], req: Request) -> Result<Response> {
    let headers = req.headers().clone();
    let to = {
        let db = state.db();
        let to = spot(&db, me, steps)?;
        match &to.old {
            Some(o) if o.folder => return Ok(StatusCode::METHOD_NOT_ALLOWED.into_response()),
            Some(o) if o.role < Role::Edit => return Err(items::read_only()),
            Some(o) => free(state, &db, &headers, Some(&o.id))?,
            None => free(state, &db, &headers, to.parent.as_deref())?,
        }
        to
    };
    let given = |k: header::HeaderName| headers.get(k).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let current = to.old.as_ref().and_then(|o| o.content.as_ref()).map(|c| format!("\"{c}\""));
    let stale = given(header::IF_MATCH).is_some_and(|v| if v == "*" { current.is_none() } else { current.as_ref().is_none_or(|c| !v.contains(c)) })
        || given(header::IF_NONE_MATCH).is_some_and(|v| v == "*" && current.is_some());
    if stale {
        return Ok(StatusCode::PRECONDITION_FAILED.into_response());
    }
    let modified = headers.get("x-oc-mtime").and_then(|v| v.to_str().ok()?.parse::<f64>().ok()).map(|s| (s * 1000.) as i64);
    let arrival = Arrival { name: &to.name, parent: to.parent.as_deref(), replace: to.old.as_ref().map(|o| o.id.as_str()), modified: files::date(modified) };
    let (partial, content) = files::receive(state, me, &headers, req.into_body(), &arrival).await?;
    let item = files::arrive(state, me, &partial.0, content, &arrival, |_, _| Ok(()))?;
    let code = if to.old.is_some() { StatusCode::NO_CONTENT } else { StatusCode::CREATED };
    let mut res = code.into_response();
    res.headers_mut().insert(header::ETAG, HeaderValue::from_str(&format!("\"{}\"", item.content.unwrap_or_default())).map_err(crate::internal)?);
    if modified.is_some() {
        res.headers_mut().insert("x-oc-mtime", HeaderValue::from_static("accepted"));
    }
    Ok(res)
}

fn destination(headers: &HeaderMap) -> Result<Vec<String>> {
    let to = headers.get("destination").and_then(|v| v.to_str().ok()).ok_or_else(|| Error::new(StatusCode::BAD_REQUEST, "Invalid request."))?;
    let path = match to.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("/", |n| &rest[n..]),
        None => to,
    };
    steps(path)
}
async fn transfer(state: &State, me: &str, from: &[String], req: Request) -> Result<Response> {
    let headers = req.headers();
    let copy = req.method() == "COPY";
    let to = destination(headers)?;
    let (source, to) = {
        let db = state.db();
        let source = real(&db, me, from)?;
        if !copy {
            free(state, &db, headers, Some(&source.id))?;
        }
        let to = spot(&db, me, &to)?;
        free(state, &db, headers, to.old.as_ref().map(|o| o.id.as_str()).or(to.parent.as_deref()))?;
        (source, to)
    };
    // Changing only the case of a name, or its accents: the destination is already the item itself.
    let old = to.old.filter(|o| o.id != source.id);
    if old.is_some() && headers.get("overwrite").is_some_and(|o| o.as_bytes().eq_ignore_ascii_case(b"f")) {
        return Ok(StatusCode::PRECONDITION_FAILED.into_response());
    }
    let code = if old.is_some() { StatusCode::NO_CONTENT } else { StatusCode::CREATED };
    let (state, me) = (state.clone(), me.to_owned());
    tokio::task::spawn_blocking(move || -> Result<()> {
        let place = items::target(&state.db(), &me, to.parent.as_deref())?;
        let mut moving = source.id.clone();
        // From one person to another, the original stays in the first one's trash.
        let twin = copy || source.owner_id != place.owner;
        if twin {
            if !copy && !source.movable {
                return Err(items::read_only());
            }
            let made = items::copy_all(&state, &me, &Copy { ids: vec![source.id.clone()], parent_id: to.parent.clone() })?;
            moving = made.into_iter().find(|i| i.parent_id == to.parent).ok_or_else(Error::missing)?.id;
        }
        // Much software saves next to the file, then renames over it: the file keeps its history and its shares.
        let merged = match &old {
            Some(o) => items::supersede(&state, &me, &moving, &o.id)?,
            None => false,
        };
        if !merged {
            if let Some(o) = &old {
                items::apply(&state, &me, Action::Trash { ids: vec![o.id.clone()] })?;
            }
            if !twin && source.parent_id != to.parent {
                items::apply(&state, &me, Action::Move { ids: vec![moving.clone()], parent_id: to.parent.clone(), replace: vec![] })?;
            }
            items::apply(&state, &me, Action::Rename { id: moving, name: to.name })?;
        }
        if twin && !copy {
            items::apply(&state, &me, Action::Trash { ids: vec![source.id] })?;
        }
        Ok(())
    })
    .await
    .map_err(crate::internal)??;
    Ok(code.into_response())
}

async fn lock(state: &State, me: &str, steps: &[String], req: Request) -> Result<Response> {
    let headers = req.headers().clone();
    let deep = headers.get("depth").is_none_or(|d| d != "0");
    let body = to_bytes(req.into_body(), 100_000).await.map_err(|_| Error::new(StatusCode::BAD_REQUEST, "Invalid request."))?;
    let found = walk(&state.db(), me, steps)?;
    let (item, code) = match found {
        Some(Node::Item(i)) => (*i, StatusCode::OK),
        Some(_) => return Err(Error::new(StatusCode::FORBIDDEN, "This folder can’t be changed.")),
        None => {
            // Locking a free name creates an empty file: that is what the standard says.
            let to = spot(&state.db(), me, steps)?;
            let arrival = Arrival { name: &to.name, parent: to.parent.as_deref(), replace: None, modified: now() };
            let (partial, content) = files::receive(state, me, &HeaderMap::new(), Body::empty(), &arrival).await?;
            (files::arrive(state, me, &partial.0, content, &arrival, |_, _| Ok(()))?, StatusCode::CREATED)
        }
    };
    if item.role < Role::Edit {
        return Err(items::read_only());
    }
    free(state, &state.db(), &headers, Some(&item.id))?;
    let mut desk = state.dav();
    // No body: the lock we already hold is extended. `free` has checked that it really is ours.
    let (token, deep) = match desk.locks.get(&item.id) {
        Some(l) if body.is_empty() => (l.token.clone(), l.deep),
        None if body.is_empty() => return Ok(StatusCode::PRECONDITION_FAILED.into_response()),
        _ => (format!("opaquelocktoken:{}", random::<16>()), deep && item.folder),
    };
    desk.locks.insert(item.id.clone(), Lock { token: token.clone(), until: Instant::now() + LOCK_TIME, deep });
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:prop xmlns:D=\"DAV:\"><D:lockdiscovery>");
    active(&mut xml, &desk.locks[&item.id], steps, item.folder);
    xml += "</D:lockdiscovery></D:prop>";
    Ok((code, [("content-type", "application/xml; charset=utf-8".to_owned()), ("lock-token", format!("<{token}>"))], xml).into_response())
}
fn active(xml: &mut String, l: &Lock, steps: &[String], folder: bool) {
    let left = l.until.saturating_duration_since(Instant::now()).as_secs();
    let _ = write!(
        xml,
        "<D:activelock><D:locktype><D:write/></D:locktype><D:lockscope><D:exclusive/></D:lockscope><D:depth>{}</D:depth><D:timeout>Second-{left}</D:timeout><D:locktoken><D:href>{}</D:href></D:locktoken><D:lockroot><D:href>{}</D:href></D:lockroot></D:activelock>",
        if l.deep { "infinity" } else { "0" },
        l.token,
        href(steps, folder)
    );
}

async fn haunted(state: &State, me: &str, method: &str, steps: Vec<String>, req: Request) -> Result<Response> {
    let key = |s: &[String]| (me.to_owned(), s.join("/"));
    match method {
        "PUT" => {
            let bytes = to_bytes(req.into_body(), 2_000_000).await.unwrap_or_default();
            let mut desk = state.dav();
            if desk.ghosts.len() >= 500 {
                desk.ghosts.clear();
            }
            desk.ghosts.insert(key(&steps), bytes);
            Ok(StatusCode::CREATED.into_response())
        }
        "LOCK" => {
            let token = format!("opaquelocktoken:{}", random::<16>());
            let mut desk = state.dav();
            desk.ghosts.entry(key(&steps)).or_default();
            let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:prop xmlns:D=\"DAV:\"><D:lockdiscovery>");
            active(&mut xml, &Lock { token: token.clone(), until: Instant::now() + LOCK_TIME, deep: false }, &steps, false);
            xml += "</D:lockdiscovery></D:prop>";
            Ok(([("content-type", "application/xml; charset=utf-8".to_owned()), ("lock-token", format!("<{token}>"))], xml).into_response())
        }
        "UNLOCK" => Ok(StatusCode::NO_CONTENT.into_response()),
        _ => {
            let mut desk = state.dav();
            let bytes = desk.ghosts.get(&key(&steps)).cloned().ok_or_else(Error::missing)?;
            match method {
                "GET" => Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response()),
                "HEAD" => Ok(StatusCode::OK.into_response()),
                "DELETE" => {
                    desk.ghosts.remove(&key(&steps));
                    Ok(StatusCode::NO_CONTENT.into_response())
                }
                "MOVE" | "COPY" => {
                    let to = destination(req.headers())?;
                    if method == "MOVE" {
                        desk.ghosts.remove(&key(&steps));
                    }
                    desk.ghosts.insert(key(&to), bytes);
                    Ok(StatusCode::CREATED.into_response())
                }
                "PROPFIND" | "PROPPATCH" => {
                    let mut xml = Xml::new();
                    let _ = write!(
                        xml.0,
                        "<D:response><D:href>{}</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>{}</D:getcontentlength><D:getlastmodified>{}</D:getlastmodified></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
                        href(&steps, false),
                        bytes.len(),
                        http_date(now())
                    );
                    Ok(xml.end())
                }
                _ => Ok(StatusCode::METHOD_NOT_ALLOWED.into_response()),
            }
        }
    }
}

/// Bytes used and still free for this person.
fn place(state: &State, db: &Connection, me: &str) -> Result<(i64, i64)> {
    let used = accounts::used(db, me)?;
    let free = i64::try_from(fs4::available_space(&state.dir)?).unwrap_or(i64::MAX);
    let quota: Option<i64> = db.query_row("SELECT quota FROM users WHERE id = ?", [me], |r| r.get(0))?;
    Ok((used, quota.map_or(free, |q| (q - used).clamp(0, free))))
}

struct Xml(String);
impl Xml {
    fn new() -> Self {
        Xml("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:multistatus xmlns:D=\"DAV:\">".into())
    }
    fn entry(&mut self, state: &State, steps: &[String], node: &Node, (used, free): (i64, i64)) {
        let name = steps.last().map_or("Attic", String::as_str);
        let x = &mut self.0;
        let _ = write!(x, "<D:response><D:href>{}</D:href><D:propstat><D:prop><D:displayname>{}</D:displayname>", href(steps, node.folder()), plain(name));
        if node.folder() {
            let _ = write!(x, "<D:resourcetype><D:collection/></D:resourcetype><D:quota-used-bytes>{used}</D:quota-used-bytes><D:quota-available-bytes>{free}</D:quota-available-bytes>");
        } else {
            *x += "<D:resourcetype/>";
        }
        let (modified, added) = if let Node::Item(i) = node { (i.modified, i.added) } else { (0, 0) };
        let _ = write!(x, "<D:getlastmodified>{}</D:getlastmodified><D:creationdate>{}</D:creationdate>", http_date(modified), files::iso(added.max(0)));
        if let Node::Item(i) = node {
            if let Some(c) = &i.content {
                let mime = mime_guess::from_path(&i.name).first_or_octet_stream();
                let _ = write!(x, "<D:getcontentlength>{}</D:getcontentlength><D:getetag>\"{c}\"</D:getetag><D:getcontenttype>{}</D:getcontenttype>", i.size, plain(mime.essence_str()));
            }
            *x += "<D:supportedlock><D:lockentry><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype></D:lockentry></D:supportedlock><D:lockdiscovery>";
            if let Some(l) = state.dav().locks.get(&i.id).filter(|l| l.until > Instant::now()) {
                active(x, l, steps, i.folder);
            }
            *x += "</D:lockdiscovery>";
        }
        *x += "</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>";
    }
    fn end(mut self) -> Response {
        self.0 += "</D:multistatus>";
        (StatusCode::MULTI_STATUS, [(header::CONTENT_TYPE, "application/xml; charset=utf-8")], self.0).into_response()
    }
}
fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn http_date(ms: i64) -> String {
    // The format only has four digits for the year, and nothing before 1970.
    httpdate::fmt_http_date(UNIX_EPOCH + Duration::from_millis(ms.clamp(0, 253_402_300_799_000) as u64))
}
/// The modification date some software wants to keep, in a PROPPATCH request.
fn date_in(xml: &str) -> Option<i64> {
    for name in ["Win32LastModifiedTime", "getlastmodified"] {
        let Some(at) = xml.find(name) else { continue };
        let text = xml[at..].split_once('>')?.1.split('<').next()?.trim();
        if let Ok(t) = httpdate::parse_http_date(text) {
            return t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as i64);
        }
    }
    None
}
