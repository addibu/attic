//! Extensions: one folder per extension, described by `extension.json`.
//! The format is documented in `docs/extensions.md`.
use crate::{Error, Result, State, auth::{self, User}, background, catalog, connections, language::Language};
use axum::{
    Json,
    body::Body,
    extract::{Path as UrlPath, Request, State as Ax},
    http::{HeaderValue, StatusCode, header},
    response::Response,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};

const API: u32 = 1;
const PERMISSIONS: [&str; 8] = ["full", "files:read", "files:write", "connections", "background", "spaces", "public", "endpoints"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    api: u32,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    /// Kinds of addresses the person can give it.
    #[serde(default)]
    pub connections: Vec<connections::Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    #[serde(default)]
    contributes: Contributes,
    /// Program run next to the server. Full access only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
    /// Script loaded into Attic's own page. Full access only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// By language (`en`, `fr`), each text of the manifest and its translation.
    #[serde(default, skip_serializing)]
    pub translations: BTreeMap<String, BTreeMap<String, String>>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    /// The program and its arguments, run in the extension's folder.
    pub command: Vec<String>,
    /// Attic addresses it takes care of, on top of `/apps/{id}/`.
    #[serde(default)]
    pub paths: Vec<String>,
    /// It can check a name and a password that Attic does not know.
    #[serde(default)]
    pub passwords: bool,
    /// Buttons on the sign-in screen.
    #[serde(default)]
    pub sign_in: Vec<Door>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Door {
    pub title: String,
    pub path: String,
}
/// Page shown right after the person agrees, for the initial settings.
#[derive(Clone, Serialize, Deserialize)]
pub struct Setup {
    pub title: String,
    pub entry: String,
}
/// A script run by the server, even when nobody is signed in.
#[derive(Clone, Serialize, Deserialize)]
pub struct Background {
    pub entry: String,
    /// Minutes between two runs.
    pub every: Option<u32>,
    /// `files`: when a file arrives or changes.
    #[serde(default)]
    pub on: Vec<String>,
}
impl Manifest {
    fn places(&self) -> impl Iterator<Item = &Contribution> {
        let c = &self.contributes;
        c.actions.iter().chain(&c.viewers).chain(&c.pages).chain(&c.topbar).chain(&c.widgets).chain(&c.public)
    }
    pub fn is_full(&self) -> bool {
        self.permissions.iter().any(|p| p == "full")
    }
    pub fn public(&self, id: &str) -> Option<&Contribution> {
        self.contributes.public.iter().find(|p| p.id == id)
    }
    pub fn public_page(&self, id: &str) -> bool {
        self.public(id).is_some()
    }
    /// The texts that the person reads.
    pub fn texts(&mut self) -> Vec<&mut String> {
        let c = &mut self.contributes;
        let places = c.actions.iter_mut().chain(&mut c.viewers).chain(&mut c.pages).chain(&mut c.topbar).chain(&mut c.widgets).chain(&mut c.public);
        let mut all = vec![&mut self.name, &mut self.description];
        all.extend(c.setup.as_mut().map(|s| &mut s.title));
        all.extend(places.map(|p| &mut p.title));
        all.extend(self.server.iter_mut().flat_map(|s| &mut s.sign_in).map(|d| &mut d.title));
        for k in &mut self.connections {
            all.extend([&mut k.title, &mut k.description]);
            all.extend(k.secret.as_mut().map(|s| &mut s.title));
        }
        all
    }
    /// In the person's language, when the extension knows it.
    pub fn speak(mut self, language: Language) -> Self {
        if let Some(words) = self.translations.remove(language.code()) {
            for t in self.texts() {
                if let Some(w) = words.get(t) {
                    t.clone_from(w);
                }
            }
        }
        self
    }
    /// Number of places where the extension appears.
    pub fn count(&self) -> usize {
        self.places().count()
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Contributes {
    actions: Vec<Contribution>,
    viewers: Vec<Contribution>,
    pages: Vec<Contribution>,
    /// Buttons in the top bar.
    topbar: Vec<Contribution>,
    /// Dashboard widgets.
    widgets: Vec<Contribution>,
    /// Pages the extension can open to visitors without an account.
    public: Vec<Contribution>,
    #[serde(skip_serializing_if = "Option::is_none")]
    setup: Option<Setup>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contribution {
    id: String,
    title: String,
    entry: String,
    /// File extensions concerned, for example `.csv`. Empty: every file.
    #[serde(default)]
    file_types: Vec<String>,
    /// For an action: also offer it on folders.
    #[serde(default)]
    folders: bool,
    /// SVG or PNG drawing, repainted in the person's colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
/// Stays in the folder, and points to nothing hidden.
pub fn relative(path: &str) -> bool {
    !path.is_empty() && Path::new(path).components().all(|c| matches!(c, Component::Normal(n) if !n.to_string_lossy().starts_with('.')))
}
/// Address allowed by `network:https://example.org`. Copied into a header: nothing else gets through.
fn network(permission: &str) -> Option<&str> {
    let url = permission.strip_prefix("network:")?;
    let host = url.strip_prefix("https://")?;
    (!host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b))).then_some(url)
}

fn load(state: &State, id: &str) -> std::result::Result<Manifest, String> {
    manifest(&state.extensions.join(id), id)
}
/// Reads and checks the manifest of the extension stored in `dir`.
pub fn manifest(dir: &Path, id: &str) -> std::result::Result<Manifest, String> {
    if !valid_id(id) {
        return Err("The folder name can only contain lowercase letters, digits and hyphens.".into());
    }
    let text = fs::read(dir.join("extension.json")).map_err(|_| "The extension.json file can’t be found.")?;
    let m: Manifest = serde_json::from_slice(&text).map_err(|e| format!("extension.json is invalid: {e}"))?;
    if m.api != API {
        return Err(format!("This extension needs API {}, this Attic provides API {API}.", m.api));
    }
    if let Some(p) = m.permissions.iter().find(|p| !PERMISSIONS.contains(&p.as_str()) && network(p).is_none()) {
        return Err(format!("Unknown permission: {p}"));
    }
    if m.is_full() && m.permissions.len() > 1 {
        return Err("“full” already gives every right: leave it alone in permissions.".into());
    }
    if (m.server.is_some() || m.script.is_some()) && !m.is_full() {
        return Err("“server” and “script” need the “full” permission.".into());
    }
    if let Some(s) = &m.server {
        if s.command.first().is_none_or(String::is_empty) {
            return Err("server.command is empty.".into());
        }
        let own = ["/api", "/apps", "/assets", "/dav", "/extensions", "/sdk"];
        if let Some(p) = s.paths.iter().find(|p| p.len() < 2 || !p.starts_with('/') || p.ends_with('/') || own.iter().any(|o| p.split('/').nth(1) == Some(&o[1..]))) {
            return Err(format!("The address “{p}” can’t be taken in server.paths."));
        }
    }
    if let Some(s) = m.script.as_ref().filter(|s| !relative(s) || !dir.join(s).is_file()) {
        return Err(format!("The script “{s}” can’t be found."));
    }
    let has = |p: &str| m.permissions.iter().any(|x| x == p || x == "full");
    // Anything that acts must be announced to the person before they accept.
    for (used, p) in [(!m.connections.is_empty(), "connections"), (m.background.is_some(), "background"), (!m.contributes.public.is_empty(), "public")] {
        if used && !has(p) {
            return Err(format!("Add “{p}” to permissions."));
        }
    }
    if !m.is_full() && has("endpoints") && m.background.is_none() {
        return Err("“endpoints” needs a background task, which gives the answers.".into());
    }
    if let Some(b) = &m.background {
        if !relative(&b.entry) || !dir.join(&b.entry).is_file() {
            return Err(format!("The script “{}” can’t be found.", b.entry));
        }
        if b.every.is_some_and(|e| !(5..=44_640).contains(&e)) {
            return Err("background.every goes from 5 minutes to 31 days.".into());
        }
        if let Some(o) = b.on.iter().find(|o| *o != "files") {
            return Err(format!("background.on doesn’t know “{o}”."));
        }
    }
    for k in &m.connections {
        let header = k.secret.as_ref().is_none_or(|s| s.header.parse::<header::HeaderName>().is_ok() && !["host", "cookie"].contains(&s.header.to_ascii_lowercase().as_str()));
        if !valid_id(&k.id) || !header {
            return Err(format!("Invalid connection: {}", k.id));
        }
    }
    if let Some(s) = &m.contributes.setup {
        if !relative(&s.entry) {
            return Err(format!("“entry” must stay inside the extension’s folder: {}", s.entry));
        }
        if !dir.join(&s.entry).is_file() {
            return Err(format!("The page “{}” can’t be found.", s.entry));
        }
    }
    for x in m.places() {
        if !valid_id(&x.id) {
            return Err(format!("Invalid id in contributes: {}", x.id));
        }
        if !relative(&x.entry) {
            return Err(format!("“entry” must stay inside the extension’s folder: {}", x.entry));
        }
        if !dir.join(&x.entry).is_file() {
            return Err(format!("The page “{}” can’t be found.", x.entry));
        }
        if let Some(i) = x.icon.as_ref().filter(|i| !relative(i) || !dir.join(i).is_file()) {
            return Err(format!("The icon “{i}” can’t be found."));
        }
    }
    Ok(m)
}
/// The manifest, if this person turned the extension on by accepting exactly the permissions it has today.
pub fn allowed(state: &State, user: &str, id: &str) -> Result<Manifest> {
    load(state, id)
        .ok()
        .filter(|m| accepted(state, user, id, m).is_ok_and(|a| a.as_ref() == Some(&m.permissions)))
        .ok_or_else(|| Error::new(StatusCode::FORBIDDEN, "This extension is not turned on."))
}
/// The full-access extensions turned on, by the person who manages Attic and for everyone.
pub fn full(state: &State) -> Result<Vec<(String, Manifest)>> {
    let ids: Vec<String> = state.db().prepare("SELECT DISTINCT e.id FROM extensions e JOIN users u ON u.id = e.user_id WHERE u.admin")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(ids.into_iter().filter_map(|id| allowed(state, "", &id).ok().filter(Manifest::is_full).map(|m| (id, m))).collect())
}
/// The permissions accepted by this person; for full access, by the one who manages Attic.
fn accepted(state: &State, user: &str, id: &str, m: &Manifest) -> Result<Option<Vec<String>>> {
    if !m.is_full() {
        return approved(state, user, id);
    }
    let by: Option<String> = state.db().query_row("SELECT e.user_id FROM extensions e JOIN users u ON u.id = e.user_id WHERE u.admin AND e.id = ?", [id], |r| r.get(0)).optional()?;
    by.map_or(Ok(None), |u| approved(state, &u, id))
}
fn approved(state: &State, user: &str, id: &str) -> Result<Option<Vec<String>>> {
    let saved: Option<String> = state
        .db()
        .query_row("SELECT permissions FROM extensions WHERE user_id = ? AND id = ?", [user, id], |r| r.get(0))
        .optional()?;
    Ok(saved.and_then(|s| serde_json::from_str(&s).ok()))
}

#[derive(Serialize)]
pub struct Listed {
    id: String,
    #[serde(flatten)]
    manifest: Option<Manifest>,
    enabled: bool,
    /// It was turned on, but now asks for other permissions.
    changed: bool,
    /// Its setup page is finished, or it has none.
    ready: bool,
    error: Option<String>,
    /// `attic`, a GitHub address, or nothing if the folder was dropped in by hand.
    source: Option<String>,
    /// What went wrong in the background task's last run.
    failure: Option<String>,
}
pub async fn list(Ax(state): Ax<State>, user: User, language: Language) -> Result<Json<Vec<Listed>>> {
    let mut all = vec![];
    for dir in fs::read_dir(&state.extensions)? {
        let dir = dir?;
        let id = dir.file_name().to_string_lossy().into_owned();
        if id.starts_with('.') || !dir.path().is_dir() {
            continue;
        }
        let (manifest, error) = match load(&state, &id) {
            Ok(m) => (Some(m.speak(language)), None),
            Err(e) => (None, Some(language.say(e))),
        };
        let accepted = manifest.as_ref().map(|m| accepted(&state, &user.id, &id, m)).transpose()?.flatten();
        let enabled = manifest.as_ref().is_some_and(|m| accepted.as_ref() == Some(&m.permissions));
        let changed = manifest.is_some() && accepted.is_some() && !enabled;
        let ready = !enabled || is_ready(&state.db(), &user.id, &id, manifest.as_ref().is_some_and(Manifest::is_full))?;
        let failure = state.db().query_row("SELECT error FROM extension_state WHERE user_id = ? AND extension = ?", [&user.id, &id], |r| r.get(0)).optional()?.flatten().filter(|_| enabled).or_else(|| crate::full::failure(&state, &id)).map(|f| language.say(f));
        all.push(Listed { id, manifest, enabled, changed, ready, error, source: catalog::origin(&dir.path()).map(|o| o.source), failure });
    }
    all.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Json(all))
}

#[derive(Deserialize)]
pub struct Switch {
    enabled: bool,
    /// The permissions shown to the person at the moment they accept.
    #[serde(default)]
    permissions: Vec<String>,
}
pub async fn switch(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Json(s): Json<Switch>) -> Result<Json<()>> {
    if !s.enabled {
        // What it saved stays: the person finds it again if they turn it back on.
        let everyone = load(&state, &id).is_ok_and(|m| m.is_full());
        if everyone && !user.admin {
            return Err(auth::admins_only());
        }
        let db = state.db();
        db.execute("DELETE FROM extensions WHERE (user_id = ? OR ?) AND id = ?", params![user.id, everyone, id])?;
        db.execute("DELETE FROM extension_state WHERE user_id = ? AND extension = ?", [&user.id, &id])?;
        drop(db);
        crate::full::sync(&state)?;
        state.touch();
        return Ok(Json(()));
    }
    let m = load(&state, &id).map_err(|e| Error(StatusCode::BAD_REQUEST, e))?;
    if m.permissions != s.permissions {
        return Err(Error::new(StatusCode::CONFLICT, "This extension’s permissions have changed. Read them again before accepting."));
    }
    if m.is_full() && !user.admin {
        return Err(auth::admins_only());
    }
    let permissions = serde_json::to_string(&m.permissions).map_err(crate::internal)?;
    let db = state.db();
    // Already set up once: accepting other permissions does not start everything over.
    db.execute(
        "INSERT INTO extensions (user_id, id, permissions, ready) VALUES (?, ?, ?, ?) ON CONFLICT (user_id, id) DO UPDATE SET permissions = excluded.permissions",
        params![user.id, id, permissions, m.contributes.setup.is_none()],
    )?;
    background::enroll(&db, &user.id, &id)?;
    drop(db);
    crate::full::sync(&state)?;
    Ok(Json(()))
}

/// For full access, the person who manages Attic set it up, once for everyone.
fn is_ready(db: &rusqlite::Connection, user: &str, id: &str, full: bool) -> rusqlite::Result<bool> {
    db.query_row("SELECT COALESCE(MAX(e.ready), 0) FROM extensions e JOIN users u ON u.id = e.user_id WHERE e.id = ?1 AND (e.user_id = ?2 OR (?3 AND u.admin))", params![id, user, full], |r| r.get(0))
}
/// The setup page has finished: the background task can start.
pub async fn ready(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    let m = allowed(&state, &user.id, &id)?;
    if m.is_full() && !user.admin {
        return Err(auth::admins_only());
    }
    state.db().execute("UPDATE extensions SET ready = 1 WHERE id = ? AND (user_id = ? OR ?)", params![id, user.id, m.is_full()])?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes everything an extension has saved, for everyone.
pub fn wipe(state: &State, id: &str) -> Result<()> {
    let mut db = state.db();
    let tx = db.transaction()?;
    tx.execute("DELETE FROM extensions WHERE id = ?", [id])?;
    for t in ["extension_data", "extension_state", "connections", "public_pages", "spaces", "endpoints"] {
        tx.execute(&format!("DELETE FROM {t} WHERE extension = ?"), [id])?;
    }
    let gone = crate::full::forget(&tx, id)?;
    tx.commit()?;
    drop(db);
    crate::items::erase(state, &gone)?;
    let data = state.dir.join("programs").join(id);
    if valid_id(id) && data.is_dir() {
        fs::remove_dir_all(data)?;
    }
    Ok(())
}

/// Serves an extension's files, confined by the browser's security policy:
/// a separate origin (no cookie, no access to the page), network limited to the declared addresses.
pub async fn asset(Ax(state): Ax<State>, UrlPath((id, path)): UrlPath<(String, String)>, req: Request) -> Result<Response> {
    let missing = || Error::new(StatusCode::NOT_FOUND, "Extension file not found.");
    let m = load(&state, &id).map_err(|_| missing())?;
    if !relative(&path) {
        return Err(missing());
    }
    let file = state.extensions.join(&id).join(&path);
    let mut res = tower_http::services::ServeFile::new(file).try_call(req).await?.map(Body::new);
    if m.is_full() && allowed(&state, "", &id).is_ok() {
        res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        res.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        res.extensions_mut().insert(crate::full::Free);
        return Ok(res);
    }
    let hosts: Vec<&str> = m.permissions.iter().filter_map(|p| network(p)).collect();
    let csp = format!(
        "default-src 'none'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
         img-src 'self' blob: data:; media-src blob: data:; font-src 'self' data:; worker-src blob:; connect-src blob: data: {}; \
         form-action 'none'; base-uri 'none'; frame-ancestors 'self'; sandbox allow-scripts allow-forms",
        hosts.join(" ")
    );
    let h = res.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_str(&csp).map_err(crate::internal)?);
    // An isolated page has an empty origin: without this, it could not load its own modules.
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    Ok(res)
}
