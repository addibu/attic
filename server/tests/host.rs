//! What an extension can ask of the server, and what it cannot.
mod common;
use axum::{Router, http::{HeaderMap, StatusCode}, routing::{any, get}};
use base64::{Engine, prelude::BASE64_STANDARD};
use common::{Client, id};
use attic::background::tick;
use serde_json::{Value, json};

/// Drops in an extension and turns it on with the permissions it asks for.
async fn enable(c: &Client, name: &str, more: Value, script: &str) {
    let dir = c.dir.join("extensions").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let mut m = json!({"api": 1, "name": name, "version": "1", "description": "Trial.", "author": "Lou", "permissions": [], "contributes": {}});
    m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    std::fs::write(dir.join("extension.json"), m.to_string()).unwrap();
    std::fs::write(dir.join("script.js"), script).unwrap();
    std::fs::write(dir.join("page.html"), "").unwrap();
    accept(c, name, &m["permissions"]).await;
}
async fn accept(c: &Client, name: &str, permissions: &Value) {
    let (s, _, b) = c.post(&format!("/api/extensions/{name}"), json!({"enabled": true, "permissions": permissions})).await;
    assert_eq!(s, 200, "{}", String::from_utf8_lossy(&b));
}
async fn call(c: &Client, ext: &str, method: &str, args: Value) -> (StatusCode, Value) {
    let (s, _, b) = c.post(&format!("/api/extensions/{ext}/call"), json!({"method": method, "args": args})).await;
    (s, serde_json::from_slice(&b).unwrap_or_default())
}
async fn ok(c: &Client, ext: &str, method: &str, args: Value) -> Value {
    let (s, v) = call(c, ext, method, args).await;
    assert_eq!(s, 200, "{method} : {v}");
    v
}
async fn failure(c: &Client, ext: &str) -> Value {
    let all: Vec<Value> = serde_json::from_slice(&c.get("/api/extensions").await.2).unwrap();
    all.into_iter().find(|e| e["id"] == ext).unwrap()["failure"].clone()
}
async fn serve(app: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await });
    at
}

#[tokio::test]
async fn storage_is_private_to_each_person_and_extension() {
    let c = Client::new().await;
    assert_eq!(call(&c, "a", "storage.list", json!([])).await.0, 403, "not turned on");
    enable(&c, "a", json!({}), "").await;
    enable(&c, "b", json!({}), "").await;
    ok(&c, "a", "storage.set", json!(["note:1", {"t": "é"}])).await;
    ok(&c, "a", "storage.set", json!(["note:2", 2])).await;
    ok(&c, "a", "storage.set", json!(["x", null])).await;
    assert_eq!(ok(&c, "a", "storage.get", json!(["note:1"])).await, json!({"t": "é"}));
    assert_eq!(ok(&c, "a", "storage.list", json!(["note:"])).await, json!([{"key": "note:1", "value": {"t": "é"}}, {"key": "note:2", "value": 2}]));
    assert_eq!(ok(&c, "b", "storage.list", json!([])).await, json!([]));
    let max = c.guest("Max").await;
    accept(&max, "a", &json!([])).await;
    assert_eq!(ok(&max, "a", "storage.list", json!([])).await, json!([]));
    assert_eq!(call(&c, "a", "storage.set", json!(["", 1])).await.0, 400);
    assert_eq!(call(&c, "a", "storage.set", json!(["k", "x".repeat(1_000_001)])).await.0, 400);
    assert_eq!(call(&c, "a", "unknown", json!([])).await.0, 400);
    for m in ["spaces.list", "connections.list", "publicPages.list", "endpoints.list", "files.tag"] {
        assert_eq!(call(&c, "a", m, json!([[], {}])).await.0, 403, "{m} requires a permission");
    }
    // Turning off keeps the data; but nothing can be reached any more.
    c.post("/api/extensions/a", json!({"enabled": false})).await;
    assert_eq!(call(&c, "a", "storage.get", json!(["x"])).await.0, 403);
    accept(&c, "a", &json!([])).await;
    assert_eq!(ok(&c, "a", "storage.get", json!(["note:2"])).await, 2);
    // Without a session, nothing.
    assert_eq!(call(&c.with(String::new()), "a", "storage.list", json!([])).await.0, 401);
}

#[tokio::test]
async fn tags_follow_the_rights_on_the_file() {
    let c = Client::new().await;
    let max = c.guest("Max").await;
    let d = c.folder("Common", None).await;
    let f = c.put("a.txt", Some(id(&d)), b"a").await;
    assert_eq!(c.act(json!({"action": "tag", "ids": [id(&f)], "add": ["Invoice", " invoice ", "2026"]})).await.1[0]["tags"], json!(["2026", "Invoice"]));
    c.share(&d, &max, false).await;
    assert_eq!(max.sees(&f).await.unwrap()["tags"], json!(["2026", "Invoice"]));
    assert_eq!(max.act(json!({"action": "tag", "ids": [id(&f)], "add": ["x"]})).await.0, 403);
    assert_eq!(c.act(json!({"action": "tag", "ids": [id(&f)], "add": ["a,b"]})).await.0, 400);
    let (_, _, b) = c.post("/api/copies", json!({"ids": [id(&f)], "parentId": null})).await;
    let copy: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(copy[0]["tags"], json!(["2026", "Invoice"]));
    assert_eq!(c.sees(&copy[0]).await.unwrap()["tags"], json!(["2026", "Invoice"]));
    assert_eq!(c.act(json!({"action": "tag", "ids": [id(&f)], "remove": ["INVOICE"]})).await.1[0]["tags"], json!(["2026"]));
}

#[tokio::test]
async fn connections_keep_the_secret_and_stay_on_their_address() {
    let c = Client::new().await;
    let other = serve(Router::new().fallback(any(|h: HeaderMap| async move { format!("other {:?}", h.get("x-api-key")) }))).await;
    let far = other.clone();
    let at = serve(
        Router::new()
            .route("/api/me", any(|h: HeaderMap, body: String| async move { ([("set-cookie", "a=b")], format!("{} {}", h["x-api-key"].to_str().unwrap(), body)) }))
            .route("/api/far", get(move || async move { (StatusCode::FOUND, [("location", far)]) }))
            .route("/api/near", get(|| async { (StatusCode::FOUND, [("location", "/api/me")]) })),
    )
    .await;
    enable(&c, "photos", json!({"permissions": ["connections"], "connections": [{"id": "gallery", "title": "Gallery", "secret": {"title": "Key", "header": "x-api-key"}}, {"id": "feed", "title": "Feed"}]}), "").await;
    let add = async |who: &Client, kind: &str, url: &str, secret: &str| {
        let (s, _, b) = who.post("/api/extensions/photos/connections", json!({"kind": kind, "name": "", "url": url, "secret": secret})).await;
        (s, serde_json::from_slice::<Value>(&b).unwrap())
    };
    let (s, made) = add(&c, "gallery", &format!("{at}/api"), "SECRET").await;
    assert_eq!(s, 200, "{made}");
    assert!(!made.to_string().contains("SECRET"));
    let list = ok(&c, "photos", "connections.list", json!([])).await;
    assert!(list.to_string().contains("gallery") && !list.to_string().contains("SECRET"));
    let get = async |i: &Value, options: Value| call(&c, "photos", "connections.fetch", json!([i["id"], options])).await;
    let body = |v: &Value| String::from_utf8(BASE64_STANDARD.decode(v["body"].as_str().unwrap()).unwrap()).unwrap();
    // The extension cannot replace the key, nor receive a cookie.
    let (s, r) = get(&made, json!({"path": "/me", "method": "POST", "headers": {"X-Api-Key": "wrong"}, "body": BASE64_STANDARD.encode("hello")})).await;
    assert_eq!((s, body(&r)), (StatusCode::OK, "SECRET hello".into()));
    assert!(r["headers"]["set-cookie"].is_null());
    assert_eq!(body(&get(&made, json!({"path": "/near"})).await.1), "SECRET ");
    let r = get(&made, json!({"path": "/far"})).await.1;
    assert_eq!(r["status"], 302, "the key is not sent elsewhere");
    assert_eq!(get(&made, json!({"path": "/../other"})).await.0, 400);
    // Without a key, a redirect is followed, but not to another address on the local network.
    let feed = add(&c, "feed", &format!("{at}/api/far"), "").await.1;
    assert_eq!(get(&feed, json!({})).await.0, 502);

    for (url, secret) in [("ftp://a.org", "k"), ("http://169.254.169.254/", "k"), ("http://0.0.0.0/", "k"), (at.as_str(), ""), ("http://name-that-does-not-exist.invalid", "k")] {
        assert_eq!(add(&c, "gallery", url, secret).await.0, 400, "{url}");
    }
    let max = c.guest("Max").await;
    accept(&max, "photos", &json!(["connections"])).await;
    assert_eq!(add(&max, "feed", &at, "").await.0, 403, "local network reserved for whoever manages the server");
    assert_eq!(call(&max, "photos", "connections.fetch", json!([made["id"], {}])).await.0, 404);
    ok(&c, "photos", "connections.remove", json!([made["id"]])).await;
    assert_eq!(get(&made, json!({})).await.0, 404);
}

#[tokio::test]
async fn spaces_are_shared_with_their_members_only() {
    let c = Client::new().await;
    let (max, zoe) = (c.guest("Max").await, c.guest("Zoé").await);
    let p = json!(["spaces"]);
    enable(&c, "maps", json!({"permissions": p}), "").await;
    accept(&max, "maps", &p).await;
    accept(&zoe, "maps", &p).await;
    let s = ok(&c, "maps", "spaces.create", json!(["Holidays"])).await;
    let space = id(&s);
    let v1 = ok(&c, "maps", "spaces.set", json!([space, "carte", {"n": 1}])).await;
    assert_eq!(call(&max, "maps", "spaces.entries", json!([space])).await.0, 404);
    let url = format!("/api/extensions/maps/spaces/{space}/members");
    let max_id = max.me().await;
    assert_eq!(max.post(&url, json!({"user": max_id, "member": true})).await.0, 404, "nobody can invite themselves");
    assert_eq!(c.post(&url, json!({"user": max_id, "member": true})).await.0, 204);
    let stamp = ok(&c, "maps", "spaces.stamp", json!([])).await;
    assert_eq!(ok(&max, "maps", "spaces.get", json!([space, "carte"])).await, json!({"key": "carte", "value": {"n": 1}, "version": v1, "author": "Lou"}));
    // Two writes at the same time: the second one is told.
    ok(&max, "maps", "spaces.set", json!([space, "carte", {"n": 2}, v1])).await;
    assert_eq!(call(&c, "maps", "spaces.set", json!([space, "carte", {"n": 3}, v1])).await.0, 409);
    assert_eq!(ok(&c, "maps", "spaces.get", json!([space, "carte"])).await["author"], "Max");
    assert_ne!(ok(&c, "maps", "spaces.stamp", json!([])).await, stamp);
    assert_eq!(call(&max, "maps", "spaces.delete", json!([space])).await.0, 403);
    assert_eq!(max.post(&url, json!({"user": zoe.me().await, "member": true})).await.0, 403);
    assert_eq!(ok(&zoe, "maps", "spaces.list", json!([])).await, json!([]));
    ok(&max, "maps", "spaces.leave", json!([space])).await;
    assert_eq!(call(&max, "maps", "spaces.get", json!([space, "carte"])).await.0, 404);
}

#[tokio::test]
async fn visitors_can_only_answer_a_public_page() {
    let c = Client::new().await;
    enable(&c, "forms", json!({"permissions": ["public"], "contributes": {"public": [{"id": "f", "title": "Form", "entry": "page.html"}]}}), "").await;
    assert_eq!(call(&c, "forms", "publicPages.create", json!([{"page": "other"}])).await.0, 400);
    let p = ok(&c, "forms", "publicPages.create", json!([{"page": "f", "data": {"q": "Oui ?"}, "days": 2}])).await;
    let url = format!("/api/pages/{}", p["token"].as_str().unwrap());
    let visitor = c.with(String::new());
    let seen: Value = serde_json::from_slice(&visitor.get(&url).await.2).unwrap();
    assert_eq!((&seen["data"], &seen["owner"], &seen["contribution"]["entry"]), (&json!({"q": "Oui ?"}), &json!("Lou"), &json!("page.html")));
    assert_eq!(visitor.post(&url, json!({"value": {"r": "yes"}})).await.0, 204);
    assert_eq!(visitor.post(&url, json!({"value": "x".repeat(64_001)})).await.0, 400);
    assert_eq!(visitor.post("/api/extensions/forms/call", json!({"method": "publicPages.list", "args": []})).await.0, 401);
    let a = ok(&c, "forms", "publicPages.answers", json!([p["token"]])).await;
    assert_eq!((a.as_array().unwrap().len(), &a[0]["value"]), (1, &json!({"r": "yes"})));
    ok(&c, "forms", "publicPages.removeAnswer", json!([p["token"], a[0]["id"]])).await;
    let max = c.guest("Max").await;
    accept(&max, "forms", &json!(["public"])).await;
    assert_eq!(call(&max, "forms", "publicPages.answers", json!([p["token"]])).await.0, 404);
    // Extension turned off by its author: the page closes.
    c.post("/api/extensions/forms", json!({"enabled": false})).await;
    assert_eq!(visitor.get(&url).await.0, 404);
    assert_eq!(visitor.post(&url, json!({"value": 1})).await.0, 404);
    accept(&c, "forms", &json!(["public"])).await;
    let old = ok(&c, "forms", "publicPages.create", json!([{"page": "f", "days": 0}])).await;
    assert_eq!(visitor.get(&format!("/api/pages/{}", old["token"].as_str().unwrap())).await.0, 404, "past date");
}

const TAGGER: &str = r#"
attic.background(async (e) => {
  await attic.storage.set("passage:" + Date.now() + Math.random(), e.type);
  if (e.type !== "files") return attic.ui.badge(3);
  for (const f of e.files) {
    if (!f.name.endsWith(".txt")) continue;
    const t = await attic.files.readText(f.id);
    if (t.includes("invoice")) await attic.files.tag([f.id], { add: ["Invoice"] });
    await attic.files.create(f.name + ".seen.txt", "read: " + t + " é€😀", f.parentId);
  }
});"#;

#[tokio::test]
async fn background_tasks_react_to_files_and_time() {
    let c = Client::new().await;
    c.put("before.txt", None, b"invoice").await;
    enable(&c, "tri", json!({"permissions": ["files:read", "files:write", "background"], "background": {"entry": "script.js", "every": 5, "on": ["files"]}}), TAGGER).await;
    tick(&c.state).await.unwrap();
    assert_eq!(failure(&c, "tri").await, Value::Null);
    assert_eq!(c.all().await.len(), 1, "what was there before is not an arrival");
    let list: Value = serde_json::from_slice(&c.get("/api/items").await.2).unwrap();
    assert_eq!(list["badges"], json!({"tri": 3}));

    let f = c.put("a.txt", None, "an invoice é".as_bytes()).await;
    for _ in 0..3 { tick(&c.state).await.unwrap(); }
    assert_eq!(failure(&c, "tri").await, Value::Null);
    let all = c.all().await;
    let names: Vec<&str> = all.iter().map(|i| i["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 3, "no loop on its own files: {names:?}");
    assert_eq!(c.sees(&f).await.unwrap()["tags"], json!(["Invoice"]));
    let made = all.iter().find(|i| i["name"] == "a.txt.seen.txt").unwrap();
    assert_eq!(c.get(&format!("/api/files/{}", id(made))).await.2, "read: an invoice é é€😀".as_bytes());
    let runs = ok(&c, "tri", "storage.list", json!(["passage:"])).await;
    assert_eq!(runs.as_array().unwrap().iter().map(|r| r["value"].as_str().unwrap()).collect::<Vec<_>>().len(), 2, "{runs}");

    // Turned off: nothing runs any more.
    c.post("/api/extensions/tri", json!({"enabled": false})).await;
    let g = c.put("b.txt", None, b"invoice").await;
    tick(&c.state).await.unwrap();
    assert_eq!(c.sees(&g).await.unwrap()["tags"], json!([]));
}

#[tokio::test]
async fn a_background_task_cannot_escape_or_hang() {
    let c = Client::new().await;
    let m = json!({"permissions": ["background"], "background": {"entry": "script.js", "every": 5}});
    let cases = [
        ("no-permission", "attic.background(async () => { await attic.files.list(); })", "files:read"),
        ("waits", "attic.background(() => new Promise(() => {}))", "promise"),
        ("memory", "attic.background(async () => { const a = []; for (;;) a.push(new Uint8Array(1e6)); })", ""),
        ("globales", "attic.background(async () => { throw new Error([typeof fetch, typeof require, typeof process, typeof __host, typeof std, typeof os].join()); })", "undefined,undefined,undefined,undefined,undefined,undefined"),
        ("syntax", "attic.background(async () => {", ""),
        ("empty", "1", "attic.background"),
    ];
    for (name, script, _) in &cases { enable(&c, name, m.clone(), script).await; }
    tick(&c.state).await.unwrap();
    for (name, _, says) in &cases {
        let f = failure(&c, name).await;
        assert!(f.as_str().is_some_and(|f| f.contains(says)), "{name} : {f}");
    }
}

#[tokio::test]
async fn an_endpoint_answers_other_software_without_touching_attic() {
    let c = Client::new().await;
    let script = r#"attic.background(async (r) => {
      if (r.path === "/lent") for (;;) {}
      if (r.path === "/nothing") return;
      return { status: 201, headers: { "content-type": "text/html", "set-cookie": "session=x", "content-security-policy": "default-src *" },
        body: JSON.stringify([r.method, r.path, r.query, r.data, await r.text(), r.headers.cookie ?? null]) };
    });"#;
    enable(&c, "point", json!({"permissions": ["background", "endpoints"], "background": {"entry": "script.js"}}), script).await;
    let e = ok(&c, "point", "endpoints.create", json!([{"for": "mail"}])).await;
    let path = e["path"].as_str().unwrap();
    let (s, h, b) = c.send("POST", &format!("{path}a/b?x=1"), &[], "hiya").await;
    assert_eq!((s, serde_json::from_slice::<Value>(&b).unwrap()), (StatusCode::CREATED, json!(["POST", "/a/b", "x=1", {"for": "mail"}, "hiya", null])));
    assert!(h.get("set-cookie").is_none());
    assert_eq!(h.get_all("content-security-policy").iter().count(), 1);
    assert!(h["content-security-policy"].to_str().unwrap().contains("sandbox"));
    assert_eq!(c.with(String::new()).send("PROPFIND", path, &[], "").await.0, 201);
    assert_eq!(c.get(&format!("{path}nothing")).await.0, 204);
    let t = std::time::Instant::now();
    assert_eq!(c.get(&format!("{path}lent")).await.0, 502);
    assert!(t.elapsed().as_secs() < 25);
    ok(&c, "point", "endpoints.remove", json!([e["token"]])).await;
    assert_eq!(c.get(path).await.0, 404);
}

#[tokio::test]
async fn two_factor_sign_in() {
    let c = Client::new().await;
    let v = |b: &[u8]| serde_json::from_slice::<Value>(b).unwrap();
    assert_eq!(c.post("/api/2fa/start", json!({"password": "wrong"})).await.0, 403);
    let start = v(&c.post("/api/2fa/start", json!({"password": "a good secret"})).await.2);
    let secret = start["secret"].as_str().unwrap().to_owned();
    let raw = attic::twofactor::unbase32(&secret).unwrap();
    let code = |shift: i64| attic::twofactor::code(&raw, attic::now() / 30_000 + shift);
    let login = async |code: Option<&str>| c.post("/api/login", json!({"name": "Lou", "password": "a good secret", "code": code})).await;
    assert_eq!(login(None).await.0, 200, "offering is not enough to turn it on");
    assert_eq!(c.post("/api/2fa/enable", json!({"password": "a good secret", "secret": secret, "code": "abc"})).await.0, 400);
    let (s, _, b) = c.post("/api/2fa/enable", json!({"password": "a good secret", "secret": secret, "code": code(-1)})).await;
    assert_eq!(s, 200);
    let recovery = v(&b)["recovery"].as_array().unwrap().clone();
    assert_eq!(recovery.len(), 8);

    let (s, h, _) = login(None).await;
    assert!(s == 428 && h.get("set-cookie").is_none());
    assert_eq!(c.post("/api/login", json!({"name": "Lou", "password": "wrong", "code": code(0)})).await.0, 401);
    assert_eq!(login(Some(&code(-1))).await.0, 401, "already used when turning it on");
    let now = code(0);
    assert_eq!(login(Some(&format!("{} {}", &now[..3], &now[3..]))).await.0, 200);
    assert_eq!(login(Some(&now)).await.0, 401, "a code only works once");
    let spare = recovery[0].as_str().unwrap();
    assert_eq!(login(Some(spare)).await.0, 200);
    assert_eq!(login(Some(spare)).await.0, 401);
    let mut last = StatusCode::OK;
    for _ in 0..11 { last = login(Some("000000")).await.0; }
    assert_eq!(last, 429, "codes cannot be guessed");
    // Lost phone: the command on the machine restores access.
    let copy = Client::new().await;
    let on = copy.state.clone();
    on.db().execute("UPDATE users SET totp = ?", [&secret]).unwrap();
    assert_eq!(copy.post("/api/login", json!({"name": "Lou", "password": "a good secret"})).await.0, 428);
    let new = attic::auth::reset(&on.db(), "Lou").unwrap();
    assert_eq!(copy.post("/api/login", json!({"name": "Lou", "password": new})).await.0, 200);
}

#[tokio::test]
async fn a_setup_page_comes_before_the_background_task() {
    let c = Client::new().await;
    let count = "attic.background(async () => { await attic.storage.set('n', (await attic.storage.get('n') ?? 0) + 1); })";
    let m = json!({"permissions": ["background"], "background": {"entry": "script.js", "every": 5}, "contributes": {"setup": {"title": "Start", "entry": "page.html"}}});
    let ready = async |who: &Client| {
        let all: Vec<Value> = serde_json::from_slice(&who.get("/api/extensions").await.2).unwrap();
        let e = all.into_iter().find(|e| e["id"] == "feed").unwrap();
        (e["enabled"].as_bool().unwrap(), e["ready"].as_bool().unwrap())
    };
    assert_eq!(c.post("/api/extensions/feed/ready", json!({})).await.0, 403, "not turned on");
    enable(&c, "feed", m.clone(), count).await;
    let max = c.guest("Max").await;
    accept(&max, "feed", &m["permissions"]).await;
    assert_eq!(ready(&c).await, (true, false));
    tick(&c.state).await.unwrap();
    assert_eq!(ok(&c, "feed", "storage.get", json!(["n"])).await, Value::Null, "nothing before setup is finished");
    assert_eq!(c.post("/api/extensions/feed/ready", json!({})).await.0, 204);
    tick(&c.state).await.unwrap();
    assert_eq!(ok(&c, "feed", "storage.get", json!(["n"])).await, 1);
    assert_eq!((ready(&c).await, ready(&max).await), ((true, true), (true, false)), "each person does their own");
    accept(&c, "feed", &m["permissions"]).await;
    assert_eq!(ready(&c).await, (true, true), "accepting again does not start everything over");
    c.post("/api/extensions/feed", json!({"enabled": false})).await;
    accept(&c, "feed", &m["permissions"]).await;
    assert_eq!(ready(&c).await, (true, false));

    // The page must exist, and stay in the folder.
    for entry in ["missing.html", "../page.html"] {
        let mut bad = json!({"api": 1, "name": "x", "version": "1", "permissions": m["permissions"], "background": m["background"], "contributes": m["contributes"]});
        bad["contributes"]["setup"]["entry"] = json!(entry);
        std::fs::write(c.dir.join("extensions/feed/extension.json"), bad.to_string()).unwrap();
        assert_eq!(c.post("/api/extensions/feed", json!({"enabled": true, "permissions": ["background"]})).await.0, 400, "{entry}");
    }
}
