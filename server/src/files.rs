use crate::{
    Error, Result, State, accounts,
    auth::User,
    full, hex,
    items::{self, Content, Item, New, check_name, free_name, path_of},
    news, now, random, versions,
};
use axum::{
    Form, Json,
    body::{Body, Bytes},
    extract::{Path as UrlPath, Query, Request, State as Ax},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use rusqlite::Connection;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tokio::{io::AsyncWriteExt, sync::mpsc};

/// Space always left free: a database with no room can no longer save anything.
const RESERVE: u64 = 100_000_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    name: String,
    parent_id: Option<String>,
    modified: Option<i64>,
    /// An existing file: the content sent becomes its new version, the old one stays in the history.
    replace: Option<String>,
}
/// Refuses in advance what would not fit on the disk.
pub fn room(state: &State, size: u64) -> Result<()> {
    if size.saturating_add(RESERVE) > fs4::available_space(&state.dir)? {
        return Err(io::Error::from(io::ErrorKind::StorageFull).into());
    }
    Ok(())
}
/// Dates a browser can represent, in milliseconds.
const DATES: std::ops::RangeInclusive<i64> = -8_640_000_000_000_000..=8_640_000_000_000_000;

pub fn date(ms: Option<i64>) -> i64 {
    ms.filter(|m| DATES.contains(m)).unwrap_or_else(now)
}

/// Deletes the unfinished upload if the connection drops or a step fails.
pub struct Partial(pub PathBuf);
impl Drop for Partial {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub async fn upload(Ax(state): Ax<State>, user: User, Query(q): Query<Upload>, headers: HeaderMap, body: Body) -> Result<Json<Item>> {
    let name = check_name(&q.name)?;
    let to = Arrival { name, parent: q.parent_id.as_deref(), replace: q.replace.as_deref(), modified: date(q.modified) };
    let (partial, content) = receive(&state, &user.id, &headers, body, &to).await?;
    Ok(Json(arrive(&state, &user.id, &partial.0, content, &to, |_, _| Ok(()))?))
}
/// Writes to disk a content sent in one go, after checking that it is allowed to arrive and has room.
pub async fn receive(state: &State, me: &str, headers: &HeaderMap, body: Body, to: &Arrival<'_>) -> Result<(Partial, Content)> {
    let announced: u64 = headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
    room(state, announced)?;
    {
        let db = state.db();
        accounts::allow(&db, &to.owner(&db, me)?, announced as i64)?;
    }
    let id = random::<16>();
    let partial = Partial(state.dir.join("uploads").join(&id));
    let mut file = tokio::fs::File::create(&partial.0).await?;
    let mut size = 0;
    let mut checked = 0;
    let mut hash = Sha256::new();
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| Error::new(StatusCode::BAD_REQUEST, "The upload was interrupted."))?;
        size += chunk.len() as i64;
        // The disk also fills up by other means: we check again along the way.
        if size - checked > 16_000_000 {
            checked = size;
            room(state, 0)?;
        }
        hash.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    file.sync_all().await?;

    if size < announced as i64 {
        return Err(Error::new(StatusCode::BAD_REQUEST, "The upload was interrupted."));
    }
    Ok((partial, Content { id, size, sha256: Some(hex(&hash.finalize())) }))
}

/// Where an uploaded file goes.
pub struct Arrival<'a> {
    pub name: &'a str,
    pub parent: Option<&'a str>,
    pub replace: Option<&'a str>,
    pub modified: i64,
}
impl Arrival<'_> {
    /// The file to replace, if it is still there and can be changed.
    fn old(&self, db: &Connection, me: &str) -> Option<Item> {
        let i = items::find(db, me, self.replace?).ok()?;
        (!i.folder && i.role >= items::Role::Edit && items::lineage(db, &i.id).is_ok_and(|p| !p.iter().any(|s| s.trashed))).then_some(i)
    }
    /// To be checked before receiving gigabytes.
    pub fn check(&self, db: &Connection, me: &str) -> Result<()> {
        self.owner(db, me).map(|_| ())
    }
    /// Who the content will belong to.
    pub fn owner(&self, db: &Connection, me: &str) -> Result<String> {
        match self.old(db, me) {
            Some(old) => Ok(old.owner_id),
            None => Ok(items::target(db, me, self.parent)?.owner),
        }
    }
}
/// Stores a complete content and makes it appear, all at once: `also` applies in the same transaction.
/// If it fails, the content goes back where it was.
pub fn arrive(state: &State, me: &str, from: &Path, content: Content, to: &Arrival, also: impl FnOnce(&Connection, &Item) -> Result<()>) -> Result<Item> {
    // Noted in `loose` during the move: an interruption at that moment leaves nothing behind.
    state.db().execute("INSERT INTO loose VALUES (?)", [&content.id])?;
    let path = path_of(&state.dir, &content.id);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::rename(from, &path)?;
    let done = (|| -> Result<(Item, Vec<String>)> {
        let mut db = state.db();
        let tx = db.transaction()?;
        let mut gone = vec![];
        let item = match to.old(&tx, me) {
            // The same content a second time: nothing more to keep.
            Some(old) if old.sha256 == content.sha256 && old.size == content.size => {
                tx.execute("UPDATE items SET modified = ? WHERE id = ?", rusqlite::params![to.modified, old.id])?;
                gone.push(content.id.clone());
                items::find(&tx, me, &old.id)?
            }
            Some(old) => {
                tx.execute("DELETE FROM loose WHERE id = ?", [&content.id])?;
                gone = versions::push(&tx, &state.dir, me, &old.id, &content, to.modified)?;
                accounts::allow(&tx, &old.owner_id, 0)?;
                news::record(&tx, me, "change", &old.id, None)?;
                items::find(&tx, me, &old.id)?
            }
            None => {
                tx.execute("DELETE FROM loose WHERE id = ?", [&content.id])?;
                let new = items::insert(&tx, me, New { id: &random::<16>(), parent: to.parent, name: to.name, modified: to.modified, content: Some(content.clone()) })?;
                accounts::allow(&tx, &new.owner_id, 0)?;
                news::record(&tx, me, "add", &new.id, None)?;
                new
            }
        };
        also(&tx, &item)?;
        tx.commit()?;
        Ok((item, gone))
    })();
    let (item, gone) = done.inspect_err(|_| {
        let _ = fs::rename(&path, from);
        let _ = state.db().execute("DELETE FROM loose WHERE id = ?", [&content.id]);
    })?;
    state.touch();
    items::erase(state, &gone)?;
    Ok(item)
}

pub fn escape(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
pub fn unescape(text: &str) -> String {
    let (b, mut out, mut n) = (text.as_bytes(), vec![], 0);
    while n < b.len() {
        let code = (b[n] == b'%').then(|| text.get(n + 1..n + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(code.unwrap_or(b[n]));
        n += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn disposition(kind: &str, name: &str) -> HeaderValue {
    HeaderValue::from_str(&format!("{kind}; filename*=UTF-8''{}", escape(name))).expect("ASCII only")
}

#[derive(Deserialize)]
pub struct Download {
    #[serde(default)]
    pub download: bool,
}
pub async fn download(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Query(q): Query<Download>, req: Request) -> Result<Response> {
    let item = items::readable(&state.db(), &user.id, &id)?;
    let content = item.content.ok_or_else(Error::missing)?;
    serve(&state, &item.name, &content, q.download, req).await
}
/// Sends a content. Permissions must already have been checked.
pub async fn serve(state: &State, name: &str, content: &str, download: bool, req: Request) -> Result<Response> {
    full::bring(state, content).await?;
    let path = path_of(&state.dir, content);
    if !path.is_file() {
        eprintln!("Missing content: {name} ({content})");
        return Err(Error::new(StatusCode::NOT_FOUND, "This file’s content can’t be found on the disk."));
    }
    // ServeFile handles partial reads, needed for videos and for resuming.
    let mut res = tower_http::services::ServeFile::new(path).try_call(req).await?.map(Body::new);
    dress(res.headers_mut(), name, download);
    Ok(res)
}
/// Type and precautions for a file sent to the browser, based on its name.
pub fn dress(h: &mut HeaderMap, name: &str, download: bool) {
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    // An uploaded file must never run as an Attic page.
    let shown = match (mime.type_().as_str(), mime.subtype().as_str()) {
        ("image" | "video" | "audio", _) | (_, "pdf") => Some(mime.essence_str().to_owned()),
        ("text", _) | (_, "json") => Some("text/plain; charset=utf-8".into()),
        _ => None,
    };
    let inline = shown.is_some() && !download;
    let mime = shown.and_then(|s| HeaderValue::from_str(&s).ok()).unwrap_or(HeaderValue::from_static("application/octet-stream"));
    if mime != "application/pdf" {
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"));
    }
    h.insert(header::CONTENT_TYPE, mime);
    h.insert(header::CONTENT_DISPOSITION, disposition(if inline { "inline" } else { "attachment" }, name));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
}

#[derive(Deserialize)]
pub struct Archive {
    pub ids: String,
}
enum Entry {
    Folder(String),
    File(String, String, i64),
}
/// A folder or a selection as a single .zip, made as it is being sent.
pub async fn archive(Ax(state): Ax<State>, user: User, Form(q): Form<Archive>) -> Result<Response> {
    let picked = {
        let db = state.db();
        q.ids.split(',').map(|id| items::readable(&db, &user.id, id)).collect::<Result<_>>()?
    };
    zip_of(&state, &user.id, picked)
}
/// Permissions on `picked` must already have been checked.
pub fn zip_of(state: &State, me: &str, picked: Vec<Item>) -> Result<Response> {
    let mut entries = vec![];
    let label = if picked.len() == 1 { picked[0].name.clone() } else { "Attic".into() };
    {
        let db = state.db();
        let mut names = HashSet::new();
        let mut stack = vec![];
        for item in picked {
            let name = free_name(&item.name, |n| Ok(names.contains(n)))?;
            names.insert(name.clone());
            stack.push((name, item));
        }
        while let Some((path, item)) = stack.pop() {
            if let Some(content) = item.content {
                entries.push(Entry::File(path, content, item.modified));
            } else {
                stack.extend(items::children(&db, me, &item)?.into_iter().map(|c| (format!("{path}/{}", c.name), c)));
                entries.push(Entry::Folder(path));
            }
        }
    }
    let (tx, rx) = mpsc::channel::<io::Result<Bytes>>(8);
    let state = state.clone();
    tokio::task::spawn_blocking(move || {
        let out = io::BufWriter::with_capacity(64 * 1024, Pipe(tx.clone()));
        if let Err(e) = write_zip(out, &state, entries) {
            // Cuts the download: an incomplete archive must not pass for a good one.
            let _ = tx.blocking_send(Err(e));
        }
    });
    Ok((
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("application/zip")),
            (header::CONTENT_DISPOSITION, disposition("attachment", &format!("{label}.zip"))),
        ],
        Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx)),
    )
        .into_response())
}
fn write_zip(out: impl Write, state: &State, entries: Vec<Entry>) -> io::Result<()> {
    let mut zip = zip::ZipWriter::new_stream(out);
    // Photos and videos are already compressed: they are stored without compressing again.
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
    for e in entries {
        match e {
            Entry::Folder(path) => zip.add_directory(path, options)?,
            Entry::File(path, id, modified) => {
                full::bring_blocking(state, &id).map_err(|e| io::Error::other(e.1))?;
                zip.start_file(path, dated(options, modified)?)?;
                io::copy(&mut fs::File::open(path_of(&state.dir, &id))?, &mut zip)?;
            }
        }
    }
    let mut out = zip.finish()?;
    out.flush()
}
/// Keeps the file's date: the one from the original format, plus a universal date that most tools read.
fn dated(options: zip::write::SimpleFileOptions, ms: i64) -> io::Result<zip::write::FullFileOptions<'static, 'static>> {
    let mut options = options.into_full_options();
    let seconds = ms.div_euclid(1000);
    if let Ok(s) = i32::try_from(seconds) {
        let mut extra = vec![1];
        extra.extend(s.to_le_bytes());
        options.add_extra_field(0x5455, extra, false)?;
    }
    let (y, m, d) = civil(seconds.div_euclid(86_400));
    let t = seconds.rem_euclid(86_400);
    let date = u16::try_from(y).ok().and_then(|y| zip::DateTime::from_date_and_time(y, m, d, (t / 3600) as u8, (t / 60 % 60) as u8, (t % 60) as u8).ok());
    Ok(options.last_modified_time(date.unwrap_or_default()))
}
/// Calendar day from the number of days since 1970 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month as u8, (doy - (153 * mp + 2) / 5 + 1) as u8)
}
/// `2026-12-26T09:30:00Z`
pub fn iso(ms: i64) -> String {
    let s = ms.div_euclid(1000);
    let (y, m, d) = civil(s.div_euclid(86_400));
    let t = s.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", t / 3600, t / 60 % 60, t % 60)
}
struct Pipe(mpsc::Sender<io::Result<Bytes>>);
impl Write for Pipe {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.blocking_send(Ok(Bytes::copy_from_slice(b))).map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Report {
    pub checked: usize,
    pub problems: Vec<String>,
}
/// Reads every file on disk again and compares its hash with the one from the upload.
pub fn verify(db: &Connection, dir: &Path) -> std::result::Result<Report, Box<dyn std::error::Error>> {
    let mut query = db.prepare(
        "SELECT content, name, size, sha256, EXISTS (SELECT 1 FROM remote r WHERE r.content = items.content) FROM items WHERE folder = 0
         UNION ALL SELECT v.id, i.name || ' (previous version)', v.size, v.sha256, 0 FROM versions v JOIN items i ON i.id = v.item_id
         ORDER BY name",
    )?;
    let mut rows = query.query([])?;
    let mut report = Report { checked: 0, problems: vec![] };
    while let Some(r) = rows.next()? {
        let (id, name, size, expected): (String, String, i64, Option<String>) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        // Kept elsewhere, with no copy here: nothing to read.
        if r.get(4)? && !path_of(dir, &id).exists() {
            continue;
        }
        report.checked += 1;
        let problem = match fs::File::open(path_of(dir, &id)) {
            Err(e) => Some(format!("can’t be read ({e})")),
            Ok(f) if f.metadata()?.len() != size as u64 => Some("different size".into()),
            Ok(mut f) => {
                let mut hash = Sha256::new();
                let mut buffer = vec![0; 1 << 20];
                loop {
                    match f.read(&mut buffer)? {
                        0 => break,
                        n => hash.update(&buffer[..n]),
                    }
                }
                expected.is_some_and(|e| e != hex(&hash.finalize())).then(|| "damaged content".into())
            }
        };
        report.problems.extend(problem.map(|p| format!("{name}: {p} [{id}]")));
    }
    Ok(report)
}
