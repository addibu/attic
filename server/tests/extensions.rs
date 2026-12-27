//! Installing an extension: from the project, or from a GitHub repository.
mod common;
use axum::{Router, http::StatusCode, routing::get};
use common::Client;
use attic::catalog::{self, Repo};
use serde_json::{Value, json};
use std::{io::Write, path::Path, sync::{Arc, Mutex}};

type Files<'a> = &'a [(&'a str, &'a str)];
/// An archive like GitHub's.
fn archive(commit: &str, files: Files) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for (name, text) in files {
        z.start_file(format!("repo-{commit}/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.set_comment(commit).unwrap();
    z.finish().unwrap().into_inner()
}
fn manifest(version: &str, permissions: Value) -> String {
    json!({"api": 1, "name": "Clock", "version": version, "description": "Tells the time.", "author": "Lou", "permissions": permissions,
        "contributes": {"pages": [{"id": "h", "title": "Clock", "entry": "index.html"}]}}).to_string()
}
/// A fake GitHub that only knows `lou/clock`.
async fn github(c: &Client) -> Arc<Mutex<Vec<u8>>> {
    let zip = Arc::new(Mutex::new(vec![]));
    let served = zip.clone();
    let app = Router::new().route("/lou/clock/zip/{branch}", get(move || { let z = served.lock().unwrap().clone(); async move { z } }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    c.state.github.set(format!("http://{}", listener.local_addr().unwrap())).unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });
    zip
}
async fn install(c: &Client, source: &str) -> (StatusCode, Value) {
    let (s, _, b) = c.post("/api/extensions", json!({"source": source})).await;
    (s, serde_json::from_slice(&b).unwrap())
}
async fn list(c: &Client) -> Vec<Value> { serde_json::from_slice(&c.get("/api/extensions").await.2).unwrap() }
const URL: &str = "https://github.com/lou/clock";

#[tokio::test]
async fn install_update_and_remove_from_github() {
    let c = Client::new().await;
    let zip = github(&c).await;
    *zip.lock().unwrap() = archive("aaa", &[("extension.json", &manifest("1.0.0", json!([]))), ("index.html", "hi"), (".github/x.yml", "no"), ("../../outside.txt", "no"), ("js/a.js", "1")]);
    assert_eq!(install(&c, "https://github.com/lou/clock/").await, (StatusCode::OK, json!({"id": "clock"})));
    let e = &list(&c).await[0];
    assert_eq!((&e["name"], &e["enabled"], &e["source"]), (&json!("Clock"), &json!(false), &json!(URL)), "installed, but not on");
    let dir = c.dir.join("extensions/clock");
    assert!(dir.join("js/a.js").exists() && !dir.join(".github").exists() && !c.dir.join("outside.txt").exists() && !c.dir.join("extensions/outside.txt").exists());
    assert_eq!(c.get("/extensions/clock/.attic.json").await.0, 404);
    assert_eq!(install(&c, URL).await.0, 409, "already installed");

    // Update: nothing new, then a new version, then a broken version.
    assert_eq!(c.post("/api/extensions/clock", json!({"enabled": true, "permissions": []})).await.0, 200);
    let update = async || { let (s, _, b) = c.post("/api/extensions/clock/update", json!({})).await; (s, serde_json::from_slice::<Value>(&b).unwrap()["updated"].clone()) };
    assert_eq!(update().await, (StatusCode::OK, json!(false)));
    *zip.lock().unwrap() = archive("bbb", &[("extension.json", &manifest("1.1.0", json!(["files:read"]))), ("index.html", "four")]);
    assert_eq!(update().await, (StatusCode::OK, json!(true)));
    let e = &list(&c).await[0];
    assert_eq!((&e["version"], &e["enabled"], &e["changed"]), (&json!("1.1.0"), &json!(false), &json!(true)), "it asks for more: consent again");
    assert!(!dir.join("js").exists());
    *zip.lock().unwrap() = archive("ccc", &[("extension.json", "{")]);
    assert_eq!(update().await.0, 400);
    assert_eq!(c.get("/extensions/clock/index.html").await.2, b"four", "the old one stays");

    // Removed, then another one with the same name: the earlier consent no longer counts.
    assert_eq!(c.send("DELETE", "/api/extensions/clock", &[], "").await.0, 204);
    assert_eq!(std::fs::read_dir(c.dir.join("extensions")).unwrap().count(), 0, "nothing is left lying around");
    *zip.lock().unwrap() = archive("ddd", &[("extension.json", &manifest("1.0.0", json!([]))), ("index.html", "other")]);
    install(&c, URL).await;
    let e = &list(&c).await[0];
    assert!(e["enabled"] == false && e["changed"] == false);
}

#[tokio::test]
async fn refuses_what_is_not_an_extension_or_not_allowed() {
    let c = Client::new().await;
    let zip = github(&c).await;
    for bad in ["https://example.org/lou/clock", "https://github.com/lou", "https://github.com/lou/../x", "https://github.com/lou/clock/issues", "", "../x"] {
        assert_eq!(install(&c, bad).await.0, 400, "{bad}");
    }
    assert_eq!(install(&c, "https://github.com/lou/absent").await.0, 404);
    for files in [&[("README.md", "x")][..], &[("extension.json", "{}")], &[("extension.json", &manifest("1", json!([])))], &[("extension.json", &manifest("1", json!(["everything"]))), ("index.html", "")]] {
        *zip.lock().unwrap() = archive("a", files);
        assert_eq!(install(&c, URL).await.0, 400);
    }
    *zip.lock().unwrap() = b"not an archive".to_vec();
    assert_eq!(install(&c, URL).await.0, 400);
    let heavy = "0".repeat(21_000_000);
    *zip.lock().unwrap() = archive("a", &[("extension.json", &manifest("1", json!([]))), ("index.html", &heavy)]);
    assert_eq!(install(&c, URL).await.0, 400, "booby-trapped archive");
    assert_eq!(std::fs::read_dir(c.dir.join("extensions")).unwrap().count(), 0, "nothing is left after a refusal");

    // A subfolder, from a specific branch.
    *zip.lock().unwrap() = archive("a", &[("README.md", ""), ("tools/time/extension.json", &manifest("1", json!([]))), ("tools/time/index.html", "ok")]);
    assert_eq!(install(&c, "https://github.com/lou/clock/tree/main/tools/time").await.1, json!({"id": "time"}));

    // An invited person does not choose the code that runs for others.
    let max = c.guest("Max").await;
    assert_eq!(install(&max, URL).await.0, 403);
    assert_eq!(max.send("DELETE", "/api/extensions/time", &[], "").await.0, 403);
    assert_eq!(max.post("/api/extensions/time/update", json!({})).await.0, 403);

    // A folder dropped in by hand is never deleted: someone may be working in it.
    catalog::create(&c.dir.join("extensions/my-tool")).unwrap();
    assert_eq!(c.send("DELETE", "/api/extensions/my-tool", &[], "").await.0, 409);
    assert!(c.dir.join("extensions/my-tool/index.html").exists());
}

#[tokio::test]
async fn the_catalogue_is_ready_to_install() {
    let c = Client::new().await;
    let all: Vec<Value> = serde_json::from_slice(&c.get("/api/catalogue").await.2).unwrap();
    assert!(all.len() >= 3);
    for e in all.iter().filter(|e| e["source"] == "attic") {
        assert_eq!(c.post("/api/extensions", json!({"source": "attic", "id": e["id"]})).await.0, 200, "{e}");
        let (s, _, b) = c.post(&format!("/api/extensions/{}/update", e["id"].as_str().unwrap()), json!({})).await;
        assert_eq!((s, &b[..]), (StatusCode::OK, &br#"{"updated":false}"#[..]));
    }
    assert!(list(&c).await.iter().all(|e| e["error"].is_null() && e["enabled"] == false));
    assert_eq!(c.post("/api/extensions", json!({"source": "attic", "id": "missing"})).await.0, 400);
}

/// Automatic check of pull requests: every extension of the project and every link in the catalogue.
#[test]
fn every_proposed_extension_is_ready() {
    let mut ids = vec![];
    for d in std::fs::read_dir("../extensions").unwrap().map(|d| d.unwrap().path()).filter(|d| d.is_dir()) {
        assert_eq!(catalog::review(&d), Vec::<String>::new(), "{}", d.display());
        ids.push(d.file_name().unwrap().to_string_lossy().into_owned());
    }
    // The examples in the guide must work as they are.
    for d in std::fs::read_dir("../docs/examples").unwrap().map(|d| d.unwrap().path()).filter(|d| d.is_dir()) {
        assert_eq!(catalog::review(&d), Vec::<String>::new(), "{}", d.display());
    }
    for l in catalog::linked().unwrap() {
        assert!(![&l.name, &l.description, &l.author].iter().any(|t| t.trim().is_empty()), "name, description and author are required: {}", l.source);
        ids.push(Repo::parse(&l.source).unwrap().id());
    }
    let count = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), count, "two extensions have the same name");
}

#[test]
fn review_says_what_to_fix() {
    let dir = std::env::temp_dir().join(format!("attic-ext-{}/my-tool", attic::random::<6>()));
    catalog::create(&dir).unwrap();
    assert_eq!(catalog::review(&dir), Vec::<String>::new(), "the template is ready as it is");
    assert!(catalog::create(&dir).is_err(), "overwrites nothing");
    std::fs::write(dir.join("extension.json"), json!({"api": 1, "name": "X", "version": "1", "permision": [],
        "contributes": {"actions": [{"id": "a", "title": "A", "entry": "index.html", "fileTypes": ["csv"]}]}}).to_string()).unwrap();
    std::fs::write(dir.join("index.html"), "<script src=\"https://cdn.org/x.js\"></script>\n<script>\nlocalStorage.x = 1;\nfetch(\"https://api.org/v1\");\n</script>").unwrap();
    let found = catalog::review(&dir).join("\n");
    for part in ["description", "author", "permision", "“csv”", "line 1", "line 3", "network:https://api.org"] {
        assert!(found.contains(part), "{part}: {found}");
    }
    // Powers are announced, and a background script that does not start shows before publishing.
    let script = |permissions: Value, script: &str| {
        std::fs::write(dir.join("extension.json"), json!({"api": 1, "name": "X", "version": "1", "description": "d", "author": "a", "permissions": permissions, "background": {"entry": "script.js", "every": 5}}).to_string()).unwrap();
        std::fs::write(dir.join("script.js"), script).unwrap();
        catalog::review(&dir).join("\n")
    };
    assert!(script(json!([]), "").contains("“background”"));
    assert!(script(json!(["background"]), "document.title").contains("script.js"));
    let index = std::fs::read(dir.join("index.html")).unwrap();
    std::fs::write(dir.join("index.html"), "").unwrap();
    assert_eq!(script(json!(["background"]), "attic.background(() => {})"), "", "a background task is enough");
    std::fs::write(dir.join("index.html"), index).unwrap();
    std::fs::write(dir.join("extension.json"), manifest("1", json!([]))).unwrap();
    std::fs::remove_file(dir.join("index.html")).unwrap();
    assert!(catalog::review(&dir)[0].contains("can’t be found"));
    std::fs::remove_dir_all(Path::new(&dir).parent().unwrap()).unwrap();
}
