//! Sharing with other accounts, and creating public links. Access itself is checked
//! in `items::find` (accounts) and `public.rs` (links).
use crate::{
    Error, Result, State,
    auth::{self, User},
    items, news, now, random,
};
use axum::{
    Json,
    extract::{Path as UrlPath, State as Ax},
    http::StatusCode,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

const LONGEST: i64 = 366 * 86_400_000;

#[derive(Serialize)]
pub struct Sharing {
    people: Vec<Guest>,
    groups: Vec<Guest>,
    links: Vec<Link>,
}
#[derive(Serialize)]
struct Guest {
    id: String,
    name: String,
    edit: bool,
}
#[derive(Serialize)]
pub struct Link {
    pub token: String,
    created: i64,
    expires: i64,
    /// A password is required.
    locked: bool,
}
pub async fn show(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>) -> Result<Json<Sharing>> {
    let db = state.db();
    items::owned(&db, &user.id, &id)?;
    let people = db
        .prepare("SELECT u.id, u.name, s.edit FROM shares s JOIN users u ON u.id = s.user_id WHERE s.item_id = ? ORDER BY u.name")?
        .query_map([&id], |r| Ok(Guest { id: r.get(0)?, name: r.get(1)?, edit: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    let links = db
        .prepare("SELECT token, created, expires, password IS NOT NULL FROM links WHERE item_id = ? AND expires > ? ORDER BY created")?
        .query_map(params![id, now()], |r| Ok(Link { token: r.get(0)?, created: r.get(1)?, expires: r.get(2)?, locked: r.get(3)? }))?
        .collect::<rusqlite::Result<_>>()?;
    let groups = db
        .prepare("SELECT g.id, g.name, s.edit FROM group_shares s JOIN groups g ON g.id = s.group_id WHERE s.item_id = ? ORDER BY g.name")?
        .query_map([&id], |r| Ok(Guest { id: r.get(0)?, name: r.get(1)?, edit: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Json(Sharing { people, groups, links }))
}

#[derive(Deserialize)]
pub struct Give {
    edit: bool,
}
pub async fn give(Ax(state): Ax<State>, user: User, UrlPath((id, to)): UrlPath<(String, String)>, Json(g): Json<Give>) -> Result<StatusCode> {
    let db = state.db();
    let item = items::owned(&db, &user.id, &id)?;
    if item.trashed_at.is_some() || to == user.id {
        return Err(Error::new(StatusCode::CONFLICT, "This share is not possible."));
    }
    if !db.query_row("SELECT EXISTS (SELECT 1 FROM users WHERE id = ?)", [&to], |r| r.get(0))? {
        return Err(Error::new(StatusCode::NOT_FOUND, "This account no longer exists."));
    }
    let known = items::find(&db, &to, &id).is_ok();
    db.execute("INSERT INTO shares VALUES (?, ?, ?) ON CONFLICT DO UPDATE SET edit = excluded.edit", params![id, to, g.edit])?;
    if !known {
        let name: String = db.query_row("SELECT name FROM users WHERE id = ?", [&to], |r| r.get(0))?;
        news::record(&db, &user.id, "share", &id, Some(&name))?;
        news::notify(&db, &to, "share", &user.name, &item, None)?;
    }
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}
pub async fn give_group(Ax(state): Ax<State>, user: User, UrlPath((id, group)): UrlPath<(String, String)>, Json(g): Json<Give>) -> Result<StatusCode> {
    let mut db = state.db();
    let tx = db.transaction()?;
    let item = items::owned(&tx, &user.id, &id)?;
    if item.trashed_at.is_some() {
        return Err(Error::new(StatusCode::CONFLICT, "This share is not possible."));
    }
    let name: String = tx
        .query_row("SELECT name FROM groups WHERE id = ?", [&group], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "This group no longer exists."))?;
    let members: Vec<String> = tx.prepare("SELECT user_id FROM members WHERE group_id = ?")?.query_map([&group], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let new: Vec<_> = members.into_iter().filter(|m| items::find(&tx, m, &id).is_err()).collect();
    let before: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM group_shares WHERE item_id = ? AND group_id = ?)", [&id, &group], |r| r.get(0))?;
    tx.execute("INSERT INTO group_shares VALUES (?, ?, ?) ON CONFLICT DO UPDATE SET edit = excluded.edit", params![id, group, g.edit])?;
    if !before {
        news::record(&tx, &user.id, "share", &id, Some(&name))?;
    }
    for m in new {
        news::notify(&tx, &m, "share", &user.name, &item, None)?;
    }
    tx.commit()?;
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}
pub async fn take_group(Ax(state): Ax<State>, user: User, UrlPath((id, group)): UrlPath<(String, String)>) -> Result<StatusCode> {
    let db = state.db();
    items::owned(&db, &user.id, &id)?;
    db.execute("DELETE FROM group_shares WHERE item_id = ? AND group_id = ?", [&id, &group])?;
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}
/// Removes a share: the owner for anyone, each person for themselves.
pub async fn take(Ax(state): Ax<State>, user: User, UrlPath((id, from)): UrlPath<(String, String)>) -> Result<StatusCode> {
    let db = state.db();
    let from = if from == "me" { user.id.clone() } else { from };
    if from != user.id {
        items::owned(&db, &user.id, &id)?;
    }
    let direct = db.execute("DELETE FROM shares WHERE item_id = ? AND user_id = ?", [&id, &from])?;
    if direct == 0 && from == user.id && db.query_row("SELECT EXISTS (SELECT 1 FROM access WHERE item_id = ? AND user_id = ?)", [&id, &from], |r| r.get(0))? {
        return Err(Error::new(StatusCode::CONFLICT, "This share comes from a group: you can’t leave it on your own."));
    }
    // Each person has their own favourites: those on things they can no longer see are useless, and would come back for no reason.
    db.execute("DELETE FROM stars WHERE item_id = ? AND user_id = ?", [&id, &from])?;
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct NewLink {
    expires: i64,
    #[serde(default)]
    password: Option<String>,
}
/// Link that opens without an account, read-only and always limited in time.
pub async fn link(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Json(n): Json<NewLink>) -> Result<Json<Link>> {
    make(&state, &user.id, &id, n.expires, n.password).await.map(Json)
}
pub async fn make(state: &State, me: &str, id: &str, expires: i64, password: Option<String>) -> Result<Link> {
    let live = |i: items::Item| if i.trashed_at.is_some() { Err(Error::missing()) } else { Ok(()) };
    items::owned(&state.db(), me, id).and_then(live)?;
    if expires <= now() || expires > now() + LONGEST {
        return Err(Error::new(StatusCode::BAD_REQUEST, "The end date must be within the next year."));
    }
    let password = match password.filter(|p| !p.is_empty()) {
        Some(p) if !(8..=200).contains(&p.chars().count()) => {
            return Err(Error::new(StatusCode::BAD_REQUEST, "The link’s password must be at least 8 characters long."));
        }
        Some(p) => Some(auth::hashing(state, move || auth::hash(&p)).await??),
        None => None,
    };
    let link = Link { token: random::<16>(), created: now(), expires, locked: password.is_some() };
    let db = state.db();
    items::owned(&db, me, id).and_then(live)?;
    db.execute("INSERT INTO links VALUES (?, ?, ?, ?, ?)", params![link.token, id, link.created, link.expires, password])?;
    state.touch();
    Ok(link)
}
pub async fn unlink(Ax(state): Ax<State>, user: User, UrlPath(token): UrlPath<String>) -> Result<StatusCode> {
    state.db().execute("DELETE FROM links WHERE token = ? AND item_id IN (SELECT id FROM items WHERE owner_id = ?)", [&token, &user.id])?;
    state.touch();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct Given {
    item: String,
    name: String,
    edit: bool,
}
#[derive(Serialize)]
pub struct Opened {
    item: String,
    #[serde(flatten)]
    link: Link,
}
/// Everything this person is sharing right now, trash excluded: nobody has access to that any more.
pub async fn all(Ax(state): Ax<State>, user: User) -> Result<Json<serde_json::Value>> {
    let db = state.db();
    let reachable = |item: &str| -> Result<bool> { Ok(!items::lineage(&db, item)?.iter().any(|s| s.trashed)) };
    let mut people = vec![];
    let mut q = db.prepare(
        "SELECT s.item_id, u.name, s.edit, i.name AS item FROM shares s JOIN items i ON i.id = s.item_id JOIN users u ON u.id = s.user_id WHERE i.owner_id = ?1
         UNION ALL SELECT s.item_id, g.name, s.edit, i.name FROM group_shares s JOIN items i ON i.id = s.item_id JOIN groups g ON g.id = s.group_id WHERE i.owner_id = ?1
         ORDER BY item, 2",
    )?;
    for g in q.query_map([&user.id], |r| Ok(Given { item: r.get(0)?, name: r.get(1)?, edit: r.get(2)? }))? {
        let g = g?;
        if reachable(&g.item)? {
            people.push(g);
        }
    }
    let mut links = vec![];
    let mut q = db.prepare("SELECT l.item_id, l.token, l.created, l.expires, l.password IS NOT NULL FROM links l JOIN items i ON i.id = l.item_id WHERE i.owner_id = ? AND l.expires > ? ORDER BY l.expires")?;
    for l in q.query_map(params![user.id, now()], |r| Ok(Opened { item: r.get(0)?, link: Link { token: r.get(1)?, created: r.get(2)?, expires: r.get(3)?, locked: r.get(4)? } }))? {
        let l = l?;
        if reachable(&l.item)? {
            links.push(l);
        }
    }
    Ok(Json(serde_json::json!({ "people": people, "links": links })))
}
