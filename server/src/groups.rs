//! Groups of people, kept by the person who manages Attic. Sharing with a group works like sharing with someone.
use crate::{
    Error, Result, State,
    auth::{Admin, User},
    random,
};
use axum::{
    Json,
    extract::{Path as UrlPath, State as Ax},
    http::StatusCode,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
pub struct Group {
    id: String,
    name: String,
    /// People's ids.
    members: Vec<String>,
}
pub async fn list(Ax(state): Ax<State>, _: User) -> Result<Json<Vec<Group>>> {
    let db = state.db();
    let mut all: Vec<Group> = db.prepare("SELECT id, name FROM groups ORDER BY name")?.query_map([], |r| Ok(Group { id: r.get(0)?, name: r.get(1)?, members: vec![] }))?.collect::<rusqlite::Result<_>>()?;
    for g in &mut all {
        g.members = db.prepare_cached("SELECT user_id FROM members WHERE group_id = ?")?.query_map([&g.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    }
    Ok(Json(all))
}
#[derive(Deserialize)]
pub struct Change {
    name: String,
    members: Vec<String>,
}
/// Writes the name and the list of people; an account deleted meanwhile is left out.
fn write(db: &Connection, id: &str, c: &Change) -> Result<()> {
    let name = c.name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(Error::new(StatusCode::BAD_REQUEST, "Enter a name."));
    }
    if db.query_row("SELECT EXISTS (SELECT 1 FROM groups WHERE name = ? AND id <> ?)", [name, id], |r| r.get(0))? {
        return Err(Error::new(StatusCode::CONFLICT, "A group already has this name."));
    }
    db.execute("INSERT INTO groups VALUES (?, ?) ON CONFLICT (id) DO UPDATE SET name = excluded.name", [id, name])?;
    db.execute("DELETE FROM members WHERE group_id = ?", [id])?;
    for m in &c.members {
        db.execute("INSERT OR IGNORE INTO members SELECT ?, id FROM users WHERE id = ?", [id, m])?;
    }
    Ok(())
}
pub async fn create(Ax(state): Ax<State>, _: Admin, Json(c): Json<Change>) -> Result<Json<serde_json::Value>> {
    let id = random::<16>();
    let mut db = state.db();
    let tx = db.transaction()?;
    write(&tx, &id, &c)?;
    tx.commit()?;
    Ok(Json(serde_json::json!({ "id": id })))
}
pub async fn change(Ax(state): Ax<State>, _: Admin, UrlPath(id): UrlPath<String>, Json(c): Json<Change>) -> Result<StatusCode> {
    let mut db = state.db();
    let tx = db.transaction()?;
    if !tx.query_row("SELECT EXISTS (SELECT 1 FROM groups WHERE id = ?)", [&id], |r| r.get(0))? {
        return Err(Error::new(StatusCode::NOT_FOUND, "This group no longer exists."));
    }
    write(&tx, &id, &c)?;
    tx.commit()?;
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}
/// The shares made with this group disappear with it.
pub async fn remove(Ax(state): Ax<State>, _: Admin, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    state.db().execute("DELETE FROM groups WHERE id = ?", params![id])?;
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}
