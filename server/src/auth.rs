use crate::{Error, Result, State, accounts, full, hex, language::Language, now, passwords, random, twofactor};
use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum::{
    Json,
    extract::{ConnectInfo, FromRequestParts, Path as UrlPath, State as Ax},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};

const DAYS: i64 = 30;
const MAX_FAILURES: u32 = 10;
const LOCK: Duration = Duration::from_secs(15 * 60);

/// The signed-in person. An endpoint that asks for one is protected.
#[derive(Clone)]
pub struct User {
    pub id: String,
    pub name: String,
    pub admin: bool,
}
impl FromRequestParts<State> for User {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, state: &State) -> Result<Self> {
        if passwords::opens(parts.uri.path()) {
            let Ok(Ip(ip)) = Ip::from_request_parts(parts, state).await;
            if let Some(u) = passwords::check(state, ip, &parts.headers)? {
                return Ok(u);
            }
        }
        current(state, &parts.headers)?.ok_or_else(|| Error::new(StatusCode::UNAUTHORIZED, "Sign in to continue."))
    }
}

pub fn admins_only() -> Error {
    Error::new(StatusCode::FORBIDDEN, "Only the person who manages this Attic can do that.")
}
/// The person who manages the accounts.
pub struct Admin(pub User);
impl FromRequestParts<State> for Admin {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, state: &State) -> Result<Self> {
        let user = User::from_request_parts(parts, state).await?;
        if user.admin { Ok(Admin(user)) } else { Err(admins_only()) }
    }
}

pub struct Ip(pub IpAddr);
impl<S: Sync> FromRequestParts<S> for Ip {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(p: &mut Parts, _: &S) -> std::result::Result<Self, Self::Rejection> {
        Ok(Ip(p.extensions.get::<ConnectInfo<SocketAddr>>().map_or(Ipv4Addr::LOCALHOST.into(), |c| c.0.ip())))
    }
}

pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(header::COOKIE)?.to_str().ok()?.split(';').find_map(|c| c.trim().strip_prefix(name)?.strip_prefix('='))
}
fn token(headers: &HeaderMap) -> Option<String> {
    cookie_value(headers, "attic").map(fingerprint)
}
fn current(state: &State, headers: &HeaderMap) -> Result<Option<User>> {
    if let Some(u) = full::acting(state, headers)? {
        return Ok(Some(u));
    }
    signed_in(state, headers)
}
/// The person whose browser has an open session.
pub fn signed_in(state: &State, headers: &HeaderMap) -> Result<Option<User>> {
    let Some(t) = token(headers) else { return Ok(None) };
    let db = state.db();
    // One write per hour at most: enough to know when a device was last used.
    db.execute(
        "UPDATE sessions SET seen = ?1, device = ?2 WHERE token = ?3 AND seen < ?1 - 3600000",
        params![now(), device(headers), t],
    )?;
    Ok(db
        .query_row(
            "SELECT u.id, u.name, u.admin FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token = ? AND s.expires > ?",
            params![t, now()],
            |r| Ok(User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)? }),
        )
        .optional()?)
}

fn cookie(headers: &HeaderMap, value: &str, age: i64) -> String {
    cookie_for(headers, "attic", value, "/", age)
}
pub fn cookie_for(headers: &HeaderMap, name: &str, value: &str, path: &str, age: i64) -> String {
    // Behind an HTTPS server, the cookie must never travel in the clear again.
    let https = headers.get("x-forwarded-proto").is_some_and(|v| v == "https");
    format!("{name}={value}; Path={path}; HttpOnly; SameSite=Strict; Max-Age={age}{}", if https { "; Secure" } else { "" })
}
/// Browser and system, as the device announces them.
fn device(headers: &HeaderMap) -> Option<String> {
    Some(headers.get(header::USER_AGENT)?.to_str().ok()?.chars().take(300).collect())
}
pub fn start(state: &State, headers: &HeaderMap, user: &str, name: &str, admin: bool) -> Result<Response> {
    let raw = random::<32>();
    let db = state.db();
    db.execute("DELETE FROM sessions WHERE expires <= ?", [now()])?;
    db.execute(
        "INSERT INTO sessions (token, user_id, expires, device, seen) VALUES (?, ?, ?, ?, ?)",
        params![fingerprint(&raw), user, now() + DAYS * 86_400_000, device(headers), now()],
    )?;
    Ok(([(header::SET_COOKIE, cookie(headers, &raw, DAYS * 86_400))], Json(serde_json::json!({ "name": name, "admin": admin }))).into_response())
}

pub async fn session(Ax(state): Ax<State>, headers: HeaderMap, language: Language) -> Result<Json<serde_json::Value>> {
    let user = current(&state, &headers)?;
    let two_factor = user.as_ref().map(|u| twofactor::enabled(&state.db(), &u.id)).transpose()?.unwrap_or(false);
    // An extension's account: its password is not here.
    let outside: bool = state.db().query_row("SELECT EXISTS (SELECT 1 FROM outside WHERE user_id = ?)", [user.as_ref().map(|u| &u.id)], |r| r.get(0))?;
    let ready: bool = state.db().query_row("SELECT EXISTS (SELECT 1 FROM users)", [], |r| r.get(0))?;
    Ok(Json(serde_json::json!({ "name": user.as_ref().map(|u| &u.name), "admin": user.as_ref().is_some_and(|u| u.admin), "twoFactor": two_factor, "outside": outside, "signIn": full::doors(&state, language), "signup": !ready })))
}

#[derive(Deserialize)]
pub struct Credentials {
    name: String,
    password: String,
    /// Invitation token, required as soon as a first account exists.
    #[serde(default)]
    invite: Option<String>,
    /// One-time code, if two-factor authentication is on.
    #[serde(default)]
    code: Option<String>,
}

pub async fn hashing<T: Send + 'static>(state: &State, f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    let _permit = state.hashing.acquire().await.map_err(crate::internal)?;
    tokio::task::spawn_blocking(f).await.map_err(crate::internal)
}

pub fn nameless() -> Error {
    Error::new(StatusCode::BAD_REQUEST, "Enter a name.")
}
pub fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 100 || name.chars().any(char::is_control) { Err(nameless()) } else { Ok(name.into()) }
}
fn check_password(p: &str) -> Result<()> {
    match p.chars().count() {
        0..10 => Err(Error::new(StatusCode::BAD_REQUEST, "The password must be at least 10 characters long.")),
        10..=200 => Ok(()),
        _ => Err(Error::new(StatusCode::BAD_REQUEST, "The password is too long.")),
    }
}
pub fn matches(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}
pub fn hash(password: &str) -> Result<String> {
    Ok(Argon2::default().hash_password(password.as_bytes()).map_err(crate::internal)?.to_string())
}

/// Creates an account. The first one manages the others; the next ones need an invitation, valid once.
pub async fn signup(Ax(state): Ax<State>, headers: HeaderMap, Json(c): Json<Credentials>) -> Result<Response> {
    let name = check_name(&c.name)?;
    check_password(&c.password)?;
    let invite = c.invite.as_deref().map(fingerprint);
    // Checked before the costly password computation, then again when writing.
    welcome(&state.db(), &name, invite.as_deref())?;
    let hash = hashing(&state, move || hash(&c.password)).await??;
    let id = random::<16>();
    let first = {
        let mut db = state.db();
        let tx = db.transaction()?;
        let first = welcome(&tx, &name, invite.as_deref())?;
        tx.execute("INSERT INTO users (id, name, password, admin) VALUES (?, ?, ?, ?)", params![id, name, hash, first])?;
        if let Some(i) = &invite {
            tx.execute("DELETE FROM invites WHERE token = ?", [i])?;
        }
        tx.commit()?;
        first
    };
    start(&state, &headers, &id, &name, first)
}
/// Checks that this account can be created; true if it is the first.
fn welcome(db: &Connection, name: &str, invite: Option<&str>) -> Result<bool> {
    if !db.query_row("SELECT EXISTS (SELECT 1 FROM users)", [], |r| r.get(0))? {
        return Ok(true);
    }
    let Some(i) = invite else { return Err(Error::new(StatusCode::CONFLICT, "This Attic already has an account. Sign in.")) };
    accounts::invited(db, i)?;
    if db.query_row("SELECT EXISTS (SELECT 1 FROM users WHERE name = ?)", [name], |r| r.get(0))? {
        return Err(Error::new(StatusCode::CONFLICT, "This name is already taken. Choose another one."));
    }
    Ok(false)
}
/// What we keep of a secret token.
pub fn fingerprint(token: &str) -> String {
    hex(&Sha256::digest(token))
}

/// Counts a password attempt; refuses beyond the limit.
/// `what` separates the counters: hammering a public link does not block other people's sign-in.
pub fn attempt(state: &State, ip: IpAddr, what: &str) -> Result<()> {
    attempt_up_to(state, ip, what, MAX_FAILURES)
}
pub fn attempt_up_to(state: &State, ip: IpAddr, what: &str, max: u32) -> Result<()> {
    // Counted before the check, so that simultaneous attempts cannot slip through.
    let mut f = state.failures.lock().unwrap_or_else(|e| e.into_inner());
    f.retain(|_, (_, t)| t.elapsed() < LOCK);
    let (count, last) = f.entry((ip, what.into())).or_insert((0, Instant::now()));
    if *count >= max {
        return Err(Error::new(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Try again in fifteen minutes."));
    }
    *count += 1;
    *last = Instant::now();
    Ok(())
}
pub fn forgive(state: &State, ip: IpAddr, what: &str) {
    state.failures.lock().unwrap_or_else(|e| e.into_inner()).remove(&(ip, what.into()));
}

pub async fn login(Ax(state): Ax<State>, Ip(ip): Ip, headers: HeaderMap, Json(c): Json<Credentials>) -> Result<Response> {
    attempt(&state, ip, "")?;
    let found = state
        .db()
        .query_row("SELECT id, name, password, admin FROM users WHERE name = ?", [c.name.trim()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?))
        })
        .optional()?;
    let ok = hashing(&state, {
        let (hash, password) = (found.as_ref().map(|f| f.2.clone()), c.password.clone());
        move || match hash {
            Some(h) => matches(&password, &h),
            // Takes the same time when the account does not exist, so as not to reveal it.
            None => {
                let _ = Argon2::default().hash_password(password.as_bytes());
                false
            }
        }
    })
    .await?;
    match found {
        Some((id, name, _, admin)) if ok => {
            if twofactor::enabled(&state.db(), &id)? {
                let code = c.code.as_deref().filter(|c| !c.trim().is_empty());
                let code = code.ok_or_else(|| Error::new(StatusCode::PRECONDITION_REQUIRED, "Enter the code shown by your authenticator app."))?;
                twofactor::verify(&state, &id, code)?;
            }
            forgive(&state, ip, "");
            start(&state, &headers, &id, &name, admin)
        }
        // Unknown here: an extension (LDAP…) may recognise it.
        _ => match full::password(&state, c.name.trim(), &c.password).await? {
            Some(u) => {
                forgive(&state, ip, "");
                start(&state, &headers, &u.id, &u.name, u.admin)
            }
            None => Err(Error::new(StatusCode::UNAUTHORIZED, "Wrong name or password.")),
        },
    }
}

pub async fn logout(Ax(state): Ax<State>, headers: HeaderMap) -> Result<Response> {
    if let Some(t) = token(&headers) {
        state.db().execute("DELETE FROM sessions WHERE token = ?", [t])?;
    }
    Ok(([(header::SET_COOKIE, cookie(&headers, "", 0))], StatusCode::NO_CONTENT).into_response())
}

/// Asks for the password again before a sensitive action.
pub async fn confirm(state: &State, user: &User, ip: IpAddr, password: String) -> Result<()> {
    attempt(state, ip, "")?;
    let hash: String = state.db().query_row("SELECT password FROM users WHERE id = ?", [&user.id], |r| r.get(0))?;
    if !hashing(state, move || matches(&password, &hash)).await? {
        return Err(Error::new(StatusCode::FORBIDDEN, "The current password is wrong."));
    }
    forgive(state, ip, "");
    Ok(())
}

#[derive(Deserialize)]
pub struct Change {
    current: String,
    new: String,
}
/// Changes the password and closes the sessions open on other devices.
pub async fn change(Ax(state): Ax<State>, user: User, Ip(ip): Ip, headers: HeaderMap, Json(c): Json<Change>) -> Result<StatusCode> {
    check_password(&c.new)?;
    confirm(&state, &user, ip, c.current).await?;
    let new = hashing(&state, move || hash(&c.new)).await??;
    let mut db = state.db();
    let tx = db.transaction()?;
    tx.execute("UPDATE users SET password = ? WHERE id = ?", [&new, &user.id])?;
    tx.execute("DELETE FROM sessions WHERE user_id = ? AND token IS NOT ?", params![user.id, token(&headers)])?;
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct Session {
    /// Hash of the token: it identifies the session without letting anyone use it.
    id: String,
    device: Option<String>,
    seen: i64,
    /// This is the device asking.
    current: bool,
}
pub async fn sessions(Ax(state): Ax<State>, user: User, headers: HeaderMap) -> Result<Json<Vec<Session>>> {
    let db = state.db();
    let mut q = db.prepare("SELECT token, device, seen, token IS ?2 FROM sessions WHERE user_id = ?1 AND expires > ?3 ORDER BY 4 DESC, seen DESC")?;
    let all = q.query_map(params![user.id, token(&headers), now()], |r| Ok(Session { id: r.get(0)?, device: r.get(1)?, seen: r.get(2)?, current: r.get(3)? }))?;
    Ok(Json(all.collect::<rusqlite::Result<_>>()?))
}
/// Signs out one of the person's devices.
pub async fn disconnect(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    state.db().execute("DELETE FROM sessions WHERE token = ? AND user_id = ?", params![id, user.id])?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lost password or phone: draws a new password, turns off two-factor authentication and closes every session.
pub fn reset(db: &Connection, name: &str) -> std::result::Result<String, String> {
    let raw = random::<10>();
    let password = [&raw[..5], &raw[5..10], &raw[10..15], &raw[15..]].join("-");
    let hash = hash(&password).map_err(|e| e.1)?;
    let done = db.execute("UPDATE users SET password = ? WHERE name = ?", [&hash, name]).map_err(|e| e.to_string())?;
    if done == 0 {
        return Err(format!("no account is called “{name}”"));
    }
    let id: String = db.query_row("SELECT id FROM users WHERE name = ?", [name], |r| r.get(0)).map_err(|e| e.to_string())?;
    twofactor::clear(db, &id).map_err(|e| e.to_string())?;
    db.execute("DELETE FROM sessions WHERE user_id = ?", [&id]).map_err(|e| e.to_string())?;
    db.execute("DELETE FROM app_passwords WHERE user_id = ?", [&id]).map_err(|e| e.to_string())?;
    Ok(password)
}
