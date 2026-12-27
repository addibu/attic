//! What happened: activity log, comments and notifications.
use crate::{
    Error, Result, State,
    auth::User,
    items::{self, Item, Role},
    now, random,
};
use axum::{
    Json,
    extract::{Path as UrlPath, Query, State as Ax},
    http::StatusCode,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

const KEPT_DAYS: i64 = 90;
const HOUR: i64 = 3_600_000;
const PAGE: usize = 60;
const LONGEST: usize = 5000;

/// Adds a line to the log. `kind`: add, change, rename, move, trash, restore, share or comment.
pub fn record(db: &Connection, me: &str, kind: &str, item: &str, detail: Option<&str>) -> Result<()> {
    if kind == "change" {
        // A file being written gives a single line, not one per save.
        let last: Option<(i64, String)> = db
            .prepare_cached("SELECT id, kind FROM activity WHERE item_id = ? AND actor = ? AND at > ? ORDER BY id DESC LIMIT 1")?
            .query_row(params![item, me, now() - HOUR], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        match last {
            Some((_, k)) if k == "add" => return Ok(()),
            Some((id, k)) if k == "change" => {
                db.execute("DELETE FROM activity WHERE id = ?", [id])?;
            }
            _ => {}
        }
    }
    db.prepare_cached("INSERT INTO activity (at, actor, kind, item_id, name, detail) SELECT ?, ?, ?, id, name, ? FROM items WHERE id = ?")?.execute(params![now(), me, kind, detail, item])?;
    Ok(())
}
pub fn notify(db: &Connection, to: &str, kind: &str, actor: &str, item: &Item, detail: Option<&str>) -> Result<()> {
    db.execute(
        "INSERT INTO notifications (user_id, at, kind, actor, item_id, name, detail) VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![to, now(), kind, actor, item.id, item.name, detail],
    )?;
    Ok(())
}
pub fn forget(db: &Connection) -> Result<()> {
    let old = now() - KEPT_DAYS * 24 * HOUR;
    db.execute("DELETE FROM activity WHERE at < ?", [old])?;
    db.execute("DELETE FROM notifications WHERE at < ?", [old])?;
    Ok(())
}

#[derive(Deserialize)]
pub struct Page {
    /// A single item.
    item: Option<String>,
    /// Next page: lines older than this one.
    before: Option<i64>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    id: i64,
    at: i64,
    /// Empty if the account no longer exists.
    actor: Option<String>,
    me: bool,
    kind: String,
    item_id: String,
    /// The item's name at that time.
    name: String,
    detail: Option<String>,
}
#[derive(Serialize)]
pub struct Log {
    events: Vec<Event>,
    more: bool,
}
pub async fn activity(Ax(state): Ax<State>, user: User, Query(p): Query<Page>) -> Result<Json<Log>> {
    let db = state.db();
    if let Some(i) = &p.item {
        items::find(&db, &user.id, i)?;
    }
    let mut q = db.prepare(
        "SELECT a.id, a.at, u.name, a.actor IS ?1, a.kind, a.item_id, a.name, a.detail FROM activity a LEFT JOIN users u ON u.id = a.actor
         WHERE a.id < ?2 AND (?3 IS NULL OR a.item_id = ?3) ORDER BY a.id DESC",
    )?;
    let mut events = vec![];
    let mut more = false;
    for e in q.query_map(params![user.id, p.before.unwrap_or(i64::MAX), p.item], |r| {
        Ok(Event { id: r.get(0)?, at: r.get(1)?, actor: r.get(2)?, me: r.get(3)?, kind: r.get(4)?, item_id: r.get(5)?, name: r.get(6)?, detail: r.get(7)? })
    })? {
        let mut e = e?;
        let Ok(item) = items::find(&db, &user.id, &e.item_id) else { continue };
        if item.role != Role::Owner {
            // Who its owner shares it with, and its former names, are nobody else's business.
            if e.kind == "share" {
                continue;
            }
            e.detail = None;
            e.name = item.name;
        }
        if events.len() == PAGE {
            more = true;
            break;
        }
        events.push(e);
    }
    Ok(Json(Log { events, more }))
}

#[derive(Serialize)]
pub struct Comment {
    id: String,
    author: String,
    text: String,
    created: i64,
    /// The person asking can delete it.
    removable: bool,
}
pub async fn comments(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<Json<Vec<Comment>>> {
    let db = state.db();
    let owner = items::readable(&db, &user.id, &id)?.role == Role::Owner;
    let mut q = db.prepare("SELECT c.id, u.name, c.text, c.created, c.author = ?2 OR ?3 FROM comments c JOIN users u ON u.id = c.author WHERE c.item_id = ?1 ORDER BY c.created, c.rowid")?;
    let all = q.query_map(params![id, user.id, owner], |r| Ok(Comment { id: r.get(0)?, author: r.get(1)?, text: r.get(2)?, created: r.get(3)?, removable: r.get(4)? }))?;
    Ok(Json(all.collect::<rusqlite::Result<_>>()?))
}
#[derive(Deserialize)]
pub struct NewComment {
    text: String,
}
pub async fn comment(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Json(c): Json<NewComment>) -> Result<Json<Comment>> {
    let text = c.text.trim();
    if text.is_empty() || text.chars().count() > LONGEST {
        return Err(Error::new(StatusCode::BAD_REQUEST, "A comment is 1 to 5000 characters long."));
    }
    let new = Comment { id: random::<16>(), author: user.name.clone(), text: text.into(), created: now(), removable: true };
    let mut db = state.db();
    let tx = db.transaction()?;
    let item = items::readable(&tx, &user.id, &id)?;
    tx.execute("INSERT INTO comments VALUES (?, ?, ?, ?, ?)", params![new.id, id, user.id, new.text, new.created])?;
    record(&tx, &user.id, "comment", &id, None)?;
    // Its owner, those who have already replied, and the people mentioned with "@name".
    let lower = text.to_lowercase();
    let people: Vec<(String, String, bool)> = tx
        .prepare("SELECT id, name, id = ?1 OR EXISTS (SELECT 1 FROM comments WHERE item_id = ?2 AND author = users.id) FROM users WHERE id <> ?3")?
        .query_map([&item.owner_id, &id, &user.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (who, name, concerned) in people {
        if (concerned || lower.contains(&format!("@{}", name.to_lowercase()))) && items::readable(&tx, &who, &id).is_ok() {
            notify(&tx, &who, "comment", &user.name, &item, Some(&text.chars().take(200).collect::<String>()))?;
        }
    }
    tx.commit()?;
    state.touch();
    Ok(Json(new))
}
pub async fn uncomment(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    let db = state.db();
    let gone = || Error::new(StatusCode::NOT_FOUND, "This comment no longer exists.");
    let (item, author): (String, String) = db.query_row("SELECT item_id, author FROM comments WHERE id = ?", [&id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.ok_or_else(gone)?;
    if items::readable(&db, &user.id, &item).map_err(|_| gone())?.role != Role::Owner && author != user.id {
        return Err(Error::new(StatusCode::FORBIDDEN, "Only its author and the file’s owner can delete this comment."));
    }
    db.execute("DELETE FROM comments WHERE id = ?", [&id])?;
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}

/// A notification whose item can no longer be reached is not shown any more.
fn current(db: &Connection, me: &str) -> Result<Vec<Notice>> {
    let mut q = db.prepare_cached("SELECT id, at, kind, actor, item_id, name, detail, link, read FROM notifications WHERE user_id = ? ORDER BY id DESC LIMIT 100")?;
    let all = q
        .query_map([me], |r| Ok(Notice { id: r.get(0)?, at: r.get(1)?, kind: r.get(2)?, actor: r.get(3)?, item_id: r.get(4)?, name: r.get(5)?, detail: r.get(6)?, link: r.get(7)?, read: r.get(8)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(all.into_iter().filter(|n| n.item_id.as_ref().is_none_or(|i| items::readable(db, me, i).is_ok())).collect())
}
pub fn unread(db: &Connection, me: &str) -> Result<usize> {
    if !db.prepare_cached("SELECT EXISTS (SELECT 1 FROM notifications WHERE user_id = ? AND read = 0)")?.query_row([me], |r| r.get(0))? {
        return Ok(0);
    }
    Ok(current(db, me)?.iter().filter(|n| !n.read).count())
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    id: i64,
    at: i64,
    /// share, comment, or neighbor for a share from another Attic.
    kind: String,
    actor: String,
    item_id: Option<String>,
    name: String,
    detail: Option<String>,
    link: Option<String>,
    read: bool,
}
pub async fn notifications(Ax(state): Ax<State>, user: User) -> Result<Json<Vec<Notice>>> {
    Ok(Json(current(&state.db(), &user.id)?))
}
#[derive(Deserialize)]
pub struct Seen {
    /// The most recent one the person has had in front of them.
    upto: i64,
}
pub async fn seen(Ax(state): Ax<State>, user: User, Json(s): Json<Seen>) -> Result<StatusCode> {
    if state.db().execute("UPDATE notifications SET read = 1 WHERE user_id = ? AND id <= ? AND read = 0", params![user.id, s.upto])? > 0 {
        state.touch();
    }
    Ok(StatusCode::NO_CONTENT)
}
pub async fn dismiss(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<i64>) -> Result<StatusCode> {
    state.db().execute("DELETE FROM notifications WHERE user_id = ? AND id = ?", params![user.id, id])?;
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}
