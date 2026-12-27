//! A disposable Attic and its users, for the tests.
#![allow(dead_code)]
use axum::{Router, body::{Body, to_bytes}, http::{HeaderMap, Request, StatusCode}};
use serde_json::{Value, json};
use std::path::PathBuf;
use tower::ServiceExt;

pub struct Client { pub app: Router, pub state: attic::State, pub dir: PathBuf, pub cookie: String,
    /// Deletes the folder at the end; false for people invited to the same Attic.
    host: bool }
impl Drop for Client {
    fn drop(&mut self) { if self.host { let _ = std::fs::remove_dir_all(&self.dir); } }
}
pub type Reply = (StatusCode, HeaderMap, Vec<u8>);

impl Client {
    pub fn empty() -> Self {
        let dir = std::env::temp_dir().join(format!("attic-test-{}", attic::random::<8>()));
        let state = attic::State::open(&dir, &dir.join("extensions")).unwrap();
        Client { app: attic::app(state.clone()), state, dir, cookie: String::new(), host: true }
    }
    pub async fn new() -> Self {
        let mut c = Self::empty();
        let (s, h, _) = c.post("/api/signup", json!({"name": "Lou", "password": "a good secret"})).await;
        assert_eq!(s, 200);
        let set = h["set-cookie"].to_str().unwrap();
        assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict"));
        c.cookie = set.split(';').next().unwrap().into();
        c
    }
    /// Another person, with their own account on the same Attic.
    pub async fn guest(&self, name: &str) -> Self {
        let invite: Value = serde_json::from_slice(&self.post("/api/invites", json!({})).await.2).unwrap();
        let mut c = Client { app: self.app.clone(), state: self.state.clone(), dir: self.dir.clone(), cookie: String::new(), host: false };
        let (s, h, _) = c.post("/api/signup", json!({"name": name, "password": "one more secret", "invite": invite["token"]})).await;
        assert_eq!(s, 200);
        c.cookie = h["set-cookie"].to_str().unwrap().split(';').next().unwrap().into();
        c
    }
    /// The same Attic, with another cookie.
    pub fn with(&self, cookie: String) -> Self {
        Client { app: self.app.clone(), state: self.state.clone(), dir: self.dir.clone(), cookie, host: false }
    }
    /// Id of the signed-in account.
    pub async fn me(&self) -> String {
        let all: Value = serde_json::from_slice(&self.get("/api/users").await.2).unwrap();
        id(all.as_array().unwrap().iter().find(|u| u["me"] == true).unwrap()).into()
    }
    pub async fn share(&self, item: &Value, with: &Client, edit: bool) {
        let url = format!("/api/items/{}/sharing/{}", id(item), with.me().await);
        assert_eq!(self.send("PUT", &url, &[("content-type", "application/json")], json!({"edit": edit}).to_string()).await.0, 204);
    }
    /// This item as this person sees it in their list.
    pub async fn sees(&self, item: &Value) -> Option<Value> {
        self.all().await.into_iter().find(|i| i["id"] == item["id"])
    }
    pub async fn send(&self, method: &str, uri: &str, headers: &[(&str, &str)], body: impl Into<Body>) -> Reply {
        let mut r = Request::builder().method(method).uri(uri).header("cookie", &self.cookie);
        for (k, v) in headers { r = r.header(*k, *v); }
        let res = self.app.clone().oneshot(r.body(body.into()).unwrap()).await.unwrap();
        let (p, b) = res.into_parts();
        (p.status, p.headers, to_bytes(b, usize::MAX).await.unwrap().to_vec())
    }
    pub async fn get(&self, uri: &str) -> Reply { self.send("GET", uri, &[], "").await }
    pub async fn post(&self, uri: &str, v: Value) -> Reply { self.send("POST", uri, &[("content-type", "application/json")], v.to_string()).await }
    pub async fn act(&self, v: Value) -> (StatusCode, Value) {
        let (s, _, b) = self.post("/api/items", v).await;
        (s, serde_json::from_slice(&b).unwrap())
    }
    pub async fn folder(&self, name: &str, parent: Option<&str>) -> Value {
        let (s, _, b) = self.post("/api/folders", json!({"name": name, "parentId": parent})).await;
        assert_eq!(s, 200);
        serde_json::from_slice(&b).unwrap()
    }
    pub async fn put(&self, name: &str, parent: Option<&str>, body: &'static [u8]) -> Value {
        let p = parent.map(|p| format!("&parentId={p}")).unwrap_or_default();
        let (s, _, b) = self.send("PUT", &format!("/api/files?name={name}&modified=1700000000000{p}"), &[], body).await;
        assert_eq!(s, 200, "{}", String::from_utf8_lossy(&b));
        serde_json::from_slice(&b).unwrap()
    }
    pub async fn all(&self) -> Vec<Value> {
        let v: Value = serde_json::from_slice(&self.get("/api/items").await.2).unwrap();
        v["items"].as_array().unwrap().clone()
    }
    pub fn on_disk(&self) -> usize {
        std::fs::read_dir(self.dir.join("files")).unwrap().map(|d| std::fs::read_dir(d.unwrap().path()).unwrap().count()).sum()
    }
}
pub fn id(v: &Value) -> &str { v["id"].as_str().unwrap() }
