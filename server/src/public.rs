//! What a public link shows, without an account: the shared item and its contents, read-only.
use crate::{
    Error, Result, State,
    auth::{self, Ip, cookie_for, cookie_value, fingerprint},
    files,
    items::{self, Item},
    now, thumbs,
};
use axum::{
    Form, Json,
    extract::{Path as UrlPath, Query, Request, State as Ax},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;

/// Nobody signed in: no item belongs to them.
const NOBODY: &str = "";

struct Link {
    item: Item,
    expires: i64,
    password: Option<String>,
}
/// The link, if it is still valid and what it shows is not in the trash.
fn valid(db: &Connection, token: &str) -> Result<Link> {
    let gone = || Error::new(StatusCode::NOT_FOUND, "This link is no longer valid. Ask the person who sent it to you for a new one.");
    let (id, expires, password): (String, i64, Option<String>) = db
        .query_row("SELECT item_id, expires, password FROM links WHERE token = ? AND expires > ?", params![token, now()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?
        .ok_or_else(gone)?;
    if items::lineage(db, &id)?.iter().any(|s| s.trashed) {
        return Err(gone());
    }
    let mut item = items::unchecked(db, NOBODY, &id)?;
    item.parent_id = None;
    Ok(Link { item, expires, password })
}
/// Proof that the password was given. Computed from its hash, which only the server knows.
const COOKIE: &str = "attic-link";
fn proof(password: &str) -> String {
    fingerprint(&format!("link:{password}"))
}
/// To be called in every public endpoint.
fn enter(db: &Connection, headers: &HeaderMap, token: &str) -> Result<Link> {
    let link = valid(db, token)?;
    match &link.password {
        Some(p) if cookie_value(headers, COOKIE) != Some(&proof(p)) => Err(Error::new(StatusCode::UNAUTHORIZED, "This link needs a password.")),
        _ => Ok(link),
    }
}
/// An item of the link: the one being shared, or something it contains.
fn inside(db: &Connection, link: &Link, id: &str) -> Result<Item> {
    for step in items::lineage(db, id)? {
        if step.trashed {
            break;
        }
        if step.id == link.item.id {
            return items::unchecked(db, NOBODY, id);
        }
    }
    Err(Error::missing())
}

pub async fn open(Ax(state): Ax<State>, headers: HeaderMap, UrlPath(token): UrlPath<String>) -> Result<Json<serde_json::Value>> {
    let db = state.db();
    let link = enter(&db, &headers, &token)?;
    let mut all = vec![];
    let mut stack = vec![link.item.clone()];
    while let Some(i) = stack.pop() {
        if i.folder {
            stack.extend(items::children(&db, NOBODY, &i)?);
        }
        // Nothing more than needed: no versions, no shares, no favourites.
        all.push(serde_json::json!({
            "id": i.id, "parentId": i.parent_id, "name": i.name, "folder": i.folder,
            "size": i.size, "modified": i.modified, "content": i.content,
        }));
    }
    Ok(Json(serde_json::json!({ "root": link.item.id, "owner": link.item.owner, "expires": link.expires, "items": all })))
}

#[derive(Deserialize)]
pub struct Password {
    password: String,
}
pub async fn unlock(Ax(state): Ax<State>, Ip(ip): Ip, headers: HeaderMap, UrlPath(token): UrlPath<String>, Json(p): Json<Password>) -> Result<Response> {
    let link = valid(&state.db(), &token)?;
    let Some(hash) = link.password else { return Ok(StatusCode::NO_CONTENT.into_response()) };
    auth::attempt(&state, ip, &token)?;
    let good = proof(&hash);
    if !auth::hashing(&state, move || auth::matches(&p.password, &hash)).await? {
        return Err(Error::new(StatusCode::FORBIDDEN, "Wrong password."));
    }
    auth::forgive(&state, ip, &token);
    let cookie = cookie_for(&headers, COOKIE, &good, &format!("/api/public/{token}"), (link.expires - now()) / 1000);
    Ok(([(header::SET_COOKIE, cookie)], StatusCode::NO_CONTENT).into_response())
}

pub async fn download(Ax(state): Ax<State>, headers: HeaderMap, UrlPath((token, id)): UrlPath<(String, String)>, Query(q): Query<files::Download>, req: Request) -> Result<Response> {
    let item = {
        let db = state.db();
        inside(&db, &enter(&db, &headers, &token)?, &id)?
    };
    let content = item.content.ok_or_else(Error::missing)?;
    files::serve(&state, &item.name, &content, q.download, req).await
}
pub async fn thumbnail(Ax(state): Ax<State>, headers: HeaderMap, UrlPath((token, id)): UrlPath<(String, String)>, Query(q): Query<thumbs::Wanted>) -> Result<thumbs::Picture> {
    let item = {
        let db = state.db();
        inside(&db, &enter(&db, &headers, &token)?, &id)?
    };
    thumbs::picture(&state, item, q).await
}
pub async fn archive(Ax(state): Ax<State>, headers: HeaderMap, UrlPath(token): UrlPath<String>, Form(q): Form<files::Archive>) -> Result<Response> {
    let picked = {
        let db = state.db();
        let link = enter(&db, &headers, &token)?;
        q.ids.split(',').map(|id| inside(&db, &link, id)).collect::<Result<_>>()?
    };
    files::zip_of(&state, NOBODY, picked)
}
