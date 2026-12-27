//! A file's history: replacing its content keeps the old one.
use crate::{
    Error, Result, State,
    auth::User,
    files,
    items::{self, Content, Item, Role},
    now,
};
use axum::{
    Json,
    extract::{Path as UrlPath, Query, Request, State as Ax},
    http::StatusCode,
    response::Response,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::path::Path;

/// Previous versions kept per file. Beyond that, the oldest is deleted.
pub const KEPT: i64 = 50;

/// Replaces a file's content. Returns the contents to delete from disk.
pub fn push(db: &Connection, dir: &Path, me: &str, item: &str, new: &Content, modified: i64) -> Result<Vec<String>> {
    // A file that is still empty has nothing to keep: much software creates it before filling it.
    let empty: Option<String> = db.query_row("SELECT CASE WHEN size = 0 THEN content END FROM items WHERE id = ?", [item], |r| r.get(0))?;
    if empty.is_none() {
        db.execute(
            "INSERT INTO versions (id, item_id, size, modified, sha256, added, author)
             SELECT content, id, size, modified, sha256, COALESCE(added, modified), author FROM items WHERE id = ?",
            [item],
        )?;
    }
    db.execute(
        "UPDATE items SET content = ?, size = ?, sha256 = ?, modified = ?, added = ?, author = ? WHERE id = ?",
        params![new.id, new.size, new.sha256, modified, now(), me, item],
    )?;
    let mut old: Vec<String> = db
        .prepare_cached("SELECT id FROM versions WHERE item_id = ? ORDER BY added DESC, rowid DESC LIMIT -1 OFFSET ?")?
        .query_map(params![item, KEPT], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    // A content kept elsewhere will be replaced there: only a copy present here can become a previous version.
    let away: Vec<String> = db.prepare_cached("SELECT v.id FROM versions v JOIN remote r ON r.content = v.id WHERE v.item_id = ?")?.query_map([item], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in away {
        db.execute("DELETE FROM remote WHERE content = ?", [&id])?;
        if !items::path_of(dir, &id).is_file() && !old.contains(&id) {
            old.push(id);
        }
    }
    old.extend(empty);
    for id in &old {
        db.execute("DELETE FROM versions WHERE id = ?", [id])?;
    }
    items::loosen(db, &old)?;
    Ok(old)
}

/// The history may contain what someone wanted to remove: one must be able to change the file to read it.
fn editable(db: &Connection, me: &str, id: &str) -> Result<Item> {
    items::readable(db, me, id).and_then(|i| if i.role >= Role::Edit { Ok(i) } else { Err(items::read_only()) })
}

#[derive(Serialize)]
pub struct Version {
    id: String,
    size: i64,
    modified: i64,
    added: i64,
    author: Option<String>,
}
#[derive(Serialize)]
pub struct History {
    /// Who sent the current content.
    author: Option<String>,
    kept: i64,
    versions: Vec<Version>,
}
pub async fn list(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<Json<History>> {
    let db = state.db();
    editable(&db, &user.id, &id)?;
    let author = db.query_row("SELECT u.name FROM items i LEFT JOIN users u ON u.id = i.author WHERE i.id = ?", [&id], |r| r.get(0))?;
    let versions = db
        .prepare(
            "SELECT v.id, v.size, v.modified, v.added, u.name FROM versions v LEFT JOIN users u ON u.id = v.author
             WHERE v.item_id = ? ORDER BY v.added DESC, v.rowid DESC",
        )?
        .query_map([&id], |r| Ok(Version { id: r.get(0)?, size: r.get(1)?, modified: r.get(2)?, added: r.get(3)?, author: r.get(4)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Json(History { author, kept: KEPT, versions }))
}

/// A version of this very file, with its date.
fn one(db: &Connection, item: &str, version: &str) -> Result<(Content, i64)> {
    db.query_row("SELECT id, size, sha256, modified FROM versions WHERE id = ? AND item_id = ?", [version, item], |r| {
        Ok((Content { id: r.get(0)?, size: r.get(1)?, sha256: r.get(2)? }, r.get(3)?))
    })
    .optional()?
    .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "This version no longer exists."))
}

pub async fn download(Ax(state): Ax<State>, user: User, UrlPath((id, version)): UrlPath<(String, String)>, Query(q): Query<files::Download>, req: Request) -> Result<Response> {
    let (item, content) = {
        let db = state.db();
        (editable(&db, &user.id, &id)?, one(&db, &id, &version)?.0)
    };
    files::serve(&state, &item.name, &content.id, q.download, req).await
}

/// Restores a previous version. Today's joins the history.
pub async fn restore(Ax(state): Ax<State>, user: User, UrlPath((id, version)): UrlPath<(String, String)>) -> Result<Json<Item>> {
    let (item, gone) = {
        let mut db = state.db();
        let tx = db.transaction()?;
        editable(&tx, &user.id, &id)?;
        let (content, modified) = one(&tx, &id, &version)?;
        tx.execute("DELETE FROM versions WHERE id = ?", [&version])?;
        let gone = push(&tx, &state.dir, &user.id, &id, &content, modified)?;
        let item = items::find(&tx, &user.id, &id)?;
        tx.commit()?;
        (item, gone)
    };
    state.touch();
    items::erase(&state, &gone)?;
    Ok(Json(item))
}

/// Removes a version without asking anyone: a passing state of a text being written.
pub fn forget(state: &State, item: &str, version: &str) -> Result<()> {
    {
        let mut db = state.db();
        let tx = db.transaction()?;
        if tx.execute("DELETE FROM versions WHERE id = ? AND item_id = ?", [version, item])? == 0 {
            return Ok(());
        }
        items::loosen(&tx, &[version.to_owned()])?;
        tx.commit()?;
    }
    state.touch();
    items::erase(state, &[version.to_owned()])
}
pub async fn remove(Ax(state): Ax<State>, user: User, UrlPath((id, version)): UrlPath<(String, String)>) -> Result<StatusCode> {
    {
        let mut db = state.db();
        let tx = db.transaction()?;
        items::owned(&tx, &user.id, &id)?;
        one(&tx, &id, &version)?;
        tx.execute("DELETE FROM versions WHERE id = ?", [&version])?;
        items::loosen(&tx, std::slice::from_ref(&version))?;
        tx.commit()?;
    }
    state.touch();
    items::erase(&state, &[version])?;
    Ok(StatusCode::NO_CONTENT)
}
