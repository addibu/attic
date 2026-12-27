//! Extension pages open to visitors without an account, for example a form.
//! A visitor sees what the extension has published and can send an answer; nothing else.
use crate::{
    Error, Result, State,
    auth::{self, Ip},
    extensions::allowed,
    host::{Caller, arg, bad},
    now, random,
};
use axum::{
    Json,
    extract::{Path as UrlPath, State as Ax},
    http::StatusCode,
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_DATA: usize = 1_000_000;
const MAX_ANSWER: usize = 64_000;
const MAX_ANSWERS: i64 = 10_000;
const MAX_PAGES: i64 = 1000;
/// Answers from one address to one page, per quarter of an hour.
const PER_VISITOR: u32 = 100;

#[derive(Deserialize)]
struct New {
    page: String,
    #[serde(default)]
    data: Value,
    /// Without a duration, the page stays open until it is removed.
    days: Option<u32>,
}
fn checked(data: &Value) -> Result<String> {
    Some(data.to_string()).filter(|d| d.len() <= MAX_DATA).ok_or_else(|| bad("The content of a public page can’t be larger than 1 MB."))
}
pub fn call(c: &Caller, method: &str, args: &[Value]) -> Result<Value> {
    let (me, ext) = (c.user.id.as_str(), c.id.as_str());
    let db = c.state.db();
    // The page, provided it belongs to this extension and this person.
    let mine = |n: usize| -> Result<String> {
        db.query_row("SELECT token FROM public_pages WHERE token = ? AND user_id = ? AND extension = ?", params![arg::<String>(args, n)?, me, ext], |r| r.get(0))
            .optional()?
            .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "This public page no longer exists."))
    };
    match method {
        "publicPages.create" => {
            let n: New = arg(args, 0)?;
            if !c.manifest.public_page(&n.page) {
                return Err(bad(format!("“{}” is not in contributes.public.", n.page)));
            }
            let count: i64 = db.query_row("SELECT COUNT(*) FROM public_pages WHERE user_id = ? AND extension = ?", [me, ext], |r| r.get(0))?;
            if count >= MAX_PAGES {
                return Err(bad("This extension already has 1,000 public pages."));
            }
            let (token, created) = (random::<16>(), now());
            let expires = n.days.map(|d| created + i64::from(d) * 86_400_000);
            db.execute("INSERT INTO public_pages VALUES (?, ?, ?, ?, ?, ?, ?)", params![token, me, ext, n.page, checked(&n.data)?, created, expires])?;
            Ok(json!({ "token": token, "page": n.page, "created": created, "expires": expires, "answers": 0 }))
        }
        "publicPages.list" => {
            let mut q = db.prepare(
                "SELECT token, page, created, expires, (SELECT COUNT(*) FROM answers WHERE token = p.token) FROM public_pages p WHERE user_id = ? AND extension = ? ORDER BY created DESC",
            )?;
            let all = q.query_map([me, ext], |r| {
                Ok(json!({ "token": r.get::<_, String>(0)?, "page": r.get::<_, String>(1)?, "created": r.get::<_, i64>(2)?, "expires": r.get::<_, Option<i64>>(3)?, "answers": r.get::<_, i64>(4)? }))
            })?;
            Ok(all.collect::<rusqlite::Result<Vec<_>>>()?.into())
        }
        "publicPages.update" => {
            db.execute("UPDATE public_pages SET data = ? WHERE token = ?", [checked(args.get(1).unwrap_or(&Value::Null))?, mine(0)?])?;
            Ok(Value::Null)
        }
        "publicPages.remove" => {
            db.execute("DELETE FROM public_pages WHERE token = ?", [mine(0)?])?;
            Ok(Value::Null)
        }
        "publicPages.answers" => {
            let after = arg::<Option<i64>>(args, 1)?.unwrap_or(0);
            let mut q = db.prepare("SELECT id, value, created FROM answers WHERE token = ? AND id > ? ORDER BY id")?;
            let all = q.query_map(params![mine(0)?, after], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(all.into_iter().map(|(id, v, created)| json!({ "id": id, "value": serde_json::from_str::<Value>(&v).unwrap_or_default(), "created": created })).collect())
        }
        "publicPages.removeAnswer" => {
            db.execute("DELETE FROM answers WHERE token = ? AND id = ?", params![mine(0)?, arg::<i64>(args, 1)?])?;
            Ok(Value::Null)
        }
        _ => Err(bad(format!("Unknown method: {method}"))),
    }
}

// ---------- On the visitor's side ----------

struct Page {
    extension: String,
    page: String,
    data: String,
    owner: String,
}
/// The page, if it is still open and its author still has the extension turned on.
fn find(state: &State, token: &str) -> Result<Page> {
    let gone = || Error::new(StatusCode::NOT_FOUND, "This page is no longer available.");
    let (user, p) = state
        .db()
        .query_row(
            "SELECT p.user_id, p.extension, p.page, p.data, u.name FROM public_pages p JOIN users u ON u.id = p.user_id WHERE p.token = ? AND (p.expires IS NULL OR p.expires > ?)",
            params![token, now()],
            |r| Ok((r.get::<_, String>(0)?, Page { extension: r.get(1)?, page: r.get(2)?, data: r.get(3)?, owner: r.get(4)? })),
        )
        .optional()?
        .ok_or_else(gone)?;
    let m = allowed(state, &user, &p.extension).map_err(|_| gone())?;
    if m.permissions.iter().any(|x| x == "public") && m.public_page(&p.page) { Ok(p) } else { Err(gone()) }
}
pub async fn open(Ax(state): Ax<State>, language: crate::language::Language, UrlPath(token): UrlPath<String>) -> Result<Json<Value>> {
    let p = find(&state, &token)?;
    let m = crate::extensions::manifest(&state.extensions.join(&p.extension), &p.extension).map_err(crate::internal)?.speak(language);
    Ok(Json(json!({ "extension": p.extension, "name": m.name, "contribution": m.public(&p.page), "owner": p.owner, "data": serde_json::from_str::<Value>(&p.data).unwrap_or_default() })))
}
#[derive(Deserialize)]
pub struct Answer {
    value: Value,
}
pub async fn answer(Ax(state): Ax<State>, Ip(ip): Ip, UrlPath(token): UrlPath<String>, Json(a): Json<Answer>) -> Result<StatusCode> {
    find(&state, &token)?;
    auth::attempt_up_to(&state, ip, &format!("page:{token}"), PER_VISITOR)?;
    let value = a.value.to_string();
    if value.len() > MAX_ANSWER {
        return Err(bad("This answer is too long."));
    }
    let db = state.db();
    if db.query_row("SELECT COUNT(*) FROM answers WHERE token = ?", [&token], |r| r.get::<_, i64>(0))? >= MAX_ANSWERS {
        return Err(Error::new(StatusCode::CONFLICT, "This page no longer accepts answers."));
    }
    db.execute("INSERT INTO answers (token, value, created) VALUES (?, ?, ?)", params![token, value, now()])?;
    Ok(StatusCode::NO_CONTENT)
}
