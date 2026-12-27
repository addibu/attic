//! WebDAV and app passwords.
mod common;
use base64::{Engine, prelude::BASE64_STANDARD};
use common::{Client, id};
use serde_json::{Value, json};

struct Disk<'a>(&'a Client, String);
impl<'a> Disk<'a> {
    async fn of(c: &'a Client, name: &str) -> Self {
        let p: Value = serde_json::from_slice(&c.post("/api/passwords", json!({"name": "Finder"})).await.2).unwrap();
        Disk(c, format!("Basic {}", BASE64_STANDARD.encode(format!("{name}:{}", p["password"].as_str().unwrap()))))
    }
    async fn ask(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &'static str) -> (u16, axum::http::HeaderMap, String) {
        let mut all = vec![("authorization", self.1.as_str())];
        all.extend(headers);
        let nobody = self.0.with(String::new());
        let (s, h, b) = nobody.send(method, path, &all, body).await;
        (s.as_u16(), h, String::from_utf8(b).unwrap())
    }
    async fn does(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &'static str) -> u16 {
        self.ask(method, path, headers, body).await.0
    }
}

#[tokio::test]
async fn an_app_password_opens_files_and_nothing_else() {
    let c = Client::new().await;
    let d = Disk::of(&c, "Lou").await;
    assert_eq!(d.does("GET", "/api/items", &[], "").await, 200);
    for closed in ["/api/users", "/api/passwords", "/api/sessions", "/api/extensions", "/api/invites", "/api/sharing", "/api/activity"] {
        assert_eq!(d.does("GET", closed, &[], "").await, 401, "{closed}");
    }
    let (s, h, _) = c.with(String::new()).send("PROPFIND", "/dav/", &[], "").await;
    assert_eq!((s.as_u16(), h["www-authenticate"].to_str().unwrap().starts_with("Basic")), (401, true));
    // Neither the real password, nor the cookie, nor someone else's.
    let real = format!("Basic {}", BASE64_STANDARD.encode("Lou:a good secret"));
    assert_eq!(c.with(String::new()).send("PROPFIND", "/dav/", &[("authorization", &real)], "").await.0, 401);
    assert_eq!(c.send("PROPFIND", "/dav/", &[], "").await.0, 401);
    c.guest("Max").await;
    let secret = String::from_utf8(BASE64_STANDARD.decode(&d.1[6..]).unwrap()).unwrap().replace("Lou:", "Max:");
    assert_eq!(c.with(String::new()).send("PROPFIND", "/dav/", &[("authorization", &format!("Basic {}", BASE64_STANDARD.encode(secret)))], "").await.0, 401);

    let list: Value = serde_json::from_slice(&c.get("/api/passwords").await.2).unwrap();
    assert!(list[0]["seen"].is_i64() && list[0]["password"].is_null(), "shown only once");
    assert_eq!(c.send("DELETE", &format!("/api/passwords/{}", id(&list[0])), &[], "").await.0, 204);
    assert_eq!(d.does("PROPFIND", "/dav/", &[], "").await, 401, "removed");
}

#[tokio::test]
async fn files_come_and_go() {
    let c = Client::new().await;
    let d = Disk::of(&c, "Lou").await;
    assert_eq!(d.does("OPTIONS", "/dav/", &[], "").await, 200);
    assert_eq!(d.does("MKCOL", "/dav/Caf%C3%A9", &[], "").await, 201);
    assert_eq!(d.does("MKCOL", "/dav/Caf%C3%A9", &[], "").await, 405);
    assert_eq!(d.does("MKCOL", "/dav/nothing/x", &[], "").await, 409);
    // macOS writes "é" as two characters.
    assert_eq!(d.does("PUT", "/dav/Cafe%CC%81/a%20%26%20b.txt", &[("x-oc-mtime", "1600000000")], "hi").await, 201);
    let (s, h, body) = d.ask("GET", "/dav/Caf%C3%A9/a%20%26%20b.txt", &[], "").await;
    assert_eq!((s, body.as_str(), h["last-modified"].to_str().unwrap()), (200, "hi", "Sun, 13 Sep 2020 12:26:40 GMT"));
    let tag = h["etag"].to_str().unwrap().to_owned();
    assert_eq!(d.does("GET", "/dav/Caf%C3%A9/a%20%26%20b.txt", &[("if-none-match", &tag)], "").await, 304);
    assert_eq!(d.ask("GET", "/dav/Caf%C3%A9/a%20%26%20b.txt", &[("range", "bytes=1-1"), ("if-range", &tag)], "").await.2, "i");
    assert_eq!(d.does("PUT", "/dav/Caf%C3%A9/a%20%26%20b.txt", &[("if-none-match", "*")], "x").await, 412);
    assert_eq!(d.does("PUT", "/dav/Caf%C3%A9/a%20%26%20b.txt", &[("if-match", "\"other\"")], "x").await, 412);
    assert_eq!(d.does("PUT", "/dav/Caf%C3%A9/a%20%26%20b.txt", &[("if-match", &tag)], "four").await, 204);
    let (s, _, xml) = d.ask("PROPFIND", "/dav/Caf%C3%A9/", &[("depth", "1")], "").await;
    assert_eq!(s, 207);
    assert!(xml.contains("<D:href>/dav/Caf%C3%A9/a%20%26%20b.txt</D:href>") && xml.contains("a &amp; b.txt") && xml.contains("<D:getcontentlength>4<"), "{xml}");
    assert_eq!(d.does("PROPFIND", "/dav/", &[("depth", "infinity")], "").await, 403);
    assert_eq!(d.does("PROPFIND", "/dav/absent", &[], "").await, 404);
    let f = c.all().await.into_iter().find(|i| i["folder"] == false).unwrap();
    assert_eq!((f["versions"].as_i64(), f["name"].as_str()), (Some(1), Some("a & b.txt")));

    // Saving next to it then renaming over it, as much software does: same file, one more version.
    d.does("PUT", "/dav/Caf%C3%A9/tmp1", &[], "three").await;
    let to = ("destination", "http://localhost:8420/dav/Caf%C3%A9/a%20%26%20b.txt");
    assert_eq!(d.does("MOVE", "/dav/Caf%C3%A9/tmp1", &[to, ("overwrite", "F")], "").await, 412);
    assert_eq!(d.does("MOVE", "/dav/Caf%C3%A9/tmp1", &[to], "").await, 204);
    let same = c.sees(&f).await.unwrap();
    assert_eq!((same["versions"].as_i64(), c.all().await.len()), (Some(2), 2));
    assert_eq!(d.ask("GET", "/dav/Caf%C3%A9/a%20%26%20b.txt", &[], "").await.2, "three");

    assert_eq!(d.does("MOVE", "/dav/Caf%C3%A9/a%20%26%20b.txt", &[("destination", "/dav/c.txt")], "").await, 201);
    assert_eq!(d.does("COPY", "/dav/c.txt", &[("destination", "/dav/Caf%C3%A9/d.txt")], "").await, 201);
    assert_eq!(d.ask("GET", "/dav/Caf%C3%A9/d.txt", &[], "").await.2, "three");
    assert_eq!(d.does("MOVE", "/dav/Caf%C3%A9", &[("destination", "/dav/Caf%C3%A9/inside")], "").await, 400);
    assert_eq!(d.does("DELETE", "/dav/Caf%C3%A9", &[], "").await, 204);
    assert!(c.all().await.iter().any(|i| i["name"] == "Café" && !i["trashedAt"].is_null()), "in the trash, not destroyed");
    assert_eq!(d.does("PROPPATCH", "/dav/c.txt", &[], "<p:propertyupdate xmlns:p='DAV:'><p:set><p:prop><p:getlastmodified>Sun, 13 Sep 2020 12:26:40 GMT</p:getlastmodified></p:prop></p:set></p:propertyupdate>").await, 207);
    assert_eq!(c.sees(&f).await.unwrap()["modified"], 1_600_000_000_000i64);
    for bad in ["/dav/../x", "/dav/%2e%2e/x", "/dav/a%2fb"] {
        assert!(d.does("PUT", bad, &[], "x").await >= 400, "{bad}");
    }
    assert_eq!(attic::files::verify(&c.state.db(), &c.dir).unwrap().problems.len(), 0);
}

#[tokio::test]
async fn an_empty_first_draft_is_not_a_version() {
    let c = Client::new().await;
    let d = Disk::of(&c, "Lou").await;
    d.does("PUT", "/dav/a.txt", &[], "").await;
    d.does("PUT", "/dav/a.txt", &[], "hi").await;
    assert_eq!((c.all().await[0]["versions"].as_i64(), c.on_disk()), (Some(0), 1));
    // The Finder's hidden files are given back to it, without mixing with the others.
    assert_eq!(d.does("PUT", "/dav/._a.txt", &[], "xx").await, 201);
    assert_eq!(d.ask("GET", "/dav/._a.txt", &[], "").await.2, "xx");
    assert_eq!(d.does("PROPFIND", "/dav/._a.txt", &[], "").await, 207);
    assert_eq!(c.all().await.len(), 1);
}

#[tokio::test]
async fn locks_keep_others_out() {
    let c = Client::new().await;
    let d = Disk::of(&c, "Lou").await;
    let (s, h, _) = d.ask("LOCK", "/dav/a.txt", &[("depth", "0")], "<lockinfo/>").await;
    assert_eq!(s, 201);
    let token = h["lock-token"].to_str().unwrap().to_owned();
    let held = format!("({token})");
    assert_eq!(d.does("PUT", "/dav/a.txt", &[], "x").await, 423);
    assert_eq!(d.does("DELETE", "/dav/a.txt", &[], "").await, 423);
    assert_eq!(d.does("LOCK", "/dav/a.txt", &[], "<lockinfo/>").await, 423);
    assert_eq!(d.does("PUT", "/dav/a.txt", &[("if", &held)], "x").await, 204);
    assert_eq!(d.does("LOCK", "/dav/a.txt", &[("if", &held)], "").await, 200, "extended");
    assert_eq!(d.does("UNLOCK", "/dav/a.txt", &[("lock-token", "<other>")], "").await, 409);
    assert_eq!(d.does("UNLOCK", "/dav/a.txt", &[("lock-token", &token)], "").await, 204);
    assert_eq!(d.does("PUT", "/dav/a.txt", &[], "y").await, 204);
}

#[tokio::test]
async fn shares_keep_their_rights() {
    let c = Client::new().await;
    let max = c.guest("Max").await;
    let (read, edit, secret) = (c.folder("Read", None).await, c.folder("Édit", None).await, c.folder("Secret", None).await);
    c.put("a.txt", Some(id(&read)), b"a").await;
    c.put("s.txt", Some(id(&secret)), b"s").await;
    c.share(&read, &max, false).await;
    c.share(&edit, &max, true).await;
    let d = Disk::of(&max, "Max").await;
    let xml = d.ask("PROPFIND", "/dav/", &[("depth", "1")], "").await.2;
    assert!(xml.contains("Shared with me") && !xml.contains("Secret"));
    let base = "/dav/Shared%20with%20me";
    assert_eq!(d.ask("GET", &format!("{base}/Read/a.txt"), &[], "").await.2, "a");
    for (m, p) in [("PUT", "Read/a.txt"), ("PUT", "Read/b.txt"), ("DELETE", "Read/a.txt"), ("MKCOL", "Read/x"), ("PUT", "x.txt"), ("MKCOL", "x"), ("DELETE", "Read"), ("DELETE", ""), ("PROPPATCH", "Read/a.txt"), ("LOCK", "Read/a.txt")] {
        assert_eq!(d.does(m, &format!("{base}/{p}"), &[], "").await, 403, "{m} {p}");
    }
    assert_eq!(d.does("GET", &format!("{base}/Secret/s.txt"), &[], "").await, 404);
    assert_eq!(d.does("PUT", &format!("{base}/%C3%89dit/b.txt"), &[], "b").await, 201);
    assert!(c.all().await.iter().any(|i| i["name"] == "b.txt" && i["owner"].is_null()), "belongs to Lou");
    // From one person to another: a copy, and the original in the trash.
    d.does("PUT", "/dav/mine.txt", &[], "m").await;
    assert_eq!(d.does("MOVE", "/dav/mine.txt", &[("destination", &format!("{base}/%C3%89dit/mine.txt"))], "").await, 201);
    assert!(c.all().await.iter().any(|i| i["name"] == "mine.txt"));
    assert_eq!(d.does("GET", "/dav/mine.txt", &[], "").await, 404);
    assert_eq!(d.does("MOVE", &format!("{base}/Read/a.txt"), &[("destination", "/dav/vol.txt")], "").await, 403);
    assert_eq!(d.does("COPY", &format!("{base}/Read/a.txt"), &[("destination", "/dav/copy.txt")], "").await, 201);
}
