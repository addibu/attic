//! Uploads that resume after an interruption, using the open protocol tus 1.0.0 (https://tus.io).
//! Protocol extensions: creation, expiration, termination.
use crate::{
    Error, Result, State,
    auth::User,
    files::{Arrival, arrive, date, room},
    hex, internal,
    items::{Content, check_name},
    now, random,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path as UrlPath, Request, State as Ax},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, patch},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use futures_util::StreamExt;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncSeekExt, AsyncWriteExt},
    sync::Notify,
};

const VERSION: HeaderValue = HeaderValue::from_static("1.0.0");
const RESUMABLE: HeaderName = HeaderName::from_static("tus-resumable");
const OFFSET: HeaderName = HeaderName::from_static("upload-offset");
const LENGTH: HeaderName = HeaderName::from_static("upload-length");
const EXPIRES: HeaderName = HeaderName::from_static("upload-expires");
/// Outside the protocol: the file's id, once the upload is finished.
const ITEM: HeaderName = HeaderName::from_static("attic-item");

/// An abandoned upload is kept for a week.
const DAYS: i64 = 7;
/// The most that can be lost if the machine stops suddenly.
const SAVE_EVERY: i64 = 64_000_000;
/// A connection silent for this long is cut.
const SILENCE: Duration = Duration::from_secs(60);

pub type Slots = Mutex<HashMap<String, Arc<Slot>>>;
/// Only one at a time writes to an upload. `release` asks the previous one to make way:
/// after an interruption, the server may still believe a dead connection is alive.
#[derive(Default)]
pub struct Slot {
    /// Hash of the bytes already received, and their number. Computed again if missing.
    hash: tokio::sync::Mutex<(i64, Sha256)>,
    release: Notify,
}
fn slot(state: &State, id: &str) -> Arc<Slot> {
    state.uploads.lock().unwrap_or_else(|e| e.into_inner()).entry(id.into()).or_default().clone()
}

pub fn routes() -> Router<State> {
    Router::new()
        .route("/api/uploads", get(list).post(create).options(features))
        .route("/api/uploads/{id}", patch(receive).head(progress).delete(cancel))
        .layer(middleware::from_fn(protocol))
}
async fn protocol(req: Request, next: Next) -> Response {
    let ours = matches!(*req.method(), Method::GET | Method::OPTIONS);
    let mut res = if ours || req.headers().get(RESUMABLE) == Some(&VERSION) {
        next.run(req).await
    } else {
        let mut r = Error::new(StatusCode::PRECONDITION_FAILED, "Unsupported tus protocol version.").into_response();
        r.headers_mut().insert("tus-version", VERSION);
        r
    };
    res.headers_mut().insert(RESUMABLE, VERSION);
    res
}
async fn features() -> impl IntoResponse {
    (StatusCode::NO_CONTENT, [("tus-version", "1.0.0"), ("tus-extension", "creation,expiration,termination")])
}

struct Sending {
    id: String,
    name: String,
    parent: Option<String>,
    replace: Option<String>,
    modified: i64,
    size: i64,
    received: i64,
    expires: i64,
    item: Option<String>,
}
impl Sending {
    fn arrival(&self) -> Arrival<'_> {
        Arrival { name: &self.name, parent: self.parent.as_deref(), replace: self.replace.as_deref(), modified: self.modified }
    }
    fn file(&self, state: &State) -> PathBuf {
        path_of(state, &self.id)
    }
    fn reply(&self, code: StatusCode) -> Response {
        let mut res = code.into_response();
        let h = res.headers_mut();
        h.insert(OFFSET, self.received.into());
        h.insert(LENGTH, self.size.into());
        h.insert(EXPIRES, http_date(self.expires));
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Some(i) = self.item.as_deref().and_then(|i| HeaderValue::from_str(i).ok()) {
            h.insert(ITEM, i);
        }
        res
    }
}
fn path_of(state: &State, id: &str) -> PathBuf {
    state.dir.join("uploads").join(id)
}
fn http_date(ms: i64) -> HeaderValue {
    let when = std::time::UNIX_EPOCH + Duration::from_millis(ms.max(0) as u64);
    HeaderValue::from_str(&httpdate::fmt_http_date(when)).expect("ASCII only")
}
fn find(db: &Connection, me: &str, id: &str) -> Result<Sending> {
    db.query_row(
        "SELECT id, name, parent_id, replace_id, modified, size, received, expires, item_id FROM uploads WHERE id = ? AND user_id = ?",
        [id, me],
        |r| {
            Ok(Sending { id: r.get(0)?, name: r.get(1)?, parent: r.get(2)?, replace: r.get(3)?, modified: r.get(4)?, size: r.get(5)?, received: r.get(6)?, expires: r.get(7)?, item: r.get(8)? })
        },
    )
    .optional()?
    .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "This upload no longer exists."))
}

/// `key value-in-base64, key value…`
fn metadata(headers: &HeaderMap) -> Option<HashMap<String, String>> {
    let Some(raw) = headers.get("upload-metadata") else { return Some(HashMap::new()) };
    raw.to_str()
        .ok()?
        .split(',')
        .map(|pair| {
            let (key, value) = pair.trim().split_once(' ').unwrap_or((pair.trim(), ""));
            Some((key.to_owned(), String::from_utf8(BASE64_STANDARD.decode(value).ok()?).ok()?))
        })
        .collect()
}
fn number(headers: &HeaderMap, name: HeaderName) -> Result<i64> {
    let n = headers.get(&name).and_then(|v| v.to_str().ok()?.parse().ok()).filter(|n| *n >= 0);
    n.ok_or_else(|| Error(StatusCode::BAD_REQUEST, format!("Missing or invalid header {name}.")))
}

/// Announces an upload. Metadata: `filename`, and optionally `parentId`, `replace`, `modified` (milliseconds).
async fn create(Ax(state): Ax<State>, user: User, headers: HeaderMap) -> Result<Response> {
    let size = number(&headers, LENGTH)?;
    let mut meta = metadata(&headers).ok_or_else(|| Error::new(StatusCode::BAD_REQUEST, "Invalid Upload-Metadata header."))?;
    let mut take = |k: &str| meta.remove(k).filter(|v| !v.is_empty());
    let mut sending = Sending {
        id: random::<16>(),
        name: check_name(&take("filename").unwrap_or_default())?.to_owned(),
        parent: take("parentId"),
        replace: take("replace"),
        modified: date(take("modified").and_then(|m| m.parse().ok())),
        size,
        received: 0,
        expires: now() + DAYS * 86_400_000,
        item: None,
    };
    room(&state, size as u64)?;
    {
        let db = state.db();
        crate::accounts::allow(&db, &sending.arrival().owner(&db, &user.id)?, size)?;
        fs::File::create(sending.file(&state))?;
        db.execute(
            "INSERT INTO uploads (id, user_id, name, parent_id, replace_id, modified, size, expires) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![sending.id, user.id, sending.name, sending.parent, sending.replace, sending.modified, size, sending.expires],
        )?;
    }
    if size == 0 {
        finish(&state, &user.id, &mut sending, Sha256::new())?;
    }
    let mut res = sending.reply(StatusCode::CREATED);
    res.headers_mut().insert(header::LOCATION, HeaderValue::from_str(&format!("/api/uploads/{}", sending.id)).map_err(internal)?);
    Ok(res)
}

/// Where an upload stands: this is where the browser resumes.
async fn progress(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<Response> {
    find(&state.db(), &user.id, &id)?;
    let slot = slot(&state, &id);
    slot.release.notify_one();
    let _turn = slot.hash.lock().await;
    let sending = find(&state.db(), &user.id, &id)?;
    Ok(sending.reply(StatusCode::OK))
}

async fn cancel(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    find(&state.db(), &user.id, &id)?;
    let slot = slot(&state, &id);
    slot.release.notify_one();
    let _turn = slot.hash.lock().await;
    state.db().execute("DELETE FROM uploads WHERE id = ?", [&id])?;
    forget(&state, &[id]);
    Ok(StatusCode::NO_CONTENT)
}

async fn receive(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, headers: HeaderMap, body: Body) -> Result<Response> {
    if headers.get(header::CONTENT_TYPE).is_none_or(|t| t != "application/offset+octet-stream") {
        return Err(Error::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Expected Content-Type: application/offset+octet-stream."));
    }
    let offset = number(&headers, OFFSET)?;
    find(&state.db(), &user.id, &id)?;
    // Separately: if the connection is cut, what has arrived is saved all the same.
    tokio::spawn(async move { write(&state, &user.id, &id, offset, body).await }).await.map_err(internal)?
}

async fn write(state: &State, me: &str, id: &str, offset: i64, body: Body) -> Result<Response> {
    let slot = slot(state, id);
    slot.release.notify_one();
    let mut known = slot.hash.lock().await;
    // The seat is free: a request that is no longer needed must not stop us.
    let _ = futures_util::FutureExt::now_or_never(slot.release.notified());
    let mut sending = find(&state.db(), me, id)?;
    if offset != sending.received {
        return Err(Error::new(StatusCode::CONFLICT, "This upload is at a different position."));
    }
    if sending.item.is_some() {
        return Ok(sending.reply(StatusCode::NO_CONTENT));
    }
    room(state, (sending.size - sending.received) as u64)?;
    let path = sending.file(state);
    if known.0 != sending.received {
        let (path, upto) = (path.clone(), sending.received as u64);
        *known = (sending.received, tokio::task::spawn_blocking(move || digest(&path, upto)).await.map_err(internal)??);
    }
    let mut file = tokio::fs::File::options().write(true).open(&path).await?;
    // Bytes written but never confirmed may have been left after a failure.
    file.set_len(sending.received as u64).await?;
    file.seek(std::io::SeekFrom::End(0)).await?;

    let mut stream = body.into_data_stream();
    let mut saved = sending.received;
    let mut problem = None;
    loop {
        let chunk = tokio::select! {
            c = tokio::time::timeout(SILENCE, stream.next()) => c,
            () = slot.release.notified() => { problem = Some(cut()); break }
        };
        let chunk = match chunk {
            Ok(None) => break,
            Ok(Some(Ok(c))) => c,
            _ => { problem = Some(cut()); break }
        };
        if sending.received + chunk.len() as i64 > sending.size {
            problem = Some(Error::new(StatusCode::PAYLOAD_TOO_LARGE, "The upload is larger than announced."));
            break;
        }
        if let Err(e) = file.write_all(&chunk).await {
            problem = Some(e.into());
            break;
        }
        known.1.update(&chunk);
        known.0 += chunk.len() as i64;
        sending.received = known.0;
        if sending.received - saved >= SAVE_EVERY {
            saved = sending.received;
            if let Err(e) = save(state, &mut file, &sending).await.and_then(|()| room(state, 0)) {
                problem = Some(e);
                break;
            }
        }
    }
    if let Err(e) = save(state, &mut file, &sending).await {
        // The disk did not keep everything: we start again from what was noted.
        *known = Default::default();
        return Err(e);
    }
    drop(file);
    if let Some(e) = problem {
        return Err(e);
    }
    if sending.received == sending.size {
        finish(state, me, &mut sending, known.1.clone())?;
        state.uploads.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }
    Ok(sending.reply(StatusCode::NO_CONTENT))
}
fn cut() -> Error {
    Error::new(StatusCode::BAD_REQUEST, "The upload was interrupted.")
}
/// Notes the progress once the bytes are really on disk.
async fn save(state: &State, file: &mut tokio::fs::File, s: &Sending) -> Result<()> {
    file.flush().await?;
    file.sync_data().await?;
    state.db().execute("UPDATE uploads SET received = ?, expires = ? WHERE id = ?", params![s.received, now() + DAYS * 86_400_000, s.id])?;
    Ok(())
}
fn digest(path: &std::path::Path, upto: u64) -> std::io::Result<Sha256> {
    let mut hash = Sha256::new();
    let mut from = fs::File::open(path)?.take(upto);
    let mut buffer = vec![0; 1 << 20];
    loop {
        match from.read(&mut buffer)? {
            0 => return Ok(hash),
            n => hash.update(&buffer[..n]),
        }
    }
}
/// Everything is here: the file appears. If the folder has disappeared meanwhile, the upload is kept and
/// a new request, even an empty one, tries again.
fn finish(state: &State, me: &str, s: &mut Sending, hash: Sha256) -> Result<()> {
    let content = Content { id: random::<16>(), size: s.size, sha256: Some(hex(&hash.finalize())) };
    let expires = now() + 86_400_000;
    let item = arrive(state, me, &s.file(state), content, &s.arrival(), |tx, item| {
        tx.execute("UPDATE uploads SET item_id = ?, expires = ? WHERE id = ?", params![item.id, expires, s.id])?;
        Ok(())
    })?;
    s.item = Some(item.id);
    s.expires = expires;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Pending {
    id: String,
    name: String,
    parent_id: Option<String>,
    modified: i64,
    size: i64,
    received: i64,
    /// Arriving right now, from another page or another device.
    active: bool,
}
/// Outside the protocol: this person's interrupted uploads, to offer to resume them.
async fn list(Ax(state): Ax<State>, user: User) -> Result<Json<Vec<Pending>>> {
    let db = state.db();
    let mut q = db.prepare("SELECT id, name, parent_id, modified, size, received FROM uploads WHERE user_id = ? AND item_id IS NULL ORDER BY rowid")?;
    let slots = state.uploads.lock().unwrap_or_else(|e| e.into_inner());
    let active = |id: &str| slots.get(id).is_some_and(|s| s.hash.try_lock().is_err());
    let all = q.query_map([&user.id], |r| {
        let id: String = r.get(0)?;
        Ok(Pending { active: active(&id), id, name: r.get(1)?, parent_id: r.get(2)?, modified: r.get(3)?, size: r.get(4)?, received: r.get(5)? })
    })?;
    Ok(Json(all.collect::<rusqlite::Result<_>>()?))
}

/// Deletes from disk uploads already removed from the database.
pub fn forget(state: &State, ids: &[String]) {
    for id in ids {
        state.uploads.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        let _ = fs::remove_file(path_of(state, id));
    }
}
/// Removes uploads abandoned for too long.
pub fn expire(state: &State) -> Result<()> {
    let old: Vec<String> = {
        let db = state.db();
        let mut q = db.prepare("DELETE FROM uploads WHERE expires <= ? RETURNING id")?;
        q.query_map([now()], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    forget(state, &old);
    Ok(())
}
/// On startup: keeps the uploads to be resumed, deletes the rest.
pub fn recover(state: &State) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let db = state.db();
    let known: HashMap<String, i64> = db
        .prepare("SELECT id, received FROM uploads WHERE item_id IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for entry in fs::read_dir(state.dir.join("uploads"))? {
        let entry = entry?;
        if !known.contains_key(&*entry.file_name().to_string_lossy()) {
            fs::remove_file(entry.path())?;
        }
    }
    for (id, received) in known {
        if fs::metadata(path_of(state, &id)).map_or(-1, |m| m.len() as i64) < received {
            db.execute("DELETE FROM uploads WHERE id = ?", [&id])?;
            let _ = fs::remove_file(path_of(state, &id));
        }
    }
    Ok(())
}
