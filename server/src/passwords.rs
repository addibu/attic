//! Passwords for other software: a file manager, a phone app, synchronisation.
//! The real password and the phone code are never used there, and each one can be removed separately.
use crate::{
    Error, Result, State,
    auth::{self, User, fingerprint},
    now, random,
};
use axum::{
    Json,
    extract::{Path as UrlPath, State as Ax},
    http::{HeaderMap, StatusCode, header},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// What such a password opens in the API: the files, and nothing of the settings, accounts or shares.
pub fn opens(path: &str) -> bool {
    ["/api/items", "/api/folders", "/api/files", "/api/uploads"].contains(&path) || path.starts_with("/api/files/") || path.starts_with("/api/uploads/")
}
/// `None` if nothing was given. The secret is long and drawn at random: a plain hash is enough.
pub fn check(state: &State, ip: IpAddr, headers: &HeaderMap) -> Result<Option<User>> {
    let Some(given) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()?.strip_prefix("Basic ")).and_then(|b| String::from_utf8(BASE64_STANDARD.decode(b.trim()).ok()?).ok()) else {
        return Ok(None);
    };
    let (name, secret) = given.split_once(':').unwrap_or_default();
    let secret = fingerprint(&secret.replace([' ', '-'], ""));
    let found = {
        let db = state.db();
        let found = db
            .prepare_cached("SELECT u.id, u.name, u.admin FROM app_passwords p JOIN users u ON u.id = p.user_id WHERE p.secret = ? AND u.name = ?")?
            .query_row([secret.as_str(), name.trim()], |r| Ok(User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)? }))
            .optional()?;
        if found.is_some() {
            db.prepare_cached("UPDATE app_passwords SET seen = ?1 WHERE secret = ?2 AND COALESCE(seen, 0) < ?1 - 3600000")?.execute(params![now(), secret])?;
        }
        found
    };
    if found.is_none() {
        auth::attempt_up_to(state, ip, "application", 100)?;
        return Err(Error::new(StatusCode::UNAUTHORIZED, "Wrong name or app password."));
    }
    Ok(found)
}

#[derive(Serialize)]
pub struct Password {
    id: String,
    name: String,
    created: i64,
    seen: Option<i64>,
    /// Given only once, on creation.
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<String>,
}
pub async fn list(Ax(state): Ax<State>, user: User) -> Result<Json<Vec<Password>>> {
    let db = state.db();
    let mut q = db.prepare("SELECT id, name, created, seen FROM app_passwords WHERE user_id = ? ORDER BY created")?;
    let all = q.query_map([&user.id], |r| Ok(Password { id: r.get(0)?, name: r.get(1)?, created: r.get(2)?, seen: r.get(3)?, password: None }))?;
    Ok(Json(all.collect::<rusqlite::Result<_>>()?))
}
#[derive(Deserialize)]
pub struct New {
    name: String,
}
pub async fn create(Ax(state): Ax<State>, user: User, Json(n): Json<New>) -> Result<Json<Password>> {
    let name = auth::check_name(&n.name)?;
    let raw = random::<12>();
    let password = raw.as_bytes().chunks(6).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect::<Vec<_>>().join("-");
    let new = Password { id: random::<16>(), name, created: now(), seen: None, password: Some(password) };
    let db = state.db();
    let count: i64 = db.query_row("SELECT COUNT(*) FROM app_passwords WHERE user_id = ?", [&user.id], |r| r.get(0))?;
    if count >= 50 {
        return Err(Error::new(StatusCode::CONFLICT, "You already have 50 app passwords. Remove one."));
    }
    db.execute("INSERT INTO app_passwords (id, user_id, name, secret, created) VALUES (?, ?, ?, ?, ?)", params![new.id, user.id, new.name, fingerprint(&raw), new.created])?;
    Ok(Json(new))
}
pub async fn remove(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    state.db().execute("DELETE FROM app_passwords WHERE id = ? AND user_id = ?", [&id, &user.id])?;
    Ok(StatusCode::NO_CONTENT)
}
