//! Resuming uploads (tus 1.0.0).
mod common;
use axum::body::Body;
use base64::{Engine, prelude::BASE64_STANDARD};
use common::{Client, Reply, id};
use serde_json::{Value, json};

const TUS: (&str, &str) = ("tus-resumable", "1.0.0");
const BYTES: (&str, &str) = ("content-type", "application/offset+octet-stream");

async fn create(c: &Client, size: usize, meta: &[(&str, &str)]) -> Reply {
    let meta: Vec<String> = meta.iter().map(|(k, v)| format!("{k} {}", BASE64_STANDARD.encode(v))).collect();
    c.send("POST", "/api/uploads", &[TUS, ("upload-length", &size.to_string()), ("upload-metadata", &meta.join(","))], "").await
}
async fn started(c: &Client, size: usize, meta: &[(&str, &str)]) -> String {
    let (s, h, b) = create(c, size, meta).await;
    assert_eq!(s, 201, "{}", String::from_utf8_lossy(&b));
    h["location"].to_str().unwrap().into()
}
async fn push(c: &Client, url: &str, at: usize, body: impl Into<Body>) -> Reply {
    c.send("PATCH", url, &[TUS, BYTES, ("upload-offset", &at.to_string())], body).await
}
async fn offset(c: &Client, url: &str) -> String {
    let (s, h, _) = c.send("HEAD", url, &[TUS], "").await;
    assert_eq!((s.as_u16(), h["cache-control"].to_str().unwrap()), (200, "no-store"));
    h["upload-offset"].to_str().unwrap().into()
}
/// Sends `sent` then cuts the connection.
fn broken(sent: &'static [u8]) -> Body {
    Body::from_stream(tokio_stream::iter([Ok(sent), Err(std::io::Error::other("coupure"))]))
}

#[tokio::test]
async fn an_interrupted_upload_continues_even_after_a_restart() {
    let mut c = Client::new().await;
    let url = started(&c, 10, &[("filename", "café.txt"), ("modified", "1700000000000")]).await;
    assert_eq!(push(&c, &url, 0, broken(b"0123")).await.0, 400);
    assert_eq!(offset(&c, &url).await, "4");
    let waiting: Value = serde_json::from_slice(&c.get("/api/uploads").await.2).unwrap();
    assert_eq!((waiting[0]["name"].as_str(), waiting[0]["received"].as_i64()), (Some("café.txt"), Some(4)));

    // Sudden stop: bytes written without being confirmed, and an unknown file.
    let name = url.rsplit('/').next().unwrap().to_owned();
    let file = c.dir.join("uploads").join(&name);
    std::fs::write(&file, b"0123????").unwrap();
    std::fs::write(c.dir.join("uploads/lost"), b"x").unwrap();
    let empty = std::env::temp_dir().join(format!("attic-test-{}", attic::random::<8>()));
    c.app = axum::Router::new();
    c.state = attic::State::open(&empty, &empty).unwrap();
    c.state = attic::State::open(&c.dir, &c.dir.join("extensions")).unwrap();
    std::fs::remove_dir_all(empty).unwrap();
    c.app = attic::app(c.state.clone());
    assert!(!c.dir.join("uploads/lost").exists());

    assert_eq!(offset(&c, &url).await, "4");
    assert_eq!(push(&c, &url, 2, "23456789").await.0, 409, "wrong place");
    let (s, h, _) = push(&c, &url, 4, "456789").await;
    assert_eq!((s.as_u16(), h["upload-offset"].to_str().unwrap()), (204, "10"));
    let item = &c.all().await[0];
    assert_eq!((item["name"].as_str(), item["modified"].as_i64(), id(item)), (Some("café.txt"), Some(1_700_000_000_000), h["attic-item"].to_str().unwrap()));
    assert_eq!(c.get(&format!("/api/files/{}", id(item))).await.2, b"0123456789");
    assert!(attic::files::verify(&c.state.db(), &c.dir).unwrap().problems.is_empty(), "correct hash despite resuming");
    assert_eq!(std::fs::read_dir(c.dir.join("uploads")).unwrap().count(), 0);

    // The confirmation was lost: asking again does not create a duplicate.
    assert_eq!(offset(&c, &url).await, "10");
    assert_eq!(push(&c, &url, 10, "").await.1["attic-item"], id(item));
    assert_eq!(c.all().await.len(), 1);
}

#[tokio::test]
async fn follows_the_protocol() {
    let c = Client::new().await;
    let (s, h, _) = c.send("OPTIONS", "/api/uploads", &[], "").await;
    assert_eq!((s.as_u16(), h["tus-version"].to_str().unwrap()), (204, "1.0.0"));
    assert_eq!(c.send("POST", "/api/uploads", &[("upload-length", "1")], "").await.0, 412, "version missing");
    assert_eq!(create(&c, 5, &[("filename", "../x")]).await.0, 400);
    assert_eq!(create(&c, usize::MAX / 4, &[("filename", "x")]).await.0, 507);
    assert_eq!(create(&c, 5, &[("filename", "x"), ("parentId", "unknown")]).await.0, 404);
    let (s, h, _) = create(&c, 0, &[("filename", "empty")]).await;
    assert!(s == 201 && h.contains_key("attic-item") && h.contains_key("upload-expires"));

    let url = started(&c, 3, &[("filename", "x")]).await;
    assert_eq!(c.send("PATCH", &url, &[TUS, ("upload-offset", "0")], "abc").await.0, 415);
    assert_eq!(push(&c, &url, 0, "too long").await.0, 413);
    let max = c.guest("Max").await;
    assert_eq!(max.send("HEAD", &url, &[TUS], "").await.0, 404, "to each their own uploads");
    assert_eq!(push(&max, &url, 0, "abc").await.0, 404);
    assert_eq!(max.send("DELETE", &url, &[TUS], "").await.0, 404);
    assert_eq!(c.send("DELETE", &url, &[TUS], "").await.0, 204);
    assert_eq!(c.send("HEAD", &url, &[TUS], "").await.0, 404);

    let url = started(&c, 3, &[("filename", "x")]).await;
    push(&c, &url, 0, "a").await;
    c.state.db().execute("UPDATE uploads SET expires = 1", []).unwrap();
    attic::uploads::expire(&c.state).unwrap();
    assert_eq!(c.send("HEAD", &url, &[TUS], "").await.0, 404);
    assert_eq!(std::fs::read_dir(c.dir.join("uploads")).unwrap().count(), 0);
}

#[tokio::test]
async fn a_vanished_folder_does_not_lose_the_upload() {
    let c = Client::new().await;
    let d = c.folder("D", None).await;
    let url = started(&c, 3, &[("filename", "x"), ("parentId", id(&d))]).await;
    c.act(json!({"action": "trash", "ids": [id(&d)]})).await;
    assert_eq!(push(&c, &url, 0, "abc").await.0, 409);
    assert_eq!((offset(&c, &url).await.as_str(), c.on_disk()), ("3", 0));
    c.act(json!({"action": "restore", "ids": [id(&d)]})).await;
    assert_eq!(push(&c, &url, 3, "").await.0, 204);
    assert_eq!(c.all().await.len(), 2);
}

#[tokio::test]
async fn a_stuck_connection_gives_way_and_replacing_makes_a_version() {
    let c = Client::new().await;
    let f = c.put("a", None, b"former").await;
    let url = started(&c, 4, &[("filename", "a"), ("replace", id(&f))]).await;
    // This connection will never finish: the browser has already moved on.
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<&'static [u8]>>(1);
    let stuck = push(&c, &url, 0, Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx)));
    let next = async {
        tx.send(Ok(b"ab")).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert_eq!(offset(&c, &url).await, "2");
        push(&c, &url, 2, "cd").await.0
    };
    let (first, second) = tokio::join!(stuck, next);
    assert_eq!((first.0.as_u16(), second.as_u16()), (400, 204));
    let now = c.sees(&f).await.unwrap();
    assert_eq!((now["versions"].as_i64(), c.get(&format!("/api/files/{}", id(&f))).await.2.as_slice()), (Some(1), b"abcd".as_slice()));
}
