//! Several people on the same Attic: invitations and the list of accounts.
use crate::{
    Error, Result, State,
    auth::{Admin, User, fingerprint},
    items, now, random, uploads,
};
use axum::{
    Json,
    extract::{Path as UrlPath, State as Ax},
    http::StatusCode,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

const INVITE_DAYS: i64 = 7;

/// Checks that an invitation is still valid.
pub fn invited(db: &Connection, fingerprint: &str) -> Result<()> {
    if db.query_row("SELECT EXISTS (SELECT 1 FROM invites WHERE token = ? AND expires > ?)", params![fingerprint, now()], |r| r.get(0))? {
        return Ok(());
    }
    Err(Error::new(StatusCode::NOT_FOUND, "This invitation has already been used or is no longer valid. Ask for another one."))
}

#[derive(Serialize)]
pub struct Person {
    id: String,
    name: String,
    admin: bool,
    /// This is the person asking.
    me: bool,
    /// Space used, trash and previous versions included. Only for the person who manages Attic.
    #[serde(skip_serializing_if = "Option::is_none")]
    used: Option<i64>,
    /// Space allowed, in bytes; absent when there is no limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    quota: Option<i64>,
}
/// Visible to every account: people need to know who they can share with.
pub async fn list(Ax(state): Ax<State>, user: User) -> Result<Json<Vec<Person>>> {
    let db = state.db();
    let mut q = db.prepare(
        "SELECT u.id, u.name, u.admin, u.id = ?1, CASE WHEN ?2 THEN
           (SELECT COALESCE(SUM(size), 0) FROM items WHERE owner_id = u.id)
           + (SELECT COALESCE(SUM(v.size), 0) FROM versions v JOIN items i ON i.id = v.item_id WHERE i.owner_id = u.id) END, CASE WHEN ?2 THEN u.quota END
         FROM users u ORDER BY u.name",
    )?;
    let all = q.query_map(params![user.id, user.admin], |r| Ok(Person { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)?, me: r.get(3)?, used: r.get(4)?, quota: r.get(5)? }))?;
    Ok(Json(all.collect::<rusqlite::Result<_>>()?))
}

/// Refuses what would exceed the space allowed. `extra`: bytes announced but not saved yet.
/// What an extension keeps elsewhere does not count.
pub fn allow(db: &Connection, owner: &str, extra: i64) -> Result<()> {
    let Some(quota) = db.prepare_cached("SELECT quota FROM users WHERE id = ?")?.query_row([owner], |r| r.get::<_, Option<i64>>(0))? else { return Ok(()) };
    if used(db, owner)?.saturating_add(extra) > quota {
        return Err(Error::new(StatusCode::INSUFFICIENT_STORAGE, "This account’s storage is full. Empty the trash, or ask the person who runs this Attic for more space."));
    }
    Ok(())
}
pub fn used(db: &Connection, owner: &str) -> Result<i64> {
    Ok(db
        .prepare_cached(
            "SELECT (SELECT COALESCE(SUM(size), 0) FROM items WHERE owner_id = ?1 AND content NOT IN (SELECT content FROM remote))
               + (SELECT COALESCE(SUM(v.size), 0) FROM versions v JOIN items i ON i.id = v.item_id WHERE i.owner_id = ?1)",
        )?
        .query_row([owner], |r| r.get(0))?)
}
#[derive(Deserialize)]
pub struct Quota {
    quota: Option<i64>,
}
pub async fn limit(Ax(state): Ax<State>, _: Admin, UrlPath(id): UrlPath<String>, Json(q): Json<Quota>) -> Result<StatusCode> {
    if q.quota.is_some_and(|q| q < 0) {
        return Err(Error::new(StatusCode::BAD_REQUEST, "The storage limit must be a positive number."));
    }
    if state.db().execute("UPDATE users SET quota = ? WHERE id = ?", params![q.quota, id])? == 0 {
        return Err(Error::new(StatusCode::NOT_FOUND, "This account no longer exists."));
    }
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes an account AND all its files.
pub async fn remove(Ax(state): Ax<State>, Admin(me): Admin, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    if id == me.id {
        return Err(Error::new(StatusCode::CONFLICT, "You can’t delete your own account."));
    }
    let (gone, sending) = {
        let mut db = state.db();
        let tx = db.transaction()?;
        let ids = |sql: &str| -> Result<Vec<String>> { Ok(tx.prepare(sql)?.query_map([&id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?) };
        let sending = ids("SELECT id FROM uploads WHERE user_id = ?")?;
        let mut gone = vec![];
        for root in ids("SELECT id FROM items WHERE owner_id = ? AND parent_id IS NULL")? {
            gone.extend(items::delete(&tx, &root)?);
        }
        if tx.execute("DELETE FROM users WHERE id = ?", [&id])? == 0 {
            return Err(Error::new(StatusCode::NOT_FOUND, "This account no longer exists."));
        }
        tx.commit()?;
        (gone, sending)
    };
    state.touch();
    uploads::forget(&state, &sending);
    items::erase(&state, &gone)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct Invite {
    id: String,
    expires: i64,
    /// Given only once, on creation.
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<String>,
}
pub async fn invite(Ax(state): Ax<State>, _: Admin) -> Result<Json<Invite>> {
    let token = random::<16>();
    let (id, expires) = (fingerprint(&token), now() + INVITE_DAYS * 86_400_000);
    state.db().execute("INSERT INTO invites VALUES (?, ?)", params![id, expires])?;
    Ok(Json(Invite { id, expires, token: Some(token) }))
}
pub async fn invites(Ax(state): Ax<State>, _: Admin) -> Result<Json<Vec<Invite>>> {
    let db = state.db();
    let mut q = db.prepare("SELECT token, expires FROM invites WHERE expires > ? ORDER BY expires")?;
    let all = q.query_map([now()], |r| Ok(Invite { id: r.get(0)?, expires: r.get(1)?, token: None }))?;
    Ok(Json(all.collect::<rusqlite::Result<_>>()?))
}
pub async fn cancel(Ax(state): Ax<State>, _: Admin, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    state.db().execute("DELETE FROM invites WHERE token = ?", [&id])?;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
pub struct Check {
    token: String,
}
/// Tells people that an invitation has expired before they fill in the form.
pub async fn check(Ax(state): Ax<State>, Json(c): Json<Check>) -> Result<StatusCode> {
    invited(&state.db(), &fingerprint(&c.token))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Program version and, for the person who manages Attic, where the data is.
pub async fn about(Ax(state): Ax<State>, user: User) -> Result<Json<serde_json::Value>> {
    let data = if user.admin { Some(state.dir.canonicalize()?) } else { None };
    Ok(Json(serde_json::json!({ "version": env!("CARGO_PKG_VERSION"), "data": data })))
}
