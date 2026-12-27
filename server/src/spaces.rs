//! Shared spaces: data common to several people who use the same extension.
use crate::{
    Error, Result, State,
    auth::User,
    host::{Caller, MAX_STORAGE, arg, bad, key_value},
    internal, random,
};
use axum::{
    Json,
    extract::{Path as UrlPath, State as Ax},
    http::StatusCode,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_SPACES: i64 = 500;

fn gone() -> Error {
    Error::new(StatusCode::NOT_FOUND, "This space no longer exists, or is no longer shared with you.")
}
/// True if the person created it. An error if they are not a member.
fn owner(db: &Connection, c: &Caller, space: &str) -> Result<bool> {
    db.query_row(
        "SELECT owner_id = ?1 FROM spaces s WHERE id = ?2 AND extension = ?3 AND EXISTS (SELECT 1 FROM space_members WHERE space_id = s.id AND user_id = ?1)",
        [&c.user.id, space, &c.id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(gone)
}
fn owned(db: &Connection, c: &Caller, space: &str) -> Result<()> {
    if owner(db, c, space)? { Ok(()) } else { Err(Error::new(StatusCode::FORBIDDEN, "Only the person who created this space can do that.")) }
}
fn bump(db: &Connection, space: &str) -> Result<i64> {
    Ok(db.query_row("UPDATE spaces SET rev = rev + 1 WHERE id = ? RETURNING rev", [space], |r| r.get(0))?)
}

pub fn call(c: &Caller, method: &str, args: &[Value]) -> Result<Value> {
    let me = c.user.id.as_str();
    let mut db = c.state.db();
    let tx = db.transaction()?;
    let done = match method {
        "spaces.create" => {
            let name: String = arg(args, 0)?;
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM spaces WHERE owner_id = ? AND extension = ?", [me, &c.id], |r| r.get(0))?;
            if name.trim().is_empty() || name.len() > 200 || count >= MAX_SPACES {
                return Err(bad("Give this space a name (500 spaces at most)."));
            }
            let id = random::<16>();
            tx.execute("INSERT INTO spaces (id, extension, owner_id, name) VALUES (?, ?, ?, ?)", [&id, &c.id, me, name.trim()])?;
            tx.execute("INSERT INTO space_members VALUES (?, ?)", [&id, me])?;
            json!({ "id": id, "name": name.trim(), "mine": true })
        }
        "spaces.list" => {
            let mut q = tx.prepare(
                "SELECT s.id, s.name, s.owner_id = ?1, (SELECT json_group_array(json_object('id', u.id, 'name', u.name)) FROM space_members m JOIN users u ON u.id = m.user_id WHERE m.space_id = s.id)
                 FROM spaces s JOIN space_members mine ON mine.space_id = s.id AND mine.user_id = ?1 WHERE s.extension = ?2 ORDER BY s.name",
            )?;
            let all = q.query_map([me, &c.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            all.into_iter().map(|(id, name, mine, m)| json!({ "id": id, "name": name, "mine": mine, "members": serde_json::from_str::<Value>(&m).unwrap_or_default() })).collect()
        }
        // Changes as soon as a space changes: the page asks for it regularly rather than reading everything again.
        "spaces.stamp" => {
            let s: String = tx.query_row(
                "SELECT COUNT(*) || '-' || COALESCE(SUM(s.rev), 0) FROM spaces s JOIN space_members m ON m.space_id = s.id AND m.user_id = ? WHERE s.extension = ?",
                [me, &c.id],
                |r| r.get(0),
            )?;
            s.into()
        }
        "spaces.rename" => {
            let (space, name): (String, String) = (arg(args, 0)?, arg(args, 1)?);
            owned(&tx, c, &space)?;
            if name.trim().is_empty() || name.len() > 200 {
                return Err(bad("Give this space a name."));
            }
            tx.execute("UPDATE spaces SET name = ? WHERE id = ?", [name.trim(), &space])?;
            bump(&tx, &space)?;
            Value::Null
        }
        "spaces.delete" => {
            let space: String = arg(args, 0)?;
            owned(&tx, c, &space)?;
            tx.execute("DELETE FROM spaces WHERE id = ?", [space])?;
            Value::Null
        }
        "spaces.leave" => {
            let space: String = arg(args, 0)?;
            if owner(&tx, c, &space)? {
                return Err(bad("You created this space: delete it instead."));
            }
            tx.execute("DELETE FROM space_members WHERE space_id = ? AND user_id = ?", [&space, me])?;
            bump(&tx, &space)?;
            Value::Null
        }
        "spaces.get" => {
            let (space, key): (String, String) = (arg(args, 0)?, arg(args, 1)?);
            owner(&tx, c, &space)?;
            entries(&tx, &space, "d.key = ?2", &key)?.pop().unwrap_or_default()
        }
        "spaces.entries" => {
            let (space, prefix): (String, Option<String>) = (arg(args, 0)?, arg(args, 1)?);
            owner(&tx, c, &space)?;
            entries(&tx, &space, "substr(d.key, 1, length(?2)) = ?2", &prefix.unwrap_or_default())?.into()
        }
        "spaces.set" | "spaces.remove" => {
            let (space, key): (String, String) = (arg(args, 0)?, arg(args, 1)?);
            owner(&tx, c, &space)?;
            // With `ifVersion`, we don't overwrite what someone else has just written. 0: the entry must not exist.
            let expected: Option<i64> = arg(args, if method == "spaces.set" { 3 } else { 2 })?;
            let current: i64 = tx.query_row("SELECT version FROM space_data WHERE space_id = ? AND key = ?", [&space, &key], |r| r.get(0)).optional()?.unwrap_or(0);
            if expected.is_some_and(|e| e != current) {
                return Err(Error::new(StatusCode::CONFLICT, "Someone else has just changed this. Read it again before saving."));
            }
            let version = bump(&tx, &space)?;
            if method == "spaces.remove" {
                tx.execute("DELETE FROM space_data WHERE space_id = ? AND key = ?", [&space, &key])?;
            } else {
                let value = key_value(&key, args.get(2))?;
                tx.execute("INSERT OR REPLACE INTO space_data VALUES (?, ?, ?, ?, ?)", params![space, key, value, version, me])?;
                let used: i64 = tx.query_row("SELECT SUM(LENGTH(CAST(value AS BLOB))) FROM space_data WHERE space_id = ?", [&space], |r| r.get(0))?;
                if used > MAX_STORAGE {
                    return Err(bad("This space has filled its 50 MB."));
                }
            }
            version.into()
        }
        _ => return Err(bad(format!("Unknown method: {method}"))),
    };
    tx.commit()?;
    Ok(done)
}
fn entries(db: &Connection, space: &str, filter: &str, with: &str) -> Result<Vec<Value>> {
    let mut q = db.prepare(&format!("SELECT d.key, d.value, d.version, u.name FROM space_data d LEFT JOIN users u ON u.id = d.author WHERE d.space_id = ?1 AND {filter} ORDER BY d.key"))?;
    let all = q.query_map([space, with], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<String>>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(all.into_iter().map(|(key, v, version, author)| json!({ "key": key, "value": serde_json::from_str::<Value>(&v).unwrap_or_default(), "version": version, "author": author })).collect())
}

#[derive(Deserialize)]
pub struct Member {
    user: String,
    member: bool,
}
/// Choosing the members, in an Attic window: an extension cannot invite people by itself.
pub async fn member(Ax(state): Ax<State>, user: User, UrlPath((id, space)): UrlPath<(String, String)>, Json(m): Json<Member>) -> Result<StatusCode> {
    tokio::task::spawn_blocking(move || {
        let c = Caller::open(&state, user, &id)?;
        c.need("spaces")?;
        let db = state.db();
        owned(&db, &c, &space)?;
        if m.user == c.user.id {
            return Err(bad("You created this space: you remain a member."));
        }
        if m.member {
            let known: bool = db.query_row("SELECT EXISTS (SELECT 1 FROM users WHERE id = ?)", [&m.user], |r| r.get(0))?;
            if !known {
                return Err(Error::new(StatusCode::NOT_FOUND, "This account no longer exists."));
            }
            db.execute("INSERT OR IGNORE INTO space_members VALUES (?, ?)", [&space, &m.user])?;
        } else {
            db.execute("DELETE FROM space_members WHERE space_id = ? AND user_id = ?", [&space, &m.user])?;
        }
        bump(&db, &space)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
    .map_err(internal)?
}
