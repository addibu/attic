//! Full-access extensions. Their program, written in any language, runs next to the server
//! and talks to Attic over HTTP, on anyone's behalf. Reserved for the person who manages Attic.
use crate::{
    Error, Result, State,
    auth::{self, User},
    extensions::{self, Manifest},
    files, host::bad, internal, items, random, versions,
};
use axum::{
    Json,
    body::Body,
    extract::{FromRequestParts, Path as UrlPath, Request, State as Ax},
    http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts},
    response::{IntoResponse, Redirect, Response},
};
use futures_util::StreamExt;
use hyper_util::rt::TokioIo;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    net::{Ipv4Addr, TcpListener},
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::io::AsyncWriteExt;

/// Addresses of a program that only Attic may call.
const HOOKS: &str = "/attic/";
const TICKET: Duration = Duration::from_secs(60);
/// A temporary copy of a remote file is kept for one day.
const CACHE: Duration = Duration::from_secs(86_400);

struct Program {
    port: u16,
    token: String,
    manifest: Manifest,
    error: Option<String>,
    task: tokio::task::JoinHandle<()>,
}
#[derive(Default)]
pub struct Programs {
    running: HashMap<String, Program>,
    /// Single-use entries: token, person, time.
    tickets: HashMap<String, (String, Instant)>,
}
impl State {
    fn programs(&self) -> std::sync::MutexGuard<'_, Programs> {
        self.programs.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Starts what is turned on, stops what no longer is.
pub fn sync(state: &State) -> Result<()> {
    // Without an address (maintenance commands, tests), there is nothing to start.
    let Some(home) = state.home.get() else { return Ok(()) };
    let mut wanted = HashMap::new();
    for (id, m) in extensions::full(state)? {
        if m.server.is_some() {
            wanted.insert(id, m);
        }
    }
    let mut p = state.programs();
    p.running.retain(|id, x| wanted.contains_key(id) || { x.task.abort(); false });
    for (id, manifest) in wanted {
        if p.running.contains_key(&id) {
            continue;
        }
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
        let token = random::<32>();
        let data = state.dir.canonicalize()?.join("programs").join(&id);
        std::fs::create_dir_all(&data)?;
        // Programs often keep passwords there.
        #[cfg(unix)]
        std::fs::set_permissions(&data, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        let line = manifest.server.as_ref().map(|s| s.command.clone()).unwrap_or_default();
        let mut command = tokio::process::Command::new(&line[0]);
        command
            .args(&line[1..])
            .current_dir(state.extensions.join(&id))
            .envs([("PORT", port.to_string()), ("ATTIC_URL", home.clone()), ("ATTIC_TOKEN", token.clone())])
            .env("ATTIC_DATA", data)
            // Closes with Attic: that is how a program can know it has been left alone.
            .stdin(Stdio::piped())
            .kill_on_drop(true);
        let task = tokio::spawn(watch(state.clone(), id.clone(), command));
        p.running.insert(id, Program { port, token, manifest, error: None, task });
    }
    Ok(())
}
/// Restarts a program that stops, more and more slowly.
async fn watch(state: State, id: String, mut command: tokio::process::Command) {
    let mut wait = 1;
    loop {
        let start = Instant::now();
        let ended = match command.spawn() {
            Ok(mut child) => {
                // Kept until the end: `wait` would close it.
                let _stdin = child.stdin.take();
                child.wait().await.map_or_else(|e| e.to_string(), |s| format!("its program stopped ({s})"))
            }
            Err(e) => format!("its program won’t start ({e})"),
        };
        eprintln!("[{id}] {ended}");
        if let Some(p) = state.programs().running.get_mut(&id) {
            p.error = Some(ended);
        }
        wait = if start.elapsed() > Duration::from_secs(60) { 1 } else { (wait * 2).min(60) };
        tokio::time::sleep(Duration::from_secs(wait)).await;
        if let Some(p) = state.programs().running.get_mut(&id) {
            p.error = None;
        }
    }
}
pub fn stop(state: &State, id: &str) {
    if let Some(p) = state.programs().running.remove(id) {
        p.task.abort();
    }
}
pub fn stop_all(state: &State) {
    state.programs().running.drain().for_each(|(_, p)| p.task.abort());
}
pub fn failure(state: &State, id: &str) -> Option<String> {
    state.programs().running.get(id)?.error.clone()
}
/// Buttons offered on the sign-in screen.
pub fn doors(state: &State, language: crate::language::Language) -> Vec<Value> {
    let p = state.programs();
    let mut all: Vec<_> = p.running.iter().flat_map(|(id, x)| {
        let m = x.manifest.clone().speak(language);
        m.server.into_iter().flat_map(|s| s.sign_in).map(|d| json!({ "title": d.title, "url": format!("/apps/{id}/{}", d.path.trim_start_matches('/')) })).collect::<Vec<_>>()
    }).collect();
    all.sort_by_key(|d| d["url"].to_string());
    all
}

// ---------- From the program to Attic ----------

/// The program calling, recognised by its token.
pub fn caller(state: &State, headers: &HeaderMap) -> Option<String> {
    let token = headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")?;
    state.programs().running.iter().find(|(_, p)| p.token == token).map(|(id, _)| id.clone())
}
/// The person it acts for: the one in the header, or else the one who manages Attic.
pub fn acting(state: &State, headers: &HeaderMap) -> Result<Option<User>> {
    if caller(state, headers).is_none() {
        return Ok(None);
    }
    let wanted = headers.get("attic-user").and_then(|v| v.to_str().ok());
    let db = state.db();
    let mut q = db.prepare_cached("SELECT id, name, admin FROM users WHERE CASE WHEN ?1 IS NULL THEN admin ELSE id = ?1 END ORDER BY rowid LIMIT 1")?;
    Ok(q.query_row([wanted], |r| Ok(User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)? })).optional()?)
}
pub struct Caller(String);
impl FromRequestParts<State> for Caller {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, state: &State) -> Result<Self> {
        caller(state, &parts.headers).map(Caller).ok_or_else(|| Error::new(StatusCode::FORBIDDEN, "Only for full-access extensions."))
    }
}

/// This person's account, opened by this extension, created if needed.
fn account(state: &State, ext: &str, name: &str) -> Result<User> {
    let name = auth::check_name(name)?;
    let mut db = state.db();
    let tx = db.transaction()?;
    let found = tx
        .query_row("SELECT u.id, u.name, u.admin, o.extension FROM users u LEFT JOIN outside o ON o.user_id = u.id WHERE u.name = ?", [&name], |r| {
            Ok((User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)? }, r.get::<_, Option<String>>(3)?))
        })
        .optional()?;
    match found {
        Some((user, Some(by))) if by == ext => Ok(user),
        Some(_) => Err(Error::new(StatusCode::CONFLICT, "Another account on this Attic already has this name.")),
        None => {
            let id = random::<16>();
            // No password matches "!".
            tx.execute("INSERT INTO users (id, name, password, admin) VALUES (?, ?, '!', 0)", [&id, &name])?;
            tx.execute("INSERT INTO outside VALUES (?, ?)", [&id, ext])?;
            tx.commit()?;
            Ok(User { id, name, admin: false })
        }
    }
}
#[derive(Deserialize)]
pub struct Enter {
    /// An existing account, by its id…
    #[serde(default)]
    user: Option<String>,
    /// … or a name: its account is created the first time.
    #[serde(default)]
    name: Option<String>,
}
/// Lets someone in without a password. Returns the address to send their browser to, valid for one minute and once.
pub async fn enter(Ax(state): Ax<State>, Caller(ext): Caller, Json(e): Json<Enter>) -> Result<Json<Value>> {
    let id = match (e.user, e.name) {
        (Some(id), _) => state.db().query_row("SELECT id FROM users WHERE id = ?", [id], |r| r.get::<_, String>(0)).optional()?.ok_or_else(Error::missing)?,
        (None, Some(name)) => account(&state, &ext, &name)?.id,
        _ => return Err(auth::nameless()),
    };
    let ticket = random::<32>();
    let mut p = state.programs();
    p.tickets.retain(|_, (_, t)| t.elapsed() < TICKET);
    p.tickets.insert(ticket.clone(), (id.clone(), Instant::now()));
    Ok(Json(json!({ "user": id, "url": format!("/api/enter/{ticket}") })))
}
pub async fn entered(Ax(state): Ax<State>, headers: HeaderMap, UrlPath(ticket): UrlPath<String>) -> Result<Response> {
    let found = state.programs().tickets.remove(&ticket).filter(|(_, t)| t.elapsed() < TICKET);
    let user = found.and_then(|(id, _)| state.db().query_row("SELECT id, name, admin FROM users WHERE id = ?", [id], |r| Ok(User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)? })).ok());
    let Some(u) = user else { return Ok(Redirect::to("/").into_response()) };
    let mut res = Redirect::to("/").into_response();
    if let Some(c) = auth::start(&state, &headers, &u.id, &u.name, u.admin)?.headers().get(header::SET_COOKIE) {
        res.headers_mut().insert(header::SET_COOKIE, c.clone());
    }
    Ok(res)
}

/// Asks the extensions that check passwords (LDAP…) whether this one is right.
pub async fn password(state: &State, name: &str, password: &str) -> Result<Option<User>> {
    let asked: Vec<String> = state.programs().running.iter().filter(|(_, p)| p.manifest.server.as_ref().is_some_and(|s| s.passwords)).map(|(id, _)| id.clone()).collect();
    for id in asked {
        let req = Request::post(format!("{HOOKS}password")).header(header::CONTENT_TYPE, "application/json").body(Body::from(json!({ "name": name, "password": password }).to_string()));
        let Ok(Ok(res)) = tokio::time::timeout(Duration::from_secs(15), send(state, &id, req.map_err(internal)?)).await else { continue };
        if res.status() != StatusCode::OK {
            continue;
        }
        let body = axum::body::to_bytes(res.into_body(), 10_000).await.map_err(internal)?;
        let said: Value = serde_json::from_slice(&body).unwrap_or_default();
        if let Some(name) = said["name"].as_str() {
            return account(state, &id, name).map(Some);
        }
    }
    Ok(None)
}

// ---------- Files kept elsewhere ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    /// The Attic file to update; absent to show a new one.
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    parent_id: Option<String>,
    size: i64,
    modified: i64,
    /// What the program will receive when Attic wants the content.
    key: String,
}
/// Shows a remote file in a folder, without downloading it.
pub async fn show(Ax(state): Ax<State>, Caller(ext): Caller, user: User, Json(r): Json<Remote>) -> Result<Json<items::Item>> {
    if r.size < 0 {
        return Err(bad("Invalid content."));
    }
    let content = items::Content { id: random::<16>(), size: r.size, sha256: None };
    let modified = files::date(Some(r.modified));
    let (item, gone) = {
        let mut db = state.db();
        let tx = db.transaction()?;
        tx.execute("INSERT INTO remote VALUES (?, ?, ?)", params![content.id, ext, r.key])?;
        let done = match &r.id {
            None => (items::insert(&tx, &user.id, items::New { id: &random::<16>(), parent: r.parent_id.as_deref(), name: items::check_name(&r.name)?, modified, content: Some(content) })?, vec![]),
            Some(id) => {
                let old = items::find(&tx, &user.id, id)?;
                if old.folder || old.role < items::Role::Edit {
                    return Err(items::read_only());
                }
                let gone = versions::push(&tx, &state.dir, &user.id, id, &content, modified)?;
                (items::find(&tx, &user.id, id)?, gone)
            }
        };
        tx.commit()?;
        done
    };
    state.touch();
    items::erase(&state, &gone)?;
    Ok(Json(item))
}
#[derive(Deserialize)]
pub struct Sent {
    content: String,
    key: String,
}
/// The program has sent this content elsewhere: the copy here is now only temporary.
pub async fn sent(Ax(state): Ax<State>, Caller(ext): Caller, user: User, Json(s): Json<Sent>) -> Result<StatusCode> {
    let db = state.db();
    let n = db.execute(
        "INSERT INTO remote SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM items WHERE content = ?1 AND owner_id = ?4) ON CONFLICT DO UPDATE SET key = ?3 WHERE extension = ?2",
        params![s.content, ext, s.key, user.id],
    )?;
    drop(db);
    if n == 0 {
        return Err(Error::missing());
    }
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}
pub async fn remotes(Ax(state): Ax<State>, Caller(ext): Caller, user: User) -> Result<Json<Value>> {
    let db = state.db();
    let mut q = db.prepare("SELECT i.id, r.content, r.key, i.size, i.modified FROM remote r JOIN items i ON i.content = r.content WHERE r.extension = ? AND i.owner_id = ?")?;
    let all = q.query_map([ext, user.id], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "content": r.get::<_, String>(1)?, "key": r.get::<_, String>(2)?, "size": r.get::<_, i64>(3)?, "modified": r.get::<_, i64>(4)? })))?;
    Ok(Json(all.collect::<rusqlite::Result<Vec<_>>>()?.into()))
}

/// Brings to disk a content kept elsewhere. No effect if it is already there.
pub async fn bring(state: &State, content: &str) -> Result<()> {
    let path = items::path_of(&state.dir, content);
    if path.is_file() {
        return Ok(());
    }
    let found = state
        .db()
        .query_row("SELECT r.extension, r.key, i.size, i.owner_id FROM remote r JOIN items i ON i.content = r.content WHERE r.content = ?", [content], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))
        .optional()?;
    // Neither here nor elsewhere: whoever opens it will say so.
    let Some((ext, key, size, owner)) = found else { return Ok(()) };
    files::room(state, size as u64)?;
    let lost = |_| Error(StatusCode::BAD_GATEWAY, format!("“{ext}”, which keeps this file, is not responding."));
    let req = Request::post(format!("{HOOKS}file")).header("attic-user", owner).header(header::CONTENT_TYPE, "application/json").body(Body::from(json!({ "key": key }).to_string())).map_err(internal)?;
    let res = send(state, &ext, req).await.map_err(lost)?;
    if res.status() != StatusCode::OK {
        return Err(lost(Error::missing()));
    }
    let partial = files::Partial(state.dir.join("uploads").join(random::<16>()));
    let mut file = tokio::fs::File::create(&partial.0).await?;
    let (mut stream, mut got) = (res.into_body().into_data_stream(), 0);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| lost(Error::missing()))?;
        got += chunk.len() as i64;
        if got > size {
            break;
        }
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    if got != size {
        return Err(Error::new(StatusCode::BAD_GATEWAY, "This file has changed where it is kept. Try again in a moment."));
    }
    std::fs::create_dir_all(path.parent().unwrap())?;
    Ok(std::fs::rename(&partial.0, &path)?)
}
/// The same, from a blocking task.
pub fn bring_blocking(state: &State, content: &str) -> Result<()> {
    if items::path_of(&state.dir, content).is_file() {
        return Ok(());
    }
    tokio::runtime::Handle::current().block_on(bring(state, content))
}
/// Frees the space taken by temporary copies.
pub fn tidy(state: &State) -> Result<()> {
    let all: HashSet<String> = state.db().prepare("SELECT content FROM remote")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in all {
        let path = items::path_of(&state.dir, &id);
        if std::fs::metadata(&path).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > CACHE)) {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

// ---------- From Attic to the program ----------

async fn send(state: &State, id: &str, mut req: Request) -> Result<Response> {
    let down = || Error(StatusCode::BAD_GATEWAY, format!("The extension “{id}” is not responding."));
    let (port, token) = state.programs().running.get(id).map(|p| (p.port, p.token.clone())).ok_or_else(down)?;
    // Proves to the program that the request comes from Attic, not from other software on this machine.
    req.headers_mut().insert("attic-token", HeaderValue::from_str(&token).map_err(internal)?);
    req.headers_mut().entry(header::HOST).or_insert(HeaderValue::from_static("localhost"));
    // It may have only just been started.
    let mut stream = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await;
    for _ in 0..15 {
        if stream.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        stream = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await;
    }
    let (mut to, link) = hyper::client::conn::http1::handshake(TokioIo::new(stream.map_err(|_| down())?)).await.map_err(|_| down())?;
    tokio::spawn(async move { link.with_upgrades().await });
    Ok(to.send_request(req).await.map_err(|_| down())?.map(Body::new))
}

/// A program's response, or a page of a full-access extension: Attic does not add its rules to it.
#[derive(Clone)]
pub struct Free;

pub async fn root(state: Ax<State>, UrlPath(id): UrlPath<String>, req: Request) -> Result<Response> {
    app(state, UrlPath((id, String::new())), req).await
}
/// `/apps/{id}/…`: everything goes to this extension's program.
pub async fn app(Ax(state): Ax<State>, UrlPath((id, _)): UrlPath<(String, String)>, mut req: Request) -> Result<Response> {
    let whole = req.uri().path_and_query().map_or("/", |p| p.as_str());
    // Taken from the original address, so as not to decode the escaped characters.
    let rest = whole.splitn(4, '/').nth(3).map_or("/".into(), |r| format!("/{r}"));
    *req.uri_mut() = rest.parse().map_err(|_| Error::missing())?;
    forward(&state, &id, req).await
}
/// An address reserved by an extension, or else Attic's interface.
pub async fn fallback(Ax(state): Ax<State>, req: Request) -> Response {
    let path = req.uri().path();
    let under = |p: &String| path.strip_prefix(p.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'));
    let owner = state.programs().running.iter().find(|(_, x)| x.manifest.server.as_ref().is_some_and(|s| s.paths.iter().any(under))).map(|(id, _)| id.clone());
    match owner {
        Some(id) => forward(&state, &id, req).await.into_response(),
        None => crate::web::serve(req.uri().clone()).await,
    }
}
/// Does this path lead to a reserved address, once decoded and simplified as the program would?
fn hook(path: &str) -> bool {
    let mut steps: Vec<String> = vec![];
    for p in files::unescape(path).split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => { steps.pop(); }
            p => steps.push(p.to_ascii_lowercase()),
        }
    }
    steps.first().is_some_and(|p| p == "attic")
}
async fn forward(state: &State, id: &str, mut req: Request) -> Result<Response> {
    // These addresses give out files and passwords: no roundabout spelling may lead to them.
    if hook(req.uri().path()) {
        return Err(Error::missing());
    }
    let user = auth::signed_in(state, req.headers())?;
    let h = req.headers_mut();
    let cookies: Vec<String> = h.get_all(header::COOKIE).iter().filter_map(|c| c.to_str().ok()).flat_map(|c| c.split(';')).map(|c| c.trim().to_owned()).filter(|c| !c.starts_with("attic=")).collect();
    for k in ["cookie", "attic-token", "attic-user", "attic-name", "attic-admin"] {
        h.remove(k);
    }
    if !cookies.is_empty() {
        h.insert(header::COOKIE, HeaderValue::from_str(&cookies.join("; ")).map_err(internal)?);
    }
    if let Some(u) = user {
        h.insert("attic-user", HeaderValue::from_str(&u.id).map_err(internal)?);
        h.insert("attic-name", HeaderValue::from_str(&files::escape(&u.name)).map_err(internal)?);
        if u.admin {
            h.insert("attic-admin", HeaderValue::from_static("1"));
        }
    }
    let upgrade = h.contains_key(header::UPGRADE);
    let ours = upgrade.then(|| hyper::upgrade::on(&mut req));
    let mut res = send(state, id, req).await?;
    // WebSocket: the two ends are joined, in both directions.
    if let (Some(ours), StatusCode::SWITCHING_PROTOCOLS) = (ours, res.status()) {
        let theirs = hyper::upgrade::on(&mut res);
        tokio::spawn(async move {
            if let Ok((a, b)) = tokio::try_join!(ours, theirs) {
                let _ = tokio::io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await;
            }
        });
    } else {
        for k in ["connection", "keep-alive", "transfer-encoding", "upgrade"] {
            res.headers_mut().remove(k);
        }
    }
    res.extensions_mut().insert(Free);
    Ok(res)
}

/// A removed extension takes the list of its remote files with it: their contents stay where they are.
pub fn forget(db: &rusqlite::Connection, id: &str) -> Result<Vec<String>> {
    let shown: Vec<String> = db.prepare("SELECT i.id FROM remote r JOIN items i ON i.content = r.content WHERE r.extension = ?")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut gone = vec![];
    for i in shown {
        gone.extend(items::delete(db, &i)?);
    }
    db.execute("DELETE FROM remote WHERE extension = ?", [id])?;
    Ok(gone)
}

#[cfg(test)]
mod tests {
    #[test]
    fn hooks_stay_private() {
        for p in ["/attic/file", "//attic/file", "/x/../attic/file", "/%61ttic/file", "/x%2f..%2fattic/password", "/./Attic", "/x\\..\\attic/file"] {
            assert!(super::hook(p), "{p}");
        }
        for p in ["/", "/dav/attic/", "/attics", "/a/b"] {
            assert!(!super::hook(p), "{p}");
        }
    }
}
