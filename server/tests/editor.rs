//! Several people writing, and the date of photos.
mod common;
use axum::{body::Body, http::Request};
use common::{Client, id};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::time::Duration;
use tower::ServiceExt;

struct Page<'a> {
    who: &'a Client,
    file: String,
    session: String,
    seat: String,
    text: String,
    stream: axum::body::BodyDataStream,
    left: String,
}
impl<'a> Page<'a> {
    async fn open(who: &'a Client, file: &Value) -> Self {
        let url = format!("/api/files/{}/edit", id(file));
        let (s, _, b) = who.post(&url, json!({})).await;
        assert_eq!(s, 200, "{}", String::from_utf8_lossy(&b));
        let o: Value = serde_json::from_slice(&b).unwrap();
        let get = |k: &str| o[k].as_str().unwrap().to_owned();
        let uri = format!("{url}?session={}&seat={}&rev={}", get("session"), get("seat"), o["rev"]);
        let res = who.app.clone().oneshot(Request::get(uri).header("cookie", &who.cookie).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(res.status(), 200);
        Page { who, file: id(file).into(), session: get("session"), seat: get("seat"), text: get("text"), stream: res.into_body().into_data_stream(), left: String::new() }
    }
    async fn write(&self, rev: usize, number: i64, op: Value) -> u16 {
        let body = json!({"session": self.session, "seat": self.seat, "rev": rev, "number": number, "op": op}).to_string();
        self.who.send("PUT", &format!("/api/files/{}/edit", self.file), &[("content-type", "application/json")], body).await.0.as_u16()
    }
    /// The next message of this kind.
    async fn next(&mut self, kind: &str) -> Value {
        loop {
            while let Some((one, rest)) = self.left.split_once("\n\n").map(|(a, b)| (a.to_owned(), b.to_owned())) {
                self.left = rest;
                if one.contains(&format!("event: {kind}")) {
                    let data = one.lines().find_map(|l| l.strip_prefix("data:")).unwrap_or_default().trim().to_owned();
                    return serde_json::from_str(&data).unwrap_or(Value::Null);
                }
            }
            let more = tokio::time::timeout(Duration::from_secs(8), self.stream.next()).await.unwrap_or_else(|_| panic!("nothing of kind “{kind}”")).expect("stream closed").unwrap();
            self.left += std::str::from_utf8(&more).unwrap();
        }
    }
    async fn saved(&mut self, rev: i64) {
        while self.next("status").await["saved"].as_i64().unwrap() < rev {}
    }
}
async fn text(c: &Client, f: &Value) -> String {
    String::from_utf8(c.get(&format!("/api/files/{}", id(f))).await.2).unwrap()
}

#[tokio::test]
async fn two_people_write_at_once() {
    let c = Client::new().await;
    let (max, zoe) = (c.guest("Max").await, c.guest("Zoé").await);
    let f = c.put("a.txt", None, "hi\r\nfour".as_bytes()).await;
    c.share(&f, &max, true).await;
    c.share(&f, &zoe, false).await;
    let url = format!("/api/files/{}/edit", id(&f));
    assert_eq!(zoe.post(&url, json!({})).await.0, 403, "read only");
    let (mut a, mut b) = (Page::open(&c, &f).await, Page::open(&max, &f).await);
    assert_eq!((a.text.as_str(), a.session == b.session), ("hi\nfour", true));
    assert_eq!(b.next("status").await["people"], json!(["Lou"]));
    // Both start from the same text, without having seen the other.
    assert_eq!(a.write(0, 1, json!([2, "👋", 5])).await, 204);
    assert_eq!(b.write(0, 1, json!([3, -4, "three"])).await, 204);
    assert_eq!(b.write(0, 1, json!([3, -4, "three"])).await, 204, "sent twice, counted once");
    let (x, y) = (a.next("change").await, a.next("change").await);
    assert_eq!((&x["mine"], &y["mine"], &y["op"]), (&json!(true), &json!(false), &json!([5, -4, "three"])));
    assert_eq!(b.next("change").await["mine"], false);
    a.saved(2).await;
    assert_eq!(text(&c, &f).await, "hi👋\r\nthree");
    let now = c.sees(&f).await.unwrap();
    assert_eq!(now["versions"], 1);
    // Carrying on with the same work does not add a version.
    assert_eq!(a.write(2, 2, json!([10, "!"])).await, 204);
    a.saved(3).await;
    assert_eq!((text(&c, &f).await.as_str(), c.sees(&f).await.unwrap()["versions"].as_i64(), c.on_disk()), ("hi👋\r\nthree!", Some(1), 2));

    // The file is replaced by other means: both changes stay.
    c.send("PUT", &format!("/api/files?name=x&replace={}", id(&f)), &[], "café\r\nhi👋\r\nthree!").await;
    assert_eq!(a.write(3, 3, json!([11, "?"])).await, 204);
    a.saved(5).await;
    assert_eq!(text(&c, &f).await, "café\r\nhi👋\r\nthree!?");

    for (bad, code) in [(json!([1]), 400), (json!([-99]), 400), (json!([9_000_000_000i64]), 400)] {
        assert_eq!(a.write(5, 4, bad).await, code);
    }
    assert_eq!(a.write(99, 5, json!([1])).await, 400);
    let who = max.me().await;
    c.send("DELETE", &format!("/api/items/{}/sharing/{who}", id(&f)), &[], "").await;
    assert_eq!(b.write(5, 9, json!(["thief", 17])).await, 404, "no more share, no more writing");
    assert_eq!(a.write(5, 6, json!([17, "."])).await, 204);
    b.next("gone").await;
    a.saved(6).await;
    assert_eq!(attic::files::verify(&c.state.db(), &c.dir).unwrap().problems.len(), 0);
}

#[tokio::test]
async fn closing_loses_nothing() {
    let c = Client::new().await;
    let f = c.put("empty.md", None, b"").await;
    let a = Page::open(&c, &f).await;
    a.write(0, 1, json!(["hello"])).await;
    attic::editor::save_all(&c.state).await;
    assert_eq!(text(&c, &f).await, "hello");
    a.write(1, 2, json!([7, " !"])).await;
    c.act(json!({"action": "trash", "ids": [id(&f)]})).await;
    attic::editor::save_all(&c.state).await;
    assert_eq!(c.all().await.len(), 1, "a deleted file does not come back");
    let photo = c.put("x.txt", None, b"a\0b").await;
    assert_eq!(c.post(&format!("/api/files/{}/edit", id(&photo)), json!({})).await.0, 415);
}

#[tokio::test]
async fn photos_tell_their_date() {
    let c = Client::new().await;
    let mut m = b"....ftypmvhd\0\0\0\0".to_vec();
    m.extend((1_600_000_000u32 + 2_082_844_800).to_be_bytes());
    let film = c.put("film.mp4", None, Box::leak(m.into_boxed_slice())).await;
    let none = c.put("b.jpg", None, b"not a photo").await;
    attic::photos::tick(&c.state).unwrap();
    assert_eq!(c.sees(&film).await.unwrap()["taken"], 1_600_000_000_000i64);
    assert!(c.sees(&none).await.unwrap()["taken"].is_null());
}
