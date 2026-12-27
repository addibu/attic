mod common;
use axum::{Router, body::Body, http::StatusCode};
use common::{Client, id};
use serde_json::{Value, json};
use std::io::Read;

#[tokio::test]
async fn account_and_sessions() {
    let mut c = Client::empty();
    for (m, u) in [("GET", "/api/items"), ("POST", "/api/items"), ("POST", "/api/folders"), ("PUT", "/api/files?name=a"), ("GET", "/api/files/x"), ("POST", "/api/archive")] {
        assert_eq!(c.send(m, u, &[("content-type", "application/json")], "{}").await.0, 401, "{m} {u}");
    }
    assert_eq!(c.post("/api/signup", json!({"name": "Lou", "password": "short"})).await.0, 400);
    c = Client::new().await;
    assert_eq!(c.post("/api/signup", json!({"name": "Intruder", "password": "another secret"})).await.0, 409);
    assert_eq!(c.post("/api/login", json!({"name": "lou", "password": "a good secret"})).await.0, 200);
    assert_eq!(c.post("/api/logout", json!({})).await.0, 204);
    assert_eq!(c.get("/api/items").await.0, 401, "the session must be closed on the server");
    for _ in 0..10 {
        assert_eq!(c.post("/api/login", json!({"name": "Lou", "password": "wrong"})).await.0, 401);
    }
    assert_eq!(c.post("/api/login", json!({"name": "Lou", "password": "a good secret"})).await.0, 429);
}

#[tokio::test]
async fn upload_download_and_range() {
    let c = Client::new().await;
    let f = c.put("caf%C3%A9.txt", None, b"goodday").await;
    assert_eq!((f["name"].as_str(), f["size"].as_i64(), f["modified"].as_i64()), (Some("café.txt"), Some(7), Some(1_700_000_000_000)));
    let url = format!("/api/files/{}", id(&f));
    let (s, h, b) = c.get(&url).await;
    assert_eq!((s, b.as_slice()), (StatusCode::OK, b"goodday".as_slice()));
    assert_eq!(h["content-disposition"], "inline; filename*=UTF-8''caf%C3%A9.txt");
    let (s, _, b) = c.send("GET", &url, &[("range", "bytes=3-")], "").await;
    assert_eq!((s, b.as_slice()), (StatusCode::PARTIAL_CONTENT, b"dday".as_slice()));
    assert_eq!(c.put("caf%C3%A9.txt", None, b"x").await["name"], "café (2).txt");
    assert_eq!(c.send("PUT", "/api/files?name=..%2Fx", &[], "x").await.0, 400);
    assert_eq!(c.send("PUT", "/api/files?name=x&parentId=unknown", &[], "x").await.0, 404);
}

#[tokio::test]
async fn hostile_files_cannot_run() {
    let c = Client::new().await;
    for name in ["a.html", "a.svg", "a.js"] {
        let f = c.put(name, None, b"<script>1</script>").await;
        let (_, h, _) = c.get(&format!("/api/files/{}", id(&f))).await;
        assert_ne!(h["content-type"], "text/html");
        assert!(h["content-security-policy"].to_str().unwrap().contains("sandbox"), "{name}");
        assert_eq!(h["x-content-type-options"], "nosniff");
    }
}

#[tokio::test]
async fn interrupted_upload_leaves_nothing() {
    let c = Client::new().await;
    let parts = [Ok(&b"debut"[..]), Err(std::io::Error::other("coupure"))];
    let r = c.send("PUT", "/api/files?name=film.mp4", &[], Body::from_stream(tokio_stream::iter(parts))).await;
    assert_eq!(r.0, 400);
    assert!(c.all().await.is_empty());
    assert_eq!(std::fs::read_dir(c.dir.join("uploads")).unwrap().count(), 0);
    assert_eq!(c.send("PUT", "/api/files?name=x", &[("content-length", "9000000000000000")], "x").await.0, 507);
}

#[tokio::test]
async fn move_rename_trash_restore_destroy() {
    let c = Client::new().await;
    let a = c.folder("A", None).await;
    let b = c.folder("B", Some(id(&a))).await;
    let f = c.put("n.txt", Some(id(&b)), b"n").await;
    let root = c.put("n.txt", None, b"root").await;

    assert_eq!(c.act(json!({"action": "move", "ids": [id(&a)], "parentId": id(&b)})).await.0, 400, "no loop");
    let (_, r) = c.act(json!({"action": "move", "ids": [id(&root)], "parentId": id(&b)})).await;
    assert_eq!(r[0]["name"], "n (2).txt");
    assert_eq!(c.act(json!({"action": "rename", "id": id(&root), "name": "n.txt"})).await.0, 409);
    assert_eq!(c.act(json!({"action": "destroy", "ids": [id(&f)]})).await.0, 409, "must be in the trash first");
    // An action refused halfway is not applied at all.
    assert_eq!(c.act(json!({"action": "trash", "ids": [id(&f), "unknown"]})).await.0, 404);
    assert!(c.all().await.iter().all(|i| i["trashedAt"].is_null()));

    c.act(json!({"action": "trash", "ids": [id(&f)]})).await;
    c.act(json!({"action": "trash", "ids": [id(&a)]})).await;
    let up = c.send("PUT", &format!("/api/files?name=x&parentId={}", id(&b)), &[], "x").await;
    assert_eq!(up.0, 409, "no upload into a deleted folder");
    let (_, r) = c.act(json!({"action": "restore", "ids": [id(&f)]})).await;
    assert!(r[0]["parentId"].is_null() && r[0]["trashedAt"].is_null());

    assert_eq!(c.on_disk(), 2);
    assert_eq!(c.act(json!({"action": "destroy", "ids": [id(&a)]})).await.0, 200);
    assert_eq!((c.all().await.len(), c.on_disk()), (1, 1), "only the restored file survives");
}

#[tokio::test]
async fn trash_expires_after_thirty_days() {
    let c = Client::new().await;
    let old = c.put("old", None, b"1").await;
    let new = c.put("recent", None, b"2").await;
    c.act(json!({"action": "trash", "ids": [id(&old), id(&new)]})).await;
    c.state.db().execute("UPDATE items SET trashed_at = trashed_at - 31 * 86400000 WHERE id = ?", [id(&old)]).unwrap();
    attic::items::purge(&c.state).unwrap();
    let left = c.all().await;
    assert_eq!((left.len(), id(&left[0]), c.on_disk()), (1, id(&new), 1));
}

#[tokio::test]
async fn folder_as_zip() {
    let c = Client::new().await;
    let a = c.folder("Café", None).await;
    c.put("hi.txt", Some(id(&a)), b"hi").await;
    let gone = c.put("no.txt", Some(id(&a)), b"no").await;
    c.act(json!({"action": "trash", "ids": [id(&gone)]})).await;
    let (_, _, b) = c.send("POST", "/api/archive", &[("content-type", "application/x-www-form-urlencoded")], format!("ids={}", id(&a))).await;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).unwrap();
    let mut names: Vec<_> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["Café/", "Café/hi.txt"]);
    let mut s = String::new();
    z.by_name("Café/hi.txt").unwrap().read_to_string(&mut s).unwrap();
    assert_eq!(s, "hi");
}

#[tokio::test]
async fn data_survives_restart() {
    let mut c = Client::new().await;
    c.put("kept.txt", None, b"ok").await;
    assert!(attic::State::open(&c.dir, &c.dir).is_err(), "never two servers on the same data");
    let empty = std::env::temp_dir().join(format!("attic-test-{}", attic::random::<8>()));
    c.state = attic::State::open(&empty, &empty).unwrap();
    c.app = Router::new();
    c.state = attic::State::open(&c.dir, &c.dir.join("extensions")).unwrap();
    c.app = attic::app(c.state.clone());
    std::fs::remove_dir_all(empty).unwrap();
    assert_eq!((c.all().await.len(), c.on_disk()), (1, 1), "the session and the files are still there");
}

#[tokio::test]
async fn old_database_is_upgraded_and_newer_one_refused() {
    let dir = std::env::temp_dir().join(format!("attic-test-{}", attic::random::<8>()));
    std::fs::create_dir_all(&dir).unwrap();
    // First version released internally: no version number, no hash.
    let db = rusqlite::Connection::open(dir.join("attic.db")).unwrap();
    db.execute_batch(include_str!("../src/migrations/1.sql")).unwrap();
    db.execute_batch("INSERT INTO users VALUES ('u', 'Lou', 'x'); INSERT INTO items (id, owner_id, name, folder, modified, starred) VALUES ('ii', 'u', 'former', 0, 0, 1);").unwrap();
    drop(db);
    let state = attic::State::open(&dir, &dir.join("e")).unwrap();
    let n: i64 = state.db().query_row("SELECT count(*) FROM items WHERE sha256 IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    let kept: (String, String, bool, bool) = state.db().query_row("SELECT content, author, EXISTS (SELECT 1 FROM stars WHERE item_id = 'ii' AND user_id = 'u'), (SELECT admin FROM users) FROM items", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
    assert_eq!(kept, ("ii".into(), "u".into(), true, true), "content, author, favourite, account management");
    state.db().pragma_update(None, "user_version", 99).unwrap();
    drop(state);
    assert!(attic::State::open(&dir, &dir.join("e")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn password_change_and_reset() {
    let mut c = Client::new().await;
    let login = |p: &str| json!({"name": "Lou", "password": p});
    let other = c.post("/api/login", login("a good secret")).await.1["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_owned();
    assert_eq!(c.post("/api/password", json!({"current": "wrong", "new": "a brand new secret"})).await.0, 403);
    assert_eq!(c.post("/api/password", json!({"current": "a good secret", "new": "short"})).await.0, 400);
    assert_eq!(c.post("/api/password", json!({"current": "a good secret", "new": "a brand new secret"})).await.0, 204);
    assert_eq!(c.get("/api/items").await.0, 200, "the current session stays open");
    let mine = std::mem::replace(&mut c.cookie, other);
    assert_eq!(c.get("/api/items").await.0, 401, "the others are closed");
    c.cookie = mine;
    assert_eq!(c.post("/api/login", login("a good secret")).await.0, 401);
    let fresh = attic::auth::reset(&attic::existing(&c.dir).unwrap(), "lou").unwrap();
    assert_eq!(c.get("/api/items").await.0, 401);
    assert_eq!(c.post("/api/login", login(&fresh)).await.0, 200);
    assert!(attic::auth::reset(&c.state.db(), "nobody").is_err());
}

#[tokio::test]
async fn unchanged_list_is_not_sent_again() {
    let c = Client::new().await;
    let tag = c.get("/api/items").await.1["etag"].to_str().unwrap().to_owned();
    let again = c.send("GET", "/api/items", &[("if-none-match", &tag)], "").await;
    assert_eq!((again.0, again.2.len()), (StatusCode::NOT_MODIFIED, 0));
    c.folder("A", None).await;
    assert_eq!(c.send("GET", "/api/items", &[("if-none-match", &tag)], "").await.0, 200);
}

#[tokio::test]
async fn damaged_or_missing_content_is_reported() {
    let c = Client::new().await;
    c.put("sain", None, b"sain").await;
    let a = c.put("damaged", None, b"before").await;
    let b = c.put("lost", None, b"x").await;
    let path = |i: &Value| attic::items::path_of(&c.dir, i["content"].as_str().unwrap());
    assert!(attic::files::verify(&c.state.db(), &c.dir).unwrap().problems.is_empty());
    std::fs::write(path(&a), b"after").unwrap();
    std::fs::remove_file(path(&b)).unwrap();
    let r = attic::files::verify(&c.state.db(), &c.dir).unwrap();
    assert_eq!((r.checked, r.problems.len()), (3, 2), "{:?}", r.problems);
    assert_eq!(c.get(&format!("/api/files/{}", id(&b))).await.0, 404);
}

#[tokio::test]
async fn thumbnails() {
    let c = Client::new().await;
    let mut png = std::io::Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(1600, 800).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let f = c.put("photo.png", None, png.into_inner().leak()).await;
    let (s, _, b) = c.get(&format!("/api/files/{}/thumbnail", id(&f))).await;
    let small = image::load_from_memory(&b).unwrap();
    assert_eq!((s, small.width(), small.height()), (StatusCode::OK, 480, 240));
    let bad = c.put("wrong.jpg", None, b"not a picture").await;
    for _ in 0..2 {
        assert_eq!(c.get(&format!("/api/files/{}/thumbnail", id(&bad))).await.0, 404);
    }
    c.act(json!({"action": "trash", "ids": [id(&f)]})).await;
    c.act(json!({"action": "destroy", "ids": [id(&f)]})).await;
    assert!(!attic::thumbs::path_of(&c.dir, id(&f)).exists());
}

#[tokio::test]
async fn extensions_need_consent_and_stay_boxed() {
    let c = Client::new().await;
    let dir = c.dir.join("extensions");
    let write = |id: &str, permissions: Value, entry: &str| {
        std::fs::create_dir_all(dir.join(id)).unwrap();
        let m = json!({"api": 1, "name": "Trial", "version": "1.0.0", "permissions": permissions,
            "contributes": {"pages": [{"id": "p", "title": "P", "entry": entry}]}});
        std::fs::write(dir.join(id).join("extension.json"), m.to_string()).unwrap();
        std::fs::write(dir.join(id).join("index.html"), "ok").unwrap();
    };
    write("clock", json!(["files:read", "network:https://example.org"]), "index.html");
    write("outside", json!([]), "../other/index.html");
    write("unknown", json!(["files:everything"]), "index.html");
    write("injection", json!(["network:https://a.org; script-src *"]), "index.html");

    async fn list(c: &Client) -> Vec<Value> { serde_json::from_slice(&c.get("/api/extensions").await.2).unwrap() }
    let l = list(&c).await;
    assert_eq!(l.iter().filter(|e| e["error"].is_string()).count(), 3);
    assert!(l.iter().all(|e| e["enabled"] == false), "nothing is on without consent");

    let url = "/api/extensions/clock";
    assert_eq!(c.post(url, json!({"enabled": true, "permissions": []})).await.0, 409, "consent given to something else");
    let ok = json!({"enabled": true, "permissions": ["files:read", "network:https://example.org"]});
    assert_eq!(c.post(url, ok).await.0, 200);
    assert_eq!(list(&c).await[0]["enabled"], true);

    let (s, h, _) = c.get("/extensions/clock/index.html").await;
    let csp = h["content-security-policy"].to_str().unwrap();
    assert!(s == 200 && csp.contains("sandbox allow-scripts") && csp.contains("connect-src blob: data: https://example.org;"));
    for u in ["/extensions/clock/../../attic.db", "/extensions/clock/%2e%2e/%2e%2e/attic.db", "/extensions/injection/index.html"] {
        assert_eq!(c.get(u).await.0, 404, "{u}");
    }
    // An update that asks for more is suspended until consent is given again.
    write("clock", json!(["files:read", "files:write"]), "index.html");
    let e = &list(&c).await[0];
    assert!(e["enabled"] == false && e["changed"] == true);
}

fn on_disk_ids(c: &Client) -> i64 {
    c.state.db().query_row("SELECT count(*) FROM loose", [], |r| r.get(0)).unwrap()
}

#[tokio::test]
async fn crash_leaves_no_ghost_files() {
    let c = Client::new().await;
    c.put("kept", None, b"ok").await;
    let gone = c.put("gone", None, b"x").await;
    c.act(json!({"action": "trash", "ids": [id(&gone)]})).await;
    c.act(json!({"action": "destroy", "ids": [id(&gone)]})).await;
    assert_eq!((c.on_disk(), on_disk_ids(&c)), (1, 0));
    // An interruption between storing the content and adding it to the list.
    let ghost = "ab00000000000000000000000000000f";
    let path = attic::items::path_of(&c.dir, ghost);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"ghost").unwrap();
    c.state.db().execute("INSERT INTO loose VALUES (?)", [ghost]).unwrap();
    attic::items::sweep(&c.state).unwrap();
    assert_eq!((c.on_disk(), on_disk_ids(&c), c.all().await.len()), (1, 0, 1));
}

#[tokio::test]
async fn nested_restore_keeps_the_tree() {
    let c = Client::new().await;
    let z = c.folder("z", None).await;
    let b = c.folder("b", Some(id(&z))).await;
    for i in [&b, &z] { c.act(json!({"action": "trash", "ids": [id(i)]})).await; }
    c.act(json!({"action": "restore", "ids": [id(&b), id(&z)]})).await;
    let all = c.all().await;
    assert_eq!(all.iter().find(|i| i["id"] == b["id"]).unwrap()["parentId"], z["id"]);
}

#[tokio::test]
async fn very_deep_tree_can_be_destroyed() {
    let c = Client::new().await;
    let root = c.folder("0", None).await;
    let mut parent = id(&root).to_owned();
    for n in 0..1100 {
        let next = format!("{n:032x}");
        let sql = "INSERT INTO items (id, owner_id, parent_id, name, folder, modified) SELECT ?1, id, ?2, 'p', 1, 0 FROM users";
        c.state.db().execute(sql, [&next, &parent]).unwrap();
        parent = next;
    }
    c.put("script", Some(&parent), b"x").await;
    c.act(json!({"action": "trash", "ids": [id(&root)]})).await;
    assert_eq!(c.act(json!({"action": "destroy", "ids": [id(&root)]})).await.0, 200);
    assert_eq!((c.all().await.len(), c.on_disk()), (0, 0));
}

#[tokio::test]
async fn dates_are_kept_and_absurd_ones_ignored() {
    let c = Client::new().await;
    let f = c.put("photo", None, b"x").await;
    let form = [("content-type", "application/x-www-form-urlencoded")];
    let (_, _, b) = c.send("POST", "/api/archive", &form, format!("ids={}", id(&f))).await;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).unwrap();
    let d = z.by_index(0).unwrap().last_modified().unwrap();
    assert_eq!((d.year(), d.month(), d.day(), d.hour(), d.minute()), (2023, 11, 14, 22, 13));
    let (_, _, b) = c.send("PUT", &format!("/api/files?name=a&modified={}", i64::MAX), &[], "").await;
    let v: Value = serde_json::from_slice(&b).unwrap();
    assert!(v["modified"].as_i64().unwrap() < 8_640_000_000_000_000);
}

#[tokio::test]
async fn move_can_replace() {
    let c = Client::new().await;
    let d = c.folder("d", None).await;
    let old = c.put("a", Some(id(&d)), b"former").await;
    let new = c.put("a", None, b"renewed").await;
    let go = |replace: &str| json!({"action": "move", "ids": [id(&new)], "parentId": id(&d), "replace": [replace]});
    assert_eq!(c.act(go(id(&d))).await.0, 409, "never a folder");
    assert_eq!(c.act(go(id(&new))).await.0, 409, "nor a file from elsewhere");
    assert_eq!(c.act(go(id(&old))).await.0, 200);
    let all = c.all().await;
    let get = |i: &Value| all.iter().find(|x| x["id"] == i["id"]).unwrap().clone();
    assert_eq!((get(&new)["name"].as_str(), get(&new)["parentId"].clone()), (Some("a"), d["id"].clone()));
    assert!(!get(&old)["trashedAt"].is_null());
}

#[tokio::test]
async fn arrival_date_is_not_the_file_date() {
    let c = Client::new().await;
    let f = c.put("old", None, b"x").await;
    let recent = |v: &Value| v["added"].as_i64().unwrap() > 1_750_000_000_000;
    assert!(recent(&f) && f["modified"] == 1_700_000_000_000i64);
    // File uploaded with a version that did not record this date.
    c.state.db().execute("UPDATE items SET added = NULL", []).unwrap();
    assert!(!recent(&c.all().await[0]));
    attic::items::sweep(&c.state).unwrap();
    assert!(recent(&c.all().await[0]));
}
