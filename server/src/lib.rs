pub mod accounts;
pub mod auth;
pub mod background;
pub mod catalog;
pub mod connections;
pub mod dav;
pub mod editor;
pub mod endpoints;
pub mod extensions;
pub mod files;
pub mod full;
pub mod groups;
pub mod host;
pub mod items;
pub mod language;
pub mod neighbors;
pub mod news;
pub mod pages;
pub mod photos;
pub mod passwords;
pub mod public;
pub mod sharing;
pub mod spaces;
pub mod sync;
pub mod thumbs;
pub mod twofactor;
pub mod uploads;
pub mod versions;
mod web;

use axum::{
    Json, Router,
    extract::Request,
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{any, delete, get, post, put},
};
use rusqlite::Connection;
use std::{
    collections::{HashMap, HashSet},
    fs,
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// An error meant for the person: HTTP code and a sentence that can be displayed.
#[derive(Debug)]
pub struct Error(pub StatusCode, pub String);
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(code: StatusCode, text: &str) -> Self {
        Error(code, text.into())
    }
    pub fn missing() -> Self {
        Error::new(StatusCode::NOT_FOUND, "This item no longer exists.")
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let mut res = (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response();
        res.extensions_mut().insert(language::Spoken(self.1));
        res
    }
}
fn internal(e: impl std::fmt::Display) -> Error {
    eprintln!("Internal error: {e}");
    Error::new(StatusCode::INTERNAL_SERVER_ERROR, "The server ran into an error.")
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        internal(e)
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::StorageFull {
            return Error::new(StatusCode::INSUFFICIENT_STORAGE, "There is not enough space left on the disk.");
        }
        internal(e)
    }
}

pub struct Inner {
    db: Mutex<Connection>,
    pub dir: PathBuf,
    pub extensions: PathBuf,
    /// Recent password failures, by address and by door (sign-in or public link).
    failures: Mutex<HashMap<(IpAddr, String), (u32, Instant)>>,
    /// Checking a password is expensive: two at a time at most.
    hashing: tokio::sync::Semaphore,
    /// The same for thumbnails.
    heavy: tokio::sync::Semaphore,
    /// One extension installation at a time.
    installing: tokio::sync::Mutex<()>,
    /// Where to download GitHub repositories, if not from GitHub (tests, mirror).
    pub github: std::sync::OnceLock<String>,
    /// Extension responses to other software: two at a time at most.
    answering: tokio::sync::Semaphore,
    /// What each background task has just written: (person, extension), item.
    own: Mutex<HashSet<((String, String), String)>>,
    /// Programs of the full-access extensions.
    programs: Mutex<full::Programs>,
    /// Address where they call Attic. Empty: none is started.
    pub home: std::sync::OnceLock<String>,
    dav: Mutex<dav::Desk>,
    /// Open texts, by file.
    editor: Mutex<editor::Desk>,
    /// Uploads being received.
    uploads: uploads::Slots,
    /// Changes on every write: browsers only reload the list when needed.
    revision: AtomicU64,
    /// Lock held as long as the server runs: never two servers on the same data.
    _lock: fs::File,
}
#[derive(Clone)]
pub struct State(Arc<Inner>);
impl std::ops::Deref for State {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl State {
    pub fn open(dir: &Path, extensions: &Path) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let lock = fs::File::create(dir.join("lock"))?;
        lock.try_lock().map_err(|_| "another Attic is already using this data folder")?;
        fs::create_dir_all(dir.join("uploads"))?;
        fs::create_dir_all(dir.join("files"))?;
        fs::create_dir_all(dir.join("thumbnails"))?;
        fs::create_dir_all(extensions)?;
        catalog::sweep(extensions)?;
        let db = connect(dir)?;
        let state = State(Arc::new(Inner {
            db: Mutex::new(db),
            dir: dir.into(),
            extensions: extensions.into(),
            failures: Mutex::default(),
            hashing: tokio::sync::Semaphore::new(2),
            heavy: tokio::sync::Semaphore::new(2),
            installing: Default::default(),
            github: Default::default(),
            answering: tokio::sync::Semaphore::new(2),
            own: Default::default(),
            programs: Default::default(),
            home: Default::default(),
            dav: Default::default(),
            editor: Default::default(),
            uploads: Default::default(),
            revision: AtomicU64::new(now() as u64),
            _lock: lock,
        }));
        items::sweep(&state)?;
        uploads::recover(&state)?;
        Ok(state)
    }
    /// To be called after every write visible in the list.
    pub fn touch(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
    }
    /// Puts everything into `attic.db` before stopping.
    pub fn close(&self) {
        full::stop_all(self);
        let _ = self.db().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
    }
    fn editor(&self) -> MutexGuard<'_, editor::Desk> {
        self.editor.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn dav(&self) -> MutexGuard<'_, dav::Desk> {
        self.dav.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}

const MIGRATIONS: &[&str] = &[include_str!("migrations/1.sql"), include_str!("migrations/2.sql"), include_str!("migrations/3.sql"), include_str!("migrations/4.sql"), include_str!("migrations/5.sql"), include_str!("migrations/6.sql"), include_str!("migrations/7.sql"), include_str!("migrations/8.sql"), include_str!("migrations/9.sql")];

/// Opens the database and brings it to this program's version, one step at a time.
fn connect(dir: &Path) -> std::result::Result<Connection, Box<dyn std::error::Error>> {
    let mut db = Connection::open(dir.join("attic.db"))?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;")?;
    let version = db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
    if version > MIGRATIONS.len() {
        return Err("this data comes from a newer version of Attic; update the program".into());
    }
    for (n, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = db.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", n as i64 + 1)?;
        tx.commit()?;
    }
    Ok(db)
}
/// Database of an Attic already installed, for the maintenance commands.
pub fn existing(dir: &Path) -> std::result::Result<Connection, Box<dyn std::error::Error>> {
    if !dir.join("attic.db").exists() {
        return Err(format!("no Attic in {} (set ATTIC_DATA_DIR)", dir.display()).into());
    }
    connect(dir)
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
/// Random id in hexadecimal.
pub fn random<const N: usize>() -> String {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("system random generator");
    hex(&b)
}
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn app(state: State) -> Router {
    Router::new()
        .route("/api/session", get(auth::session))
        .route("/api/signup", post(auth::signup))
        .route("/api/login", post(auth::login))
        .route("/api/logout", post(auth::logout))
        .route("/api/enter/{ticket}", get(full::entered))
        .route("/api/full/enter", post(full::enter))
        .route("/api/full/remote", get(full::remotes).post(full::show))
        .route("/api/full/remote/sent", post(full::sent))
        .route("/apps/{id}/", any(full::root))
        .route("/apps/{id}/{*path}", any(full::app))
        .route("/api/sessions", get(auth::sessions))
        .route("/api/sessions/{id}", delete(auth::disconnect))
        .route("/api/about", get(accounts::about))
        .route("/api/items", get(items::list).post(items::act))
        .route("/api/folders", post(items::create_folder))
        .route("/api/copies", post(items::copy))
        .route("/api/files", put(files::upload))
        .route("/api/files/{id}", get(files::download))
        .route("/api/files/{id}/thumbnail", get(thumbs::show))
        .route("/api/files/{id}/versions", get(versions::list))
        .route("/api/files/{id}/versions/{version}", get(versions::download).post(versions::restore).delete(versions::remove))
        .merge(uploads::routes())
        .route("/api/users", get(accounts::list))
        .route("/api/users/{id}", delete(accounts::remove))
        .route("/api/users/{id}/quota", put(accounts::limit))
        .route("/api/groups", get(groups::list).post(groups::create))
        .route("/api/groups/{id}", put(groups::change).delete(groups::remove))
        .route("/api/passwords", get(passwords::list).post(passwords::create))
        .route("/api/passwords/{id}", delete(passwords::remove))
        .route("/api/files/{id}/edit", get(editor::listen).post(editor::open).put(editor::change))
        .route("/api/neighbors", get(neighbors::list).post(neighbors::add))
        .route("/api/neighbors/incoming", post(neighbors::incoming))
        .route("/api/neighbors/{id}", get(neighbors::open).post(neighbors::unlock).delete(neighbors::remove))
        .route("/api/neighbors/{id}/files/{file}", get(neighbors::download))
        .route("/api/neighbors/{id}/files/{file}/thumbnail", get(neighbors::thumbnail))
        .route("/api/neighbors/{id}/archive", post(neighbors::archive))
        .route("/api/neighbors/{id}/keep", post(neighbors::keep))
        .route("/api/items/{id}/send", post(neighbors::send))
        .route("/api/activity", get(news::activity))
        .route("/api/items/{id}/comments", get(news::comments).post(news::comment))
        .route("/api/comments/{id}", delete(news::uncomment))
        .route("/api/notifications", get(news::notifications))
        .route("/api/notifications/read", post(news::seen))
        .route("/api/notifications/{id}", delete(news::dismiss))
        .route("/dav", any(dav::handle))
        .route("/dav/", any(dav::handle))
        .route("/dav/{*path}", any(dav::handle))
        .route("/api/invites", get(accounts::invites).post(accounts::invite))
        .route("/api/invites/check", post(accounts::check))
        .route("/api/invites/{id}", delete(accounts::cancel))
        .route("/api/sharing", get(sharing::all))
        .route("/api/items/{id}/sharing", get(sharing::show))
        .route("/api/items/{id}/sharing/{user}", put(sharing::give).delete(sharing::take))
        .route("/api/items/{id}/groups/{group}", put(sharing::give_group).delete(sharing::take_group))
        .route("/api/items/{id}/links", post(sharing::link))
        .route("/api/links/{token}", delete(sharing::unlink))
        .route("/api/public/{token}", get(public::open).post(public::unlock))
        .route("/api/public/{token}/files/{id}", get(public::download))
        .route("/api/public/{token}/files/{id}/thumbnail", get(public::thumbnail))
        .route("/api/public/{token}/archive", post(public::archive))
        .route("/api/password", post(auth::change))
        .route("/api/archive", post(files::archive))
        .route("/api/catalogue", get(catalog::show))
        .route("/api/extensions", get(extensions::list).post(catalog::install))
        .route("/api/extensions/{id}", post(extensions::switch).delete(catalog::remove))
        .route("/api/extensions/{id}/ready", post(extensions::ready))
        .route("/api/extensions/{id}/update", post(catalog::update))
        .route("/api/extensions/{id}/call", post(host::rpc))
        .route("/api/extensions/{id}/connections", post(connections::add))
        .route("/api/extensions/{id}/spaces/{space}/members", post(spaces::member))
        .route("/api/pages/{token}", get(pages::open).post(pages::answer))
        .route("/api/points/{token}/", any(endpoints::root))
        .route("/api/points/{token}/{*path}", any(endpoints::answer))
        .route("/api/2fa/start", post(twofactor::start))
        .route("/api/2fa/enable", post(twofactor::enable))
        .route("/api/2fa/disable", post(twofactor::disable))
        .route("/extensions/{id}/{*path}", get(extensions::asset))
        .fallback(full::fallback)
        .layer(middleware::from_fn(language::translate))
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

async fn security_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    if res.extensions().get::<full::Free>().is_some() {
        return res;
    }
    let h = res.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static(
        "default-src 'self'; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'self'",
    ));
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-cache"));
    res
}
