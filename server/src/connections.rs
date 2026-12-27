//! Addresses the person gives to an extension: a feed, a photo server… The server makes the call
//! and adds the key itself: the extension never sees it.
use crate::{
    Error, Result, State,
    auth::User,
    host::{Caller, arg},
    internal, random,
};
use axum::{
    Json,
    extract::{Path as UrlPath, State as Ax},
    http::{Method, StatusCode, Uri},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::Read,
    net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs},
    time::Duration,
};
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};

pub use crate::host::bad;

const MAX_REPLY: u64 = 10_000_000;
const MAX_PER_EXTENSION: i64 = 200;

/// In the manifest: a kind of address the extension knows how to use.
#[derive(Clone, Serialize, Deserialize)]
pub struct Kind {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Shown in the empty field.
    #[serde(default)]
    pub example: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<Secret>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Secret {
    /// What the person is asked for, for example "API key".
    pub title: String,
    /// Header where the server puts it.
    pub header: String,
    /// Text placed before it, for example "Bearer ".
    #[serde(default)]
    pub prefix: String,
}

#[derive(PartialEq, Debug, Clone, Copy)]
pub enum Zone {
    Public,
    /// This machine or the home network.
    Local,
    Never,
}
pub fn zone(ip: IpAddr) -> Zone {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            if a == 0 || a >= 224 || v4.is_link_local() {
                Zone::Never
            } else if v4.is_private() || v4.is_loopback() || (a == 100 && (64..128).contains(&b)) {
                Zone::Local
            } else {
                Zone::Public
            }
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            let v4 = |hi: u16, lo: u16| zone(Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo)).into());
            match s {
                [0, 0, 0, 0, 0, 0, 0, 1] => Zone::Local,
                // IPv4 addresses written as IPv6: the IPv4 rules apply to them too.
                [0, 0, 0, 0, 0, 0 | 0xffff, hi, lo] | [0x64, 0xff9b, 0, 0, 0, 0, hi, lo] | [0x2002, hi, lo, ..] => v4(hi, lo),
                [0x64, 0xff9b, ..] => Zone::Never,
                [x, ..] if x & 0xfe00 == 0xfc00 => Zone::Local,
                [x, ..] if x & 0xe000 == 0x2000 => Zone::Public,
                _ => Zone::Never,
            }
        }
    }
}
/// Checks the address actually contacted, at the time of the call: a name can change target meanwhile.
#[derive(Debug)]
struct Guard {
    local: bool,
    dns: DefaultResolver,
}
impl Resolver for Guard {
    fn resolve(&self, uri: &Uri, config: &ureq::config::Config, timeout: NextTimeout) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.dns.resolve(uri, config, timeout)?;
        let mut kept = self.empty();
        for a in found.iter().filter(|a| match zone(a.ip()) {
            Zone::Public => true,
            Zone::Local => self.local,
            Zone::Never => false,
        }) {
            kept.push(*a);
        }
        if kept.is_empty() { Err(ureq::Error::HostNotFound) } else { Ok(kept) }
    }
}

/// `https://example.org/path`, with no credentials and no surprises.
pub fn check(url: &str) -> Result<Uri> {
    let wrong = || bad("This address is not valid. It starts with https:// or http://.");
    let uri: Uri = url.parse().map_err(|_| wrong())?;
    let authority = uri.authority().ok_or_else(wrong)?;
    let ok = matches!(uri.scheme_str(), Some("http" | "https")) && !authority.as_str().contains('@') && !authority.host().is_empty() && url.len() <= 2000 && !url.contains('#');
    if ok { Ok(uri) } else { Err(wrong()) }
}
fn port(uri: &Uri) -> u16 {
    uri.port_u16().unwrap_or(if uri.scheme_str() == Some("http") { 80 } else { 443 })
}

/// Is this address on the local network? An error if it cannot be found or is forbidden.
pub fn locate(url: &str) -> Result<bool> {
    let uri = check(url)?;
    let host = uri.host().unwrap_or_default();
    let found: Vec<SocketAddr> = (host.trim_matches(['[', ']']), port(&uri)).to_socket_addrs().map(Iterator::collect).unwrap_or_default();
    let zones: Vec<Zone> = found.iter().map(|a| zone(a.ip())).collect();
    if !zones.iter().any(|z| *z != Zone::Never) {
        return Err(bad(format!("“{host}” can’t be found. Check the address.")));
    }
    Ok(!zones.contains(&Zone::Public))
}
/// For talking to another Attic: no redirects, and a transfer may take a while.
pub fn agent(local: bool) -> ureq::Agent {
    let wait = Some(Duration::from_secs(20));
    let config = ureq::Agent::config_builder()
        .timeout_resolve(wait)
        .timeout_connect(wait)
        .timeout_recv_response(wait)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .proxy(None)
        .user_agent("Attic")
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::default(), Guard { local, dns: DefaultResolver::default() })
}

#[derive(Deserialize)]
pub struct New {
    kind: String,
    name: String,
    url: String,
    #[serde(default)]
    secret: String,
}
/// Requested by Attic's interface, once the person has agreed. An extension cannot call this.
pub async fn add(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Json(n): Json<New>) -> Result<Json<Value>> {
    tokio::task::spawn_blocking(move || {
        let c = Caller::open(&state, user, &id)?;
        c.need("connections")?;
        let kind = c.manifest.connections.iter().find(|k| k.id == n.kind).ok_or_else(|| bad("This extension doesn’t know this kind of connection."))?;
        let uri = check(n.url.trim())?;
        let host = uri.host().unwrap_or_default();
        let secret = n.secret.trim();
        if kind.secret.is_some() && (secret.is_empty() || !secret.bytes().all(|b| (32..127).contains(&b))) {
            return Err(bad("The key is missing, or contains unexpected characters."));
        }
        let local = locate(n.url.trim())?;
        if local && !c.user.admin {
            return Err(Error::new(StatusCode::FORBIDDEN, "Only the person who manages this Attic can connect an address on the local network."));
        }
        let name = Some(n.name.trim()).filter(|n| !n.is_empty()).unwrap_or(host).chars().take(100).collect::<String>();
        let made = random::<8>();
        let db = state.db();
        let count: i64 = db.query_row("SELECT COUNT(*) FROM connections WHERE user_id = ? AND extension = ?", [&c.user.id, &id], |r| r.get(0))?;
        if count >= MAX_PER_EXTENSION {
            return Err(bad("This extension already has 200 connections."));
        }
        db.execute(
            "INSERT INTO connections VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![made, c.user.id, id, n.kind, name, uri.to_string(), kind.secret.as_ref().map(|_| secret), local],
        )?;
        Ok(Json(json!({ "id": made, "kind": n.kind, "name": name, "url": uri.to_string() })))
    })
    .await
    .map_err(internal)?
}

struct Connection {
    kind: String,
    url: String,
    secret: Option<String>,
    local: bool,
}
#[derive(Deserialize)]
#[serde(default)]
struct Request {
    path: String,
    method: String,
    headers: HashMap<String, String>,
    /// In base64.
    body: Option<String>,
}
impl Default for Request {
    fn default() -> Self {
        Request { path: String::new(), method: "GET".into(), headers: HashMap::new(), body: None }
    }
}

pub fn call(c: &Caller, method: &str, args: &[Value]) -> Result<Value> {
    let (me, ext) = (c.user.id.as_str(), c.id.as_str());
    match method {
        "connections.list" => {
            let db = c.state.db();
            let mut q = db.prepare("SELECT id, kind, name, url FROM connections WHERE user_id = ? AND extension = ? ORDER BY name")?;
            let all = q.query_map([me, ext], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "kind": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?, "url": r.get::<_, String>(3)? })))?;
            Ok(all.collect::<rusqlite::Result<Vec<_>>>()?.into())
        }
        "connections.remove" => {
            c.state.db().execute("DELETE FROM connections WHERE id = ? AND user_id = ? AND extension = ?", params![arg::<String>(args, 0)?, me, ext])?;
            Ok(Value::Null)
        }
        "connections.fetch" => {
            let to = c
                .state
                .db()
                .query_row("SELECT kind, url, secret, local FROM connections WHERE id = ? AND user_id = ? AND extension = ?", params![arg::<String>(args, 0)?, me, ext], |r| {
                    Ok(Connection { kind: r.get(0)?, url: r.get(1)?, secret: r.get(2)?, local: r.get(3)? })
                })
                .optional()?
                .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "This connection no longer exists."))?;
            let secret = c.manifest.connections.iter().find(|k| k.id == to.kind).and_then(|k| k.secret.clone());
            // If the manifest has changed, the key is no longer sent anywhere.
            let key = match (secret, &to.secret) {
                (Some(s), Some(value)) => Some((s.header, format!("{}{value}", if s.prefix.is_empty() { String::new() } else { format!("{} ", s.prefix) }))),
                (None, None) => None,
                _ => return Err(bad("This connection has to be set up again: the extension has changed.")),
            };
            fetch(&to, key, arg::<Option<Request>>(args, 1)?.unwrap_or_default())
        }
        _ => Err(bad(format!("Unknown method: {method}"))),
    }
}

/// Appends a path to the accepted address, without ever being able to leave it.
fn join(base: &str, path: &str) -> Result<String> {
    let plain = path.split('?').next().unwrap_or_default().to_ascii_lowercase().replace("%2e", ".").replace("%2f", "/").replace("%5c", "\\");
    if plain.contains('\\') || path.contains('#') || path.chars().any(|c| c.is_control() || c == ' ') || plain.split('/').any(|s| s == ".." || s == ".") {
        return Err(bad("This path is not valid."));
    }
    if path.is_empty() {
        return Ok(base.into());
    }
    let base = base.split('?').next().unwrap_or(base);
    Ok(if path.starts_with('?') { format!("{base}{path}") } else { format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/')) })
}
fn fetch(to: &Connection, key: Option<(String, String)>, r: Request) -> Result<Value> {
    let method: Method = r.method.to_ascii_uppercase().parse().map_err(|_| bad("Invalid HTTP method."))?;
    if ![Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE].contains(&method) {
        return Err(bad("Unsupported HTTP method."));
    }
    let body = r.body.map(|b| BASE64_STANDARD.decode(b)).transpose().map_err(|_| bad("Invalid content."))?.unwrap_or_default();
    let mut url = join(&to.url, &r.path)?;
    let home = check(&url)?;
    for _ in 0..5 {
        let uri = check(&url)?;
        let same = uri.authority() == home.authority() && uri.scheme() == home.scheme();
        // A redirect never gives access to the local network, unless it is the same address.
        let guard = Guard { local: to.local && same, dns: DefaultResolver::default() };
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .proxy(None)
            .user_agent("Attic")
            .build();
        let agent = ureq::Agent::with_parts(config, DefaultConnector::default(), guard);
        let mut request = axum::http::Request::builder().method(&method).uri(&uri);
        for (k, v) in &r.headers {
            let own = key.as_ref().is_some_and(|(h, _)| h.eq_ignore_ascii_case(k));
            if !own && !["host", "content-length", "transfer-encoding", "connection", "accept-encoding"].contains(&k.to_ascii_lowercase().as_str()) {
                request = request.header(k, v);
            }
        }
        if let Some((k, v)) = &key {
            request = request.header(k, v);
        }
        let sent = if body.is_empty() && method != Method::POST && method != Method::PUT && method != Method::PATCH {
            agent.run(request.body(()).map_err(|_| bad("Invalid header."))?)
        } else {
            agent.run(request.body(body.clone()).map_err(|_| bad("Invalid header."))?)
        };
        let res = sent.map_err(|e| {
            eprintln!("Extension connection: {}: {e}", uri.host().unwrap_or_default());
            Error(StatusCode::BAD_GATEWAY, format!("“{}” is not responding.", uri.host().unwrap_or_default()))
        })?;
        let status = res.status();
        let next = res.headers().get("location").and_then(|l| l.to_str().ok()).filter(|_| status.is_redirection() && method == Method::GET);
        if let Some(l) = next.map(str::to_owned) {
            let target = if l.starts_with('/') && !l.starts_with("//") { format!("{}://{}{l}", uri.scheme_str().unwrap_or("https"), uri.authority().map_or("", |a| a.as_str())) } else { l };
            let target = target.split('#').next().unwrap_or_default().to_owned();
            let follow = check(&target).is_ok_and(|t| key.is_none() || (t.authority() == home.authority() && t.scheme() == home.scheme()));
            if follow {
                url = target;
                continue;
            }
        }
        let headers: HashMap<String, String> =
            res.headers().iter().filter(|(k, _)| *k != "set-cookie").filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_owned()))).collect();
        let mut data = vec![];
        res.into_body().into_reader().take(MAX_REPLY + 1).read_to_end(&mut data).map_err(|_| Error::new(StatusCode::BAD_GATEWAY, "The response was cut off."))?;
        if data.len() as u64 > MAX_REPLY {
            return Err(Error::new(StatusCode::BAD_GATEWAY, "The response is larger than 10 MB."));
        }
        return Ok(json!({ "status": status.as_u16(), "headers": headers, "body": BASE64_STANDARD.encode(data) }));
    }
    Err(Error::new(StatusCode::BAD_GATEWAY, "Too many redirects."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_path_never_leaves_its_address() {
        let base = "https://a.org/api?x=1";
        assert_eq!(join(base, "").unwrap(), base);
        assert_eq!(join(base, "/v1/y?z=../2").unwrap(), "https://a.org/api/v1/y?z=../2");
        assert_eq!(join(base, "//b.org").unwrap(), "https://a.org/api/b.org");
        assert_eq!(join("https://a.org/", "?q=1").unwrap(), "https://a.org/?q=1");
        for p in ["../x", "a/%2e%2E/b", "a%2f..%2fb", "..\\x", "x#y", "a b", "%2e%2e%5cx"] {
            assert!(join(base, p).is_err(), "{p}");
        }
        for u in ["ftp://a.org", "https://moi:secret@a.org", "a.org", "https://", "https://a.org/#x"] {
            assert!(check(u).is_err(), "{u}");
        }
    }
    #[test]
    fn zones() {
        for (ip, z) in [
            ("8.8.8.8", Zone::Public), ("192.168.1.4", Zone::Local), ("127.0.0.1", Zone::Local), ("100.100.1.1", Zone::Local), ("169.254.169.254", Zone::Never),
            ("0.0.0.0", Zone::Never), ("224.0.0.1", Zone::Never), ("::1", Zone::Local), ("::ffff:10.0.0.1", Zone::Local), ("::ffff:169.254.169.254", Zone::Never),
            ("64:ff9b::a00:1", Zone::Local), ("2002:a00:1::", Zone::Local), ("fd00::1", Zone::Local), ("fe80::1", Zone::Never), ("2606:4700::1", Zone::Public), ("::", Zone::Never),
        ] {
            assert_eq!(zone(ip.parse().unwrap()), z, "{ip}");
        }
    }
}
