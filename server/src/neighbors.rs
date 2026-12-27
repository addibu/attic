//! Sharing from one Attic to another. A public link received from someone joins one's own shared folders;
//! this server fetches the files on demand, and can keep a copy of them.
use crate::{
    Error, Result, State, accounts,
    auth::{self, Ip, User},
    connections::{self, bad},
    files::{self, Arrival, Partial},
    hex, internal,
    items::{self, Content, New},
    now, random, sharing,
};
use axum::{
    Form, Json,
    body::{Body, Bytes},
    extract::{Path as UrlPath, Query, Request, State as Ax},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
};
use tokio::sync::mpsc;

const MOST: i64 = 500;
const LIST: u64 = 50_000_000;
const YEAR: i64 = 365 * 86_400_000;

struct Neighbor {
    origin: String,
    token: String,
    local: bool,
    cookie: Option<String>,
}
impl Neighbor {
    fn url(&self, path: &str) -> String {
        format!("{}/api/public/{}{path}", self.origin, self.token)
    }
    /// Calls the other Attic. Blocking.
    fn call(&self, method: &str, path: &str, headers: &[(&str, String)], body: Option<(&str, String)>) -> Result<axum::http::Response<ureq::Body>> {
        let mut r = axum::http::Request::builder().method(method).uri(self.url(path));
        for (k, v) in headers {
            r = r.header(*k, v);
        }
        if let Some(c) = &self.cookie {
            r = r.header("cookie", c);
        }
        let wrong = |_| bad("This address is not valid. It starts with https:// or http://.");
        let agent = connections::agent(self.local);
        let sent = match body {
            Some((kind, b)) => agent.run(r.header("content-type", kind).body(b).map_err(wrong)?),
            None => agent.run(r.body(()).map_err(wrong)?),
        };
        let res = sent.map_err(|e| {
            eprintln!("Other Attic: {}: {e}", self.origin);
            Error::new(StatusCode::BAD_REQUEST, "The other Attic isn’t answering. Check the address, or try again later.")
        })?;
        match res.status().as_u16() {
            200..300 => Ok(res),
            401 => Err(Error::new(StatusCode::PRECONDITION_REQUIRED, "This link needs a password.")),
            403 => Err(Error::new(StatusCode::FORBIDDEN, "Wrong password.")),
            429 => Err(Error::new(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Try again in fifteen minutes.")),
            _ => Err(Error::new(StatusCode::NOT_FOUND, "This share is no longer available on the other Attic.")),
        }
    }
    fn unlock(&mut self, password: &str) -> Result<()> {
        let res = self.call("POST", "", &[], Some(("application/json", json!({ "password": password }).to_string())))?;
        self.cookie = res.headers().get("set-cookie").and_then(|c| c.to_str().ok()?.split(';').next().map(str::to_owned)).filter(|c| c.starts_with("attic-link=") && c.len() < 200);
        Ok(())
    }
    fn listing(&self) -> Result<Listing> {
        let odd = || Error::new(StatusCode::BAD_REQUEST, "The answer doesn’t look like it came from an Attic.");
        let mut text = vec![];
        self.call("GET", "", &[], None)?.into_body().into_reader().take(LIST).read_to_end(&mut text).map_err(|_| odd())?;
        let mut all: Listing = serde_json::from_slice(&text).map_err(|_| odd())?;
        // Nothing the other server sends is taken at its word: these texts end up in addresses and file names.
        let id = |t: &str| !t.is_empty() && t.len() <= 64 && t.bytes().all(|b| b.is_ascii_alphanumeric());
        all.items.retain(|i| id(&i.id) && i.parent_id.as_deref().is_none_or(id) && i.content.as_deref().is_none_or(id) && items::check_name(&i.name).is_ok() && i.size >= 0);
        if !all.items.iter().any(|i| i.id == all.root) {
            return Err(odd());
        }
        all.owner = all.owner.chars().filter(|c| !c.is_control()).take(100).collect();
        Ok(all)
    }
}
#[derive(Serialize, Deserialize)]
struct Listing {
    root: String,
    owner: String,
    expires: i64,
    items: Vec<Thing>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thing {
    id: String,
    parent_id: Option<String>,
    name: String,
    folder: bool,
    size: i64,
    modified: i64,
    content: Option<String>,
}

fn find(state: &State, me: &str, id: &str) -> Result<Neighbor> {
    state
        .db()
        .query_row("SELECT origin, token, local, cookie FROM neighbors WHERE id = ? AND user_id = ?", [id, me], |r| Ok(Neighbor { origin: r.get(0)?, token: r.get(1)?, local: r.get(2)?, cookie: r.get(3)? }))
        .optional()?
        .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "This share is no longer in your list."))
}
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(internal)?
}

/// `https://elsewhere.org/#/link/abc…` → origin and token.
fn parse(link: &str) -> Result<(String, String)> {
    let wrong = || bad("Paste the full link you received, for example https://attic.example.org/#/link/…");
    let (base, token) = link.trim().split_once("#/link/").ok_or_else(wrong)?;
    let token = token.trim_end_matches('/');
    if token.is_empty() || token.len() > 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(wrong());
    }
    let base = base.split('?').next().unwrap_or(base).trim_end_matches('/');
    connections::check(base)?;
    Ok((base.into(), token.into()))
}
/// A local network address is only open to the person who manages this Attic, as for extensions.
fn reach(user: &User, origin: &str) -> Result<bool> {
    let local = connections::locate(origin)?;
    if local && !user.admin {
        return Err(Error::new(StatusCode::FORBIDDEN, "Only the person who manages this Attic can connect an address on the local network."));
    }
    Ok(local)
}

#[derive(Serialize)]
pub struct Line {
    id: String,
    name: String,
    folder: bool,
    owner: String,
    host: String,
    expires: i64,
}
pub async fn list(Ax(state): Ax<State>, user: User) -> Result<Json<Vec<Line>>> {
    let db = state.db();
    let mut q = db.prepare("SELECT id, name, folder, owner, origin, expires FROM neighbors WHERE user_id = ? ORDER BY name")?;
    let all = q.query_map([&user.id], |r| {
        let origin: String = r.get(4)?;
        Ok(Line { id: r.get(0)?, name: r.get(1)?, folder: r.get(2)?, owner: r.get(3)?, host: host(&origin).to_owned(), expires: r.get(5)? })
    })?;
    Ok(Json(all.collect::<rusqlite::Result<_>>()?))
}
fn host(origin: &str) -> &str {
    origin.split_once("://").map_or(origin, |(_, h)| h)
}
#[derive(Deserialize)]
pub struct Add {
    link: String,
    #[serde(default)]
    password: String,
}
pub async fn add(Ax(state): Ax<State>, user: User, Json(a): Json<Add>) -> Result<Json<Value>> {
    blocking(move || {
        let (origin, token) = parse(&a.link)?;
        let local = reach(&user, &origin)?;
        let mut n = Neighbor { origin, token, local, cookie: None };
        if !a.password.is_empty() {
            n.unlock(&a.password)?;
        }
        let all = n.listing()?;
        let root = all.items.iter().find(|i| i.id == all.root).ok_or_else(Error::missing)?;
        let db = state.db();
        if db.query_row("SELECT COUNT(*) FROM neighbors WHERE user_id = ?", [&user.id], |r| r.get::<_, i64>(0))? >= MOST {
            return Err(bad("Your list already holds 500 shares from other Attics."));
        }
        let id = random::<16>();
        let id: String = db.query_row(
            "INSERT INTO neighbors VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (user_id, origin, token) DO UPDATE SET name = excluded.name, owner = excluded.owner, expires = excluded.expires, cookie = excluded.cookie RETURNING id",
            params![id, user.id, n.origin, n.token, root.name, root.folder, all.owner, all.expires, n.local, n.cookie],
            |r| r.get(0),
        )?;
        Ok(Json(json!({ "id": id })))
    })
    .await
}
pub async fn remove(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    state.db().execute("DELETE FROM neighbors WHERE id = ? AND user_id = ?", [&id, &user.id])?;
    Ok(StatusCode::NO_CONTENT)
}
/// What the share contains right now.
pub async fn open(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<Response> {
    blocking(move || {
        let all = find(&state, &user.id, &id)?.listing()?;
        if let Some(root) = all.items.iter().find(|i| i.id == all.root) {
            state.db().execute("UPDATE neighbors SET name = ?, owner = ?, expires = ? WHERE id = ?", params![root.name, all.owner, all.expires, id])?;
        }
        Ok(Json(all).into_response())
    })
    .await
}
#[derive(Deserialize)]
pub struct Password {
    password: String,
}
pub async fn unlock(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Json(p): Json<Password>) -> Result<StatusCode> {
    blocking(move || {
        let mut n = find(&state, &user.id, &id)?;
        n.unlock(&p.password)?;
        state.db().execute("UPDATE neighbors SET cookie = ? WHERE id = ?", params![n.cookie, id])?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

/// Passes a response along as it comes, without keeping it in memory.
async fn pass(n: Neighbor, method: &'static str, path: String, headers: Vec<(&'static str, String)>, body: Option<(&'static str, String)>) -> Result<(axum::http::response::Parts, Body)> {
    let (tx, rx) = mpsc::channel::<std::io::Result<Bytes>>(8);
    let res = blocking(move || n.call(method, &path, &headers, body)).await?;
    let (parts, content) = res.into_parts();
    tokio::task::spawn_blocking(move || {
        let mut from = content.into_reader();
        let mut block = vec![0; 64 * 1024];
        loop {
            let next = match from.read(&mut block) {
                Ok(0) => return,
                Ok(n) => Ok(Bytes::copy_from_slice(&block[..n])),
                Err(e) => Err(e),
            };
            let stop = next.is_err();
            if tx.blocking_send(next).is_err() || stop {
                return;
            }
        }
    });
    Ok((parts, Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async move { Some((rx.recv().await?, rx)) }))))
}
fn plain(id: &str) -> Result<()> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) { Err(Error::missing()) } else { Ok(()) }
}
#[derive(Deserialize)]
pub struct Name {
    #[serde(default)]
    name: String,
    #[serde(default)]
    download: bool,
}
pub async fn download(Ax(state): Ax<State>, user: User, UrlPath((id, file)): UrlPath<(String, String)>, Query(q): Query<Name>, req: Request) -> Result<Response> {
    plain(&file)?;
    let n = find(&state, &user.id, &id)?;
    let range = req.headers().get(header::RANGE).and_then(|v| v.to_str().ok()).map(|v| ("range", v.to_owned()));
    let (parts, body) = pass(n, "GET", format!("/files/{file}"), range.into_iter().collect(), None).await?;
    let mut res = (parts.status, body).into_response();
    for k in [header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ACCEPT_RANGES] {
        if let Some(v) = parts.headers.get(&k) {
            res.headers_mut().insert(k, v.clone());
        }
    }
    // The same precautions as for a file from here: the type comes from the name, never from the other server.
    files::dress(res.headers_mut(), &q.name, q.download);
    Ok(res)
}
pub async fn thumbnail(Ax(state): Ax<State>, user: User, UrlPath((id, file)): UrlPath<(String, String)>) -> Result<Response> {
    plain(&file)?;
    let n = find(&state, &user.id, &id)?;
    let (parts, body) = pass(n, "GET", format!("/files/{file}/thumbnail"), vec![], None).await?;
    let kind = parts.headers.get(header::CONTENT_TYPE).filter(|k| *k == "image/png" || *k == "image/jpeg").cloned().ok_or_else(Error::missing)?;
    Ok(([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"))], body).into_response())
}
pub async fn archive(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Form(q): Form<files::Archive>) -> Result<Response> {
    q.ids.split(',').try_for_each(plain)?;
    let n = find(&state, &user.id, &id)?;
    let (_, body) = pass(n, "POST", "/archive".into(), vec![], Some(("application/x-www-form-urlencoded", format!("ids={}", q.ids)))).await?;
    let mut res = body.into_response();
    files::dress(res.headers_mut(), "Attic.zip", true);
    Ok(res)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Keep {
    id: String,
    parent_id: Option<String>,
}
/// Copies an item from the other Attic, and what it contains, into one's own files.
pub async fn keep(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Json(k): Json<Keep>) -> Result<Json<Value>> {
    blocking(move || {
        let me = user.id.as_str();
        let n = find(&state, me, &id)?;
        let all = n.listing()?;
        let mut inside: HashMap<&str, Vec<&Thing>> = HashMap::new();
        for i in &all.items {
            inside.entry(i.parent_id.as_deref().unwrap_or_default()).or_default().push(i);
        }
        let start = all.items.iter().find(|i| i.id == k.id).ok_or_else(Error::missing)?;
        // The list first: everything must fit before we start. An item is only visited once, even if the other server loops.
        let mut order = vec![];
        let mut seen = std::collections::HashSet::new();
        let mut stack = vec![start];
        while let Some(i) = stack.pop() {
            if seen.insert(i.id.as_str()) {
                order.push(i);
                stack.extend(inside.get(i.id.as_str()).into_iter().flatten().filter(|_| i.folder));
            }
        }
        let size: i64 = order.iter().map(|i| i.size).fold(0, i64::saturating_add);
        files::room(&state, size as u64)?;
        {
            let db = state.db();
            accounts::allow(&db, &items::target(&db, me, k.parent_id.as_deref())?.owner, size)?;
        }
        let mut places: HashMap<&str, String> = HashMap::new();
        let mut top = String::new();
        for i in order {
            let parent = if i.id == start.id { k.parent_id.clone() } else { places.get(i.parent_id.as_deref().unwrap_or_default()).cloned() };
            let made = if i.folder {
                let new = items::insert(&state.db(), me, New { id: &random::<16>(), parent: parent.as_deref(), name: items::check_name(&i.name)?, modified: files::date(Some(i.modified)), content: None })?;
                places.insert(&i.id, new.id.clone());
                new
            } else {
                fetch(&state, me, &n, i, parent.as_deref())?
            };
            if top.is_empty() {
                top = made.id;
            }
        }
        state.touch();
        Ok(Json(json!({ "id": top })))
    })
    .await
}
fn fetch(state: &State, me: &str, n: &Neighbor, i: &Thing, parent: Option<&str>) -> Result<items::Item> {
    let cut = || Error::new(StatusCode::BAD_GATEWAY, "The copy was interrupted. Try again.");
    let mut from = n.call("GET", &format!("/files/{}", i.id), &[], None)?.into_body().into_reader();
    let id = random::<16>();
    let partial = Partial(state.dir.join("uploads").join(&id));
    let mut to = fs::File::create(&partial.0)?;
    let (mut hash, mut size, mut block) = (Sha256::new(), 0i64, vec![0; 256 * 1024]);
    loop {
        let n = from.read(&mut block).map_err(|_| cut())?;
        if n == 0 {
            break;
        }
        size += n as i64;
        if size > i.size {
            return Err(cut());
        }
        hash.update(&block[..n]);
        to.write_all(&block[..n])?;
    }
    if size != i.size {
        return Err(cut());
    }
    to.sync_all()?;
    let content = Content { id, size, sha256: Some(hex(&hash.finalize())) };
    files::arrive(state, me, &partial.0, content, &Arrival { name: &i.name, parent, replace: None, modified: files::date(Some(i.modified)) }, |_, _| Ok(()))
}

// ---------- Sending to someone on another Attic ----------

#[derive(Deserialize)]
pub struct Sending {
    /// `name@attic.example.org`
    to: String,
    /// Address at which this Attic can be reached, as the browser knows it.
    here: String,
}
#[derive(Serialize, Deserialize)]
pub struct Letter {
    to: String,
    from: String,
    name: String,
    link: String,
}
pub async fn send(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Json(s): Json<Sending>) -> Result<Json<sharing::Link>> {
    let wrong = || bad("Write the address as name@attic.example.org");
    let (to, at) = s.to.trim().rsplit_once('@').ok_or_else(wrong)?;
    let origin = if at.contains("://") { at.trim_end_matches('/').to_owned() } else { format!("https://{}", at.trim_end_matches('/')) };
    let to = auth::check_name(to)?;
    let here = s.here.trim_end_matches('/').to_owned();
    connections::check(&origin)?;
    connections::check(&here)?;
    let name = items::owned(&state.db(), &user.id, &id)?.name;
    let link = sharing::make(&state, &user.id, &id, now() + YEAR, None).await?;
    let letter = Letter { to, from: user.name.clone(), name, link: format!("{here}/#/link/{}", link.token) };
    let token = link.token.clone();
    let sent = blocking(move || {
        let local = reach(&user, &origin)?;
        let request = axum::http::Request::builder().method("POST").uri(format!("{origin}/api/neighbors/incoming")).header("content-type", "application/json");
        let body = serde_json::to_string(&letter).map_err(internal)?;
        let quiet = || Error::new(StatusCode::BAD_REQUEST, "The other Attic isn’t answering. Check the address, or try again later.");
        let res = connections::agent(local).run(request.body(body).map_err(internal)?).map_err(|_| quiet())?;
        if res.status() == 204 { Ok(()) } else { Err(quiet()) }
    })
    .await;
    if let Err(e) = sent {
        // Nobody received it: the link is of no use.
        state.db().execute("DELETE FROM links WHERE token = ?", [&token])?;
        state.touch();
        return Err(e);
    }
    Ok(Json(link))
}
/// Arrives from another server, without an account: becomes a simple notification, which the person accepts or not.
/// The answer is always the same, so as not to reveal who has an account here.
pub async fn incoming(Ax(state): Ax<State>, Ip(ip): Ip, Json(l): Json<Letter>) -> Result<StatusCode> {
    auth::attempt_up_to(&state, ip, "neighbor", 30)?;
    let (origin, _) = parse(&l.link)?;
    let short = |t: &str| t.chars().filter(|c| !c.is_control()).take(200).collect::<String>();
    let db = state.db();
    let to: Option<String> = db.query_row("SELECT id FROM users WHERE name = ?", [l.to.trim()], |r| r.get(0)).optional()?;
    if let Some(to) = to.filter(|_| l.link.len() < 500 && !short(&l.from).is_empty() && !short(&l.name).is_empty()) {
        let waiting: i64 = db.query_row("SELECT COUNT(*) FROM notifications WHERE user_id = ? AND kind = 'neighbor'", [&to], |r| r.get(0))?;
        let known: bool = db.query_row("SELECT EXISTS (SELECT 1 FROM notifications WHERE user_id = ? AND link = ?)", [&to, &l.link], |r| r.get(0))?;
        if waiting < 50 && !known {
            // The name is whatever the sender calls themselves; the address, though, really is the link's.
            db.execute(
                "INSERT INTO notifications (user_id, at, kind, actor, name, detail, link) VALUES (?, ?, 'neighbor', ?, ?, ?, ?)",
                params![to, now(), short(&l.from), short(&l.name), host(&origin), l.link],
            )?;
            state.touch();
        }
    }
    Ok(StatusCode::NO_CONTENT)
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_are_read_whole() {
        let ok = |l: &str| parse(l).unwrap();
        assert_eq!(ok(" https://a.org/#/link/0a1b "), ("https://a.org".into(), "0a1b".into()));
        assert_eq!(ok("http://a.org:8420/attic/#/link/ff/"), ("http://a.org:8420/attic".into(), "ff".into()));
        for l in ["https://a.org", "https://a.org/#/link/", "https://a.org/#/link/../x", "ftp://a.org/#/link/ff", "https://moi@a.org/#/link/ff", "https://a.org/#/page/ff"] {
            assert!(parse(l).is_err(), "{l}");
        }
    }
}
