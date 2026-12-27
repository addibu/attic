//! Addresses an extension answers itself: webhook, OPDS catalogue, MCP server…
//! Anyone who knows the address can call it; the extension's background task decides on the response.
use crate::{
    Error, Result, State, auth::User, background,
    host::{Caller, arg, bad},
    internal, now, random,
};
use axum::{
    body::Body,
    extract::{Path as UrlPath, Request, State as Ax},
    http::{HeaderName, HeaderValue, StatusCode, header},
    response::Response,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use rusqlite::{OptionalExtension, params};
use serde_json::{Map, Value, json};

const MAX_BODY: usize = 10_000_000;
const MAX_ENDPOINTS: i64 = 100;

pub fn call(c: &Caller, method: &str, args: &[Value]) -> Result<Value> {
    let (me, ext) = (c.user.id.as_str(), c.id.as_str());
    let db = c.state.db();
    match method {
        "endpoints.create" => {
            let data = args.first().unwrap_or(&Value::Null).to_string();
            let count: i64 = db.query_row("SELECT COUNT(*) FROM endpoints WHERE user_id = ? AND extension = ?", [me, ext], |r| r.get(0))?;
            if data.len() > 64_000 || count >= MAX_ENDPOINTS {
                return Err(bad("Too many addresses, or too much data attached to this one."));
            }
            let token = random::<16>();
            db.execute("INSERT INTO endpoints VALUES (?, ?, ?, ?, ?)", params![token, me, ext, data, now()])?;
            Ok(json!({ "token": token, "path": format!("/api/points/{token}/"), "data": args.first() }))
        }
        "endpoints.list" => {
            let mut q = db.prepare("SELECT token, data FROM endpoints WHERE user_id = ? AND extension = ? ORDER BY created")?;
            let all = q.query_map([me, ext], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(all.into_iter().map(|(t, d)| json!({ "token": t, "path": format!("/api/points/{t}/"), "data": serde_json::from_str::<Value>(&d).unwrap_or_default() })).collect())
        }
        "endpoints.remove" => {
            db.execute("DELETE FROM endpoints WHERE token = ? AND user_id = ? AND extension = ?", params![arg::<String>(args, 0)?, me, ext])?;
            Ok(Value::Null)
        }
        _ => Err(bad(format!("Unknown method: {method}"))),
    }
}

pub async fn root(state: Ax<State>, UrlPath(token): UrlPath<String>, req: Request) -> Result<Response> {
    answer(state, UrlPath((token, String::new())), req).await
}
pub async fn answer(Ax(state): Ax<State>, UrlPath((token, path)): UrlPath<(String, String)>, req: Request) -> Result<Response> {
    let gone = || Error::new(StatusCode::NOT_FOUND, "This address no longer exists.");
    let (user, ext, data) = state
        .db()
        .query_row("SELECT u.id, u.name, u.admin, p.extension, p.data FROM endpoints p JOIN users u ON u.id = p.user_id WHERE p.token = ?", [&token], |r| {
            Ok((User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)? }, r.get::<_, String>(3)?, r.get::<_, String>(4)?))
        })
        .optional()?
        .ok_or_else(gone)?;
    let c = Caller::open(&state, user, &ext).map_err(|_| gone())?;
    c.need("endpoints").map_err(|_| gone())?;
    let (parts, body) = req.into_parts();
    let body = axum::body::to_bytes(body, MAX_BODY).await.map_err(|_| Error::new(StatusCode::PAYLOAD_TOO_LARGE, "This request is larger than 10 MB."))?;
    // Attic's cookie is never shown to the extension.
    let headers: Map<String, Value> = parts.headers.iter().filter(|(k, _)| *k != header::COOKIE).filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.into()))).collect();
    let event = json!({
        "type": "request", "token": token, "data": serde_json::from_str::<Value>(&data).unwrap_or_default(), "method": parts.method.as_str(),
        "path": format!("/{path}"), "query": parts.uri.query().unwrap_or_default(), "headers": headers, "body": BASE64_STANDARD.encode(&body),
    });
    let _turn = state.answering.acquire().await.map_err(internal)?;
    let reply = tokio::task::spawn_blocking(move || {
        let id = c.id.clone();
        background::run(c, &event, background::QUICK).map_err(|e| {
            eprintln!("[{id}] no answer: {e}");
            Error::new(StatusCode::BAD_GATEWAY, "This extension could not answer.")
        })
    })
    .await
    .map_err(internal)??;
    let broken = || Error::new(StatusCode::BAD_GATEWAY, "This extension gave an invalid answer.");
    let status = reply["status"].as_u64().and_then(|s| StatusCode::from_u16(s as u16).ok()).filter(|s| s.as_u16() >= 200).ok_or_else(broken)?;
    let mut res = Response::new(Body::from(BASE64_STANDARD.decode(reply["body"].as_str().unwrap_or_default()).map_err(|_| broken())?));
    *res.status_mut() = status;
    let h = res.headers_mut();
    for (k, v) in reply["headers"].as_object().into_iter().flatten() {
        let (Ok(k), Some(Ok(v))) = (k.parse::<HeaderName>(), v.as_str().map(HeaderValue::from_str)) else { return Err(broken()) };
        // No cookie, and no effect on the rest of the site.
        let refused = ["set-cookie", "clear-site-data", "service-worker-allowed", "strict-transport-security", "content-length", "transfer-encoding", "connection"];
        if !refused.contains(&k.as_str()) {
            h.insert(k, v);
        }
    }
    // Same address as Attic: a page served here must not be able to run anything.
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox"));
    Ok(res)
}
