//! Versions, accounts, sharing and public links: who sees what, and who can do what.
mod common;
use common::{Client, id};
use serde_json::{Value, json};

fn parse(b: &[u8]) -> Value {
    serde_json::from_slice(b).unwrap()
}
async fn replace(c: &Client, item: &Value, body: &'static str) -> (u16, Value) {
    let (s, _, b) = c.send("PUT", &format!("/api/files?name=x&replace={}", id(item)), &[], body).await;
    (s.as_u16(), parse(&b))
}
async fn text(c: &Client, url: &str) -> String {
    String::from_utf8(c.get(url).await.2).unwrap()
}

#[tokio::test]
async fn replacing_keeps_the_old_content_as_a_version() {
    let c = Client::new().await;
    let f = c.put("a.txt", None, b"hi").await;
    c.act(json!({"action": "star", "ids": [id(&f)], "starred": true})).await;
    let (_, new) = replace(&c, &f, "four").await;
    assert_eq!((new["id"].as_str(), new["name"].as_str(), new["starred"].as_bool(), new["versions"].as_i64()), (f["id"].as_str(), Some("a.txt"), Some(true), Some(1)));
    assert_ne!(new["content"], f["content"], "thumbnails kept by the browser must be renewed");
    assert_eq!(replace(&c, &f, "four").await.1["versions"], 1, "same content: no extra version");
    assert_eq!(c.on_disk(), 2);

    let url = format!("/api/files/{}", id(&f));
    let history = parse(&c.get(&format!("{url}/versions")).await.2);
    assert_eq!((history["author"].as_str(), history["versions"][0]["author"].as_str()), (Some("Lou"), Some("Lou")));
    let old = format!("{url}/versions/{}", id(&history["versions"][0]));
    assert_eq!((text(&c, &url).await, text(&c, &old).await), ("four".into(), "hi".into()));
    assert_eq!(c.post(&old, json!({})).await.0, 200);
    assert_eq!(text(&c, &url).await, "hi", "restored");
    assert_eq!(c.sees(&f).await.unwrap()["versions"], 1, "today's version took its place");
    assert_eq!(c.get(&old).await.0, 404);

    // A version can only be read with the file it belongs to.
    let other = c.put("b.txt", None, b"b").await;
    let v = parse(&c.get(&format!("{url}/versions")).await.2)["versions"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(c.get(&format!("/api/files/{}/versions/{v}", id(&other))).await.0, 404);
    assert_eq!(attic::files::verify(&c.state.db(), &c.dir).unwrap().checked, 3);
    assert_eq!(c.send("DELETE", &format!("{url}/versions/{v}"), &[], "").await.0, 204);
    assert_eq!(c.on_disk(), 2);
    replace(&c, &f, "three").await;
    c.act(json!({"action": "trash", "ids": [id(&f)]})).await;
    // Replacing a file deleted meanwhile creates a new one, with the requested name.
    assert_eq!(replace(&c, &f, "quatre").await.1["name"], "x");
    c.act(json!({"action": "destroy", "ids": [id(&f)]})).await;
    assert_eq!(c.on_disk(), 2, "the history goes with the file");
}

#[tokio::test]
async fn oldest_versions_make_room() {
    let c = Client::new().await;
    let f = c.put("a", None, b"0").await;
    for n in 0..attic::versions::KEPT + 3 {
        let body = Box::leak(format!("version {n}").into_boxed_str());
        assert_eq!(replace(&c, &f, body).await.0, 200);
    }
    assert_eq!(c.sees(&f).await.unwrap()["versions"], attic::versions::KEPT);
    assert_eq!(c.on_disk() as i64, attic::versions::KEPT + 1);
}

#[tokio::test]
async fn invitations_work_once_and_accounts_are_managed_by_the_first() {
    let c = Client::new().await;
    assert_eq!(parse(&c.get("/api/session").await.2)["admin"], true);
    let invite = parse(&c.post("/api/invites", json!({})).await.2);
    let join = |name: &str, token: &Value| json!({"name": name, "password": "one more secret", "invite": token});
    let mut visitor = Client::empty();
    visitor.app = c.app.clone();
    assert_eq!(visitor.post("/api/signup", join("Max", &json!("wrong"))).await.0, 404);
    assert_eq!(visitor.post("/api/signup", join("lou", &invite["token"])).await.0, 409, "name already taken, invitation kept");
    assert_eq!(visitor.post("/api/invites/check", json!({"token": invite["token"]})).await.0, 204);
    assert_eq!(visitor.post("/api/signup", join("Max", &invite["token"])).await.0, 200);
    assert_eq!(visitor.post("/api/signup", join("Zoé", &invite["token"])).await.0, 404, "only once");

    let late = parse(&c.post("/api/invites", json!({})).await.2);
    c.state.db().execute("UPDATE invites SET expires = 1", []).unwrap();
    assert_eq!(visitor.post("/api/signup", join("Zoé", &late["token"])).await.0, 404, "expired");
    let cancelled = parse(&c.post("/api/invites", json!({})).await.2);
    assert_eq!(parse(&c.get("/api/invites").await.2).as_array().unwrap().len(), 1);
    assert_eq!(c.send("DELETE", &format!("/api/invites/{}", id(&cancelled)), &[], "").await.0, 204);
    assert_eq!(visitor.post("/api/signup", join("Zoé", &cancelled["token"])).await.0, 404, "cancelled");

    let ana = c.guest("Ana").await;
    for (m, u) in [("GET", "/api/invites"), ("POST", "/api/invites"), ("DELETE", "/api/invites/x"), ("DELETE", &*format!("/api/users/{}", c.me().await))] {
        assert_eq!(ana.send(m, u, &[], "").await.0, 403, "{m} {u}");
    }
    assert_eq!(c.send("DELETE", &format!("/api/users/{}", c.me().await), &[], "").await.0, 409, "not oneself");
}

#[tokio::test]
async fn removing_an_account_removes_its_files_only() {
    let c = Client::new().await;
    let max = c.guest("Max").await;
    let mine = c.folder("Common", None).await;
    c.share(&mine, &max, true).await;
    let left = max.put("frommax", Some(id(&mine)), b"m").await;
    let his = max.folder("A", None).await;
    let f = max.put("b", Some(id(&his)), b"b").await;
    replace(&max, &f, "bb").await;
    max.act(json!({"action": "trash", "ids": [id(&f)]})).await;
    assert_eq!(c.send("DELETE", &format!("/api/users/{}", max.me().await), &[], "").await.0, 204);
    assert_eq!(max.get("/api/items").await.0, 401);
    assert_eq!((c.all().await.len(), c.on_disk()), (2, 1));
    assert_eq!(text(&c, &format!("/api/files/{}", id(&left))).await, "m", "added to Lou's folder: stays Lou's");
}

#[tokio::test]
async fn strangers_reach_nothing() {
    let c = Client::new().await;
    let max = c.guest("Max").await;
    let d = c.folder("D", None).await;
    let f = c.put("f.txt", Some(id(&d)), b"secret").await;
    replace(&c, &f, "secret 2").await;
    let v = parse(&c.get(&format!("/api/files/{}/versions", id(&f))).await.2)["versions"][0]["id"].as_str().unwrap().to_owned();
    let link = parse(&c.post(&format!("/api/items/{}/links", id(&f)), json!({"expires": attic::now() + 60_000})).await.2);
    assert!(max.all().await.is_empty());
    let (fi, di, me) = (id(&f), id(&d), max.me().await);
    let j = [("content-type", "application/json")];
    for (m, u, b) in [
        ("GET", format!("/api/files/{fi}"), "".into()),
        ("GET", format!("/api/files/{fi}/thumbnail"), "".into()),
        ("GET", format!("/api/files/{fi}/versions"), "".into()),
        ("GET", format!("/api/files/{fi}/versions/{v}"), "".into()),
        ("POST", format!("/api/files/{fi}/versions/{v}"), "".into()),
        ("DELETE", format!("/api/files/{fi}/versions/{v}"), "".into()),
        ("GET", format!("/api/items/{di}/sharing"), "".into()),
        ("PUT", format!("/api/items/{di}/sharing/{me}"), json!({"edit": true})),
        ("POST", format!("/api/items/{di}/links"), json!({"expires": attic::now() + 1000})),
        ("POST", "/api/folders".into(), json!({"name": "x", "parentId": di})),
        ("PUT", format!("/api/files?name=x&parentId={di}"), "".into()),
        ("POST", "/api/copies".into(), json!({"ids": [fi], "parentId": null})),
        ("POST", "/api/items".into(), json!({"action": "rename", "id": fi, "name": "x"})),
        ("POST", "/api/items".into(), json!({"action": "star", "ids": [fi], "starred": true})),
        ("POST", "/api/items".into(), json!({"action": "trash", "ids": [fi]})),
        ("POST", "/api/items".into(), json!({"action": "restore", "ids": [fi]})),
        ("POST", "/api/items".into(), json!({"action": "move", "ids": [fi], "parentId": null})),
    ] {
        assert_eq!(max.send(m, &u, &j, b.to_string()).await.0, 404, "{m} {u} {b}");
    }
    // Deleting what does not exist (for this person) does nothing.
    max.act(json!({"action": "destroy", "ids": [fi]})).await;
    max.send("DELETE", &format!("/api/links/{}", link["token"].as_str().unwrap()), &[], "").await;
    max.send("DELETE", &format!("/api/items/{fi}/sharing/me"), &[], "").await;
    let s = max.send("POST", "/api/archive", &[("content-type", "application/x-www-form-urlencoded")], format!("ids={fi}")).await;
    assert_eq!(s.0, 404);
    // Replacing a file one cannot see: arrives in one's own files, without touching the other.
    assert!(replace(&max, &f, "rogue").await.1["owner"].is_null());
    assert_eq!(text(&c, &format!("/api/files/{fi}")).await, "secret 2");
    assert_eq!(parse(&c.get(&format!("/api/items/{fi}/sharing")).await.2)["links"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn reading_and_editing_a_shared_folder() {
    let c = Client::new().await;
    let (max, ana) = (c.guest("Max").await, c.guest("Ana").await);
    let private = c.folder("Private", None).await;
    let d = c.folder("Holidays", Some(id(&private))).await;
    let f = c.put("a.txt", Some(id(&d)), b"a").await;
    c.share(&d, &max, false).await;
    c.share(&d, &ana, true).await;

    let seen = max.sees(&d).await.unwrap();
    assert_eq!((seen["parentId"].is_null(), seen["owner"].as_str(), seen["role"].as_str(), seen["movable"].as_bool()), (true, Some("Lou"), Some("read"), Some(false)));
    assert_eq!(max.all().await.len(), 2, "neither the parent folder nor anything else");
    assert_eq!(text(&max, &format!("/api/files/{}", id(&f))).await, "a");
    // Read-only.
    assert_eq!(replace(&max, &f, "x").await.1["owner"], Value::Null, "arrives in Max's files");
    assert_eq!(max.send("PUT", &format!("/api/files?name=x&parentId={}", id(&d)), &[], "x").await.0, 403);
    for action in [json!({"action": "trash", "ids": [id(&f)]}), json!({"action": "rename", "id": id(&f), "name": "x"}), json!({"action": "move", "ids": [id(&f)], "parentId": null})] {
        assert_eq!(max.act(action).await.0, 403);
    }
    assert_eq!(max.get(&format!("/api/files/{}/versions", id(&f))).await.0, 403, "the history may contain what was removed");
    // One person's favourites are not the other's.
    assert_eq!(max.act(json!({"action": "star", "ids": [id(&f)], "starred": true})).await.0, 200);
    assert_eq!((max.sees(&f).await.unwrap()["starred"].as_bool(), c.sees(&f).await.unwrap()["starred"].as_bool()), (Some(true), Some(false)));

    // Editing: what Ana adds belongs to Lou.
    let new = ana.put("b.txt", Some(id(&d)), b"b").await;
    assert_eq!((c.sees(&new).await.unwrap()["owner"].is_null(), new["owner"].as_str()), (true, Some("Lou")));
    assert_eq!(replace(&ana, &f, "aa").await.0, 200);
    let history = parse(&c.get(&format!("/api/files/{}/versions", id(&f))).await.2);
    assert_eq!((history["author"].as_str(), history["versions"][0]["author"].as_str()), (Some("Ana"), Some("Lou")));
    assert_eq!(ana.act(json!({"action": "trash", "ids": [id(&f)]})).await.0, 200);
    assert!(!c.sees(&f).await.unwrap()["trashedAt"].is_null(), "in Lou's trash");
    assert!(ana.sees(&f).await.is_none() && max.get(&format!("/api/files/{}", id(&f))).await.0 == 404);
    assert_eq!(ana.act(json!({"action": "destroy", "ids": [id(&f)]})).await.0, 403, "only Lou deletes");
    assert_eq!(ana.act(json!({"action": "restore", "ids": [id(&f)]})).await.0, 200, "Ana can undo");
    // The shared folder itself is not hers.
    for action in [json!({"action": "trash", "ids": [id(&d)]}), json!({"action": "rename", "id": id(&d), "name": "x"})] {
        assert_eq!(ana.act(action).await.0, 403);
    }
    assert_eq!(ana.get(&format!("/api/items/{}/sharing", id(&d))).await.0, 403, "nor to be shared again");
    // From one space to another: a copy, never a transfer.
    assert_eq!(ana.act(json!({"action": "move", "ids": [id(&f)], "parentId": null})).await.0, 409);
    let copies = parse(&ana.post("/api/copies", json!({"ids": [id(&d)], "parentId": null})).await.2);
    assert_eq!((copies[0]["name"].as_str(), copies[0]["owner"].is_null()), (Some("Holidays"), true));
    assert_eq!(ana.all().await.len(), 6);
    assert_eq!(attic::files::verify(&c.state.db(), &c.dir).unwrap().problems.len(), 0);

    // The folder deleted by Lou disappears; restored, it comes back; removed, nothing is left.
    c.act(json!({"action": "trash", "ids": [id(&private)]})).await;
    assert!(max.sees(&d).await.is_none() && max.get(&format!("/api/files/{}", id(&new))).await.0 == 404);
    c.act(json!({"action": "restore", "ids": [id(&private)]})).await;
    assert!(max.sees(&d).await.is_some());
    assert_eq!(max.send("DELETE", &format!("/api/items/{}/sharing/me", id(&d)), &[], "").await.0, 204);
    assert!(max.sees(&d).await.is_none() && ana.sees(&d).await.is_some());
    c.send("DELETE", &format!("/api/items/{}/sharing/{}", id(&d), ana.me().await), &[], "").await;
    assert_eq!(ana.get(&format!("/api/files/{}", id(&new))).await.0, 404);
}

#[tokio::test]
async fn nested_shares_give_the_widest_right_once() {
    let c = Client::new().await;
    let max = c.guest("Max").await;
    let a = c.folder("A", None).await;
    let b = c.folder("B", Some(id(&a))).await;
    let f = c.put("f", Some(id(&b)), b"f").await;
    c.share(&a, &max, false).await;
    c.share(&b, &max, true).await;
    let all = max.all().await;
    assert_eq!(all.len(), 3, "{all:?}");
    let b2 = max.sees(&b).await.unwrap();
    assert_eq!((b2["role"].as_str(), b2["movable"].as_bool(), &b2["parentId"]), (Some("edit"), Some(false), &a["id"]));
    assert_eq!(max.sees(&f).await.unwrap()["movable"], true);
    // The list and direct access must always say the same thing.
    for i in all {
        let (_, r) = max.act(json!({"action": "star", "ids": [id(&i)], "starred": false})).await;
        assert_eq!(r[0], i);
    }
}

#[tokio::test]
async fn public_links() {
    let c = Client::new().await;
    let d = c.folder("Photos", None).await;
    let f = c.put("a.txt", Some(id(&d)), b"a").await;
    let hidden = c.put("b.txt", Some(id(&d)), b"b").await;
    let outside = c.put("résumé.txt".replace('é', "%C3%A9").as_str(), None, b"p").await;
    c.act(json!({"action": "trash", "ids": [id(&hidden)]})).await;
    let make = async |body: Value| c.post(&format!("/api/items/{}/links", id(&d)), body).await;
    let soon = attic::now() + 60_000;
    assert_eq!(make(json!({"expires": 5})).await.0, 400);
    assert_eq!(make(json!({"expires": soon, "password": "short"})).await.0, 400);
    let token = parse(&make(json!({"expires": soon})).await.2)["token"].as_str().unwrap().to_owned();
    let mut visitor = Client::empty();
    visitor.app = c.app.clone();
    let url = format!("/api/public/{token}");

    let seen = parse(&visitor.get(&url).await.2);
    assert_eq!((seen["owner"].as_str(), seen["items"].as_array().unwrap().len()), (Some("Lou"), 2));
    assert_eq!(text(&visitor, &format!("{url}/files/{}", id(&f))).await, "a");
    for x in [&hidden, &outside] {
        assert_eq!(visitor.get(&format!("{url}/files/{}", id(x))).await.0, 404);
        let form = [("content-type", "application/x-www-form-urlencoded")];
        assert_eq!(visitor.send("POST", &format!("{url}/archive"), &form, format!("ids={}", id(x))).await.0, 404);
    }
    assert_eq!(visitor.get(&format!("/api/files/{}", id(&f))).await.0, 401, "the link opens nothing else");

    // Trash, past date, removal: the link closes.
    c.act(json!({"action": "trash", "ids": [id(&d)]})).await;
    assert_eq!(visitor.get(&url).await.0, 404);
    c.act(json!({"action": "restore", "ids": [id(&d)]})).await;
    assert_eq!(visitor.get(&url).await.0, 200);
    c.state.db().execute("UPDATE links SET expires = 1", []).unwrap();
    assert_eq!(visitor.get(&format!("{url}/files/{}", id(&f))).await.0, 404);

    let token = parse(&make(json!({"expires": soon, "password": "long password"})).await.2)["token"].as_str().unwrap().to_owned();
    let url = format!("/api/public/{token}");
    for u in [url.clone(), format!("{url}/files/{}", id(&f)), format!("{url}/files/{}/thumbnail", id(&f))] {
        assert_eq!(visitor.get(&u).await.0, 401, "{u}");
    }
    assert_eq!(visitor.post(&url, json!({"password": "wrong"})).await.0, 403);
    let (s, h, _) = visitor.post(&url, json!({"password": "long password"})).await;
    let cookie = h["set-cookie"].to_str().unwrap();
    assert!(s == 204 && cookie.contains(&format!("Path={url};")) && cookie.contains("HttpOnly"));
    visitor.cookie = cookie.split(';').next().unwrap().into();
    assert_eq!(visitor.get(&url).await.0, 200);
    for _ in 0..10 {
        visitor.post(&url, json!({"password": "wrong"})).await;
    }
    assert_eq!(visitor.post(&url, json!({"password": "long password"})).await.0, 429);
    assert_eq!(c.post("/api/login", json!({"name": "Lou", "password": "a good secret"})).await.0, 200, "hammering a link does not block accounts");
    assert_eq!(c.send("DELETE", &format!("/api/links/{token}"), &[], "").await.0, 204);
    assert_eq!(visitor.get(&url).await.0, 404);
}

#[tokio::test]
async fn the_dashboard_shows_only_what_is_mine() {
    let lou = Client::new().await;
    let max = lou.guest("Max").await;
    let get = async |c: &Client, url: &str| -> Value { serde_json::from_slice(&c.get(url).await.2).unwrap() };
    let d = lou.folder("Holidays", None).await;
    lou.put("a.txt", Some(id(&d)), b"12345").await;
    lou.share(&d, &max, true).await;
    let expires = attic::now() + 86_400_000;
    assert_eq!(lou.post(&format!("/api/items/{}/links", id(&d)), json!({"expires": expires, "password": "sesame open"})).await.0, 200);

    // Everything I share, and nothing of what others share.
    let mine = get(&lou, "/api/sharing").await;
    assert_eq!((&mine["people"][0]["name"], &mine["people"][0]["edit"]), (&json!("Max"), &json!(true)));
    assert_eq!((&mine["links"][0]["item"], &mine["links"][0]["locked"]), (&d["id"], &json!(true)));
    assert_eq!(get(&max, "/api/sharing").await, json!({"people": [], "links": []}));
    lou.act(json!({"action": "trash", "ids": [id(&d)]})).await;
    assert_eq!(get(&lou, "/api/sharing").await, json!({"people": [], "links": []}), "in the trash, nobody has access any more");

    // Everyone's space and the location of the data: only for the person who manages Attic.
    let users = get(&lou, "/api/users").await;
    assert_eq!(users.as_array().unwrap().iter().find(|u| u["name"] == "Lou").unwrap()["used"], 5);
    assert!(get(&max, "/api/users").await.as_array().unwrap().iter().all(|u| u.get("used").is_none()));
    assert!(get(&lou, "/api/about").await["data"].is_string() && get(&max, "/api/about").await["data"].is_null());

    // Signed-in devices.
    let (_, h, _) = lou.send("POST", "/api/login", &[("content-type", "application/json"), ("user-agent", "Phone")], json!({"name": "Lou", "password": "a good secret"}).to_string()).await;
    let phone = h["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_owned();
    let all = get(&lou, "/api/sessions").await;
    assert_eq!((all.as_array().unwrap().len(), &all[0]["current"], &all[1]["device"]), (2, &json!(true), &json!("Phone")));
    let url = format!("/api/sessions/{}", id(&all[1]));
    max.send("DELETE", &url, &[], "").await;
    assert_eq!(get(&lou, "/api/sessions").await.as_array().unwrap().len(), 2, "someone else's device");
    assert_eq!(lou.send("DELETE", &url, &[], "").await.0, 204);
    let stolen = max.with(phone);
    assert_eq!(stolen.get("/api/items").await.0, 401);
    let stranger = max.with(String::new());
    for url in ["/api/sharing", "/api/sessions", "/api/about"] {
        assert_eq!(stranger.get(url).await.0, 401, "{url}");
    }
}
