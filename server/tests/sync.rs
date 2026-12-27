//! A folder on the computer and an Attic, in both directions.
mod common;
use common::{Client, id};
use attic::sync::{Account, Sync};
use serde_json::{Value, json};
use std::{fs, net::SocketAddr, path::PathBuf};

struct Desk {
    c: Client,
    dir: PathBuf,
    account: Account,
}
impl Drop for Desk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
impl Desk {
    async fn new() -> Self {
        let c = Client::new().await;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", l.local_addr().unwrap());
        let app = c.app.clone().into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let p: Value = serde_json::from_slice(&c.post("/api/passwords", json!({"name": "Mac"})).await.2).unwrap();
        let dir = std::env::temp_dir().join(format!("attic-sync-{}", attic::random::<8>()));
        fs::create_dir(&dir).unwrap();
        Desk { c, dir, account: Account { address, name: "Lou".into(), password: p["password"].as_str().unwrap().into(), folder: String::new() } }
    }
    fn at(&self, p: &str) -> PathBuf {
        self.dir.join(p)
    }
    /// Writes a file dated long ago: it does not look like it is being written.
    fn write(&self, p: &str, text: &str, day: u64) {
        fs::create_dir_all(self.at(p).parent().unwrap()).unwrap();
        fs::write(self.at(p), text).unwrap();
        fs::File::options().write(true).open(self.at(p)).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000 + day * 86_400)).unwrap();
    }
    fn read(&self, p: &str) -> String {
        fs::read_to_string(self.at(p)).unwrap_or_else(|_| "absent".into())
    }
    /// Runs passes until everything is quiet.
    async fn sync(&self) -> usize {
        self.try_sync(false).await.unwrap()
    }
    async fn try_sync(&self, sure: bool) -> Result<usize, String> {
        let (dir, account) = (self.dir.clone(), self.account.clone());
        tokio::task::spawn_blocking(move || {
            let mut s = Sync::open(&dir, Some(account))?;
            let mut all = 0;
            for _ in 0..6 {
                let (done, failed) = s.round(sure)?;
                assert_eq!(failed, 0);
                all += done;
                if done == 0 {
                    return Ok(all);
                }
            }
            panic!("never settles down");
        })
        .await
        .unwrap()
    }
    async fn far(&self, name: &str) -> Option<Value> {
        let all = self.c.all().await;
        // What a folder in the trash contains is not marked itself.
        let alive = |i: &Value| {
            let mut at = Some(i);
            while let Some(x) = at {
                if !x["trashedAt"].is_null() {
                    return false;
                }
                at = all.iter().find(|p| p["id"] == x["parentId"]);
            }
            true
        };
        all.iter().find(|i| i["name"] == name && alive(i)).cloned()
    }
    async fn text(&self, name: &str) -> String {
        let f = self.far(name).await.unwrap();
        String::from_utf8(self.c.get(&format!("/api/files/{}", id(&f))).await.2).unwrap()
    }
    async fn replace(&self, name: &str, body: &'static str) {
        let f = self.far(name).await.unwrap();
        assert_eq!(self.c.send("PUT", &format!("/api/files?name=x&modified=1650000000000&replace={}", id(&f)), &[], body).await.0, 200);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_sides_end_up_the_same() {
    let d = Desk::new().await;
    let far = d.c.folder("Café", None).await;
    d.c.put("a.txt", Some(id(&far)), b"a").await;
    d.c.put("common", None, b"same").await;
    d.write("common", "same", 0);
    d.write("House/quote.txt", "quote", 0);
    fs::create_dir_all(d.at("Empty")).unwrap();
    fs::write(d.at(".DS_Store"), "x").unwrap();
    d.sync().await;
    assert_eq!((d.read("Café/a.txt"), d.text("quote.txt").await, d.far("Empty").await.is_some(), d.far(".DS_Store").await.is_none()), ("a".into(), "quote".into(), true, true));
    assert_eq!(fs::metadata(d.at("Café/a.txt")).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis(), 1_700_000_000_000);
    assert_eq!(d.far("common").await.unwrap()["versions"], 0, "already identical: nothing to send");
    assert_eq!(d.sync().await, 0);

    // One change on each side.
    d.write("House/quote.txt", "quote 2", 1);
    d.replace("a.txt", "aa").await;
    d.sync().await;
    assert_eq!((d.text("quote.txt").await, d.read("Café/a.txt"), d.far("quote.txt").await.unwrap()["versions"].as_i64()), ("quote 2".into(), "aa".into(), Some(1)));

    // The same file, on both sides: both stay.
    d.write("common", "here", 2);
    d.replace("common", "over there").await;
    d.sync().await;
    assert_eq!(d.read("common"), "over there");
    let other = d.c.all().await.into_iter().find(|i| i["name"].as_str().unwrap().starts_with("common (conflict")).unwrap();
    assert_eq!(d.text(other["name"].as_str().unwrap()).await, "here");
    assert_eq!(d.sync().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn moves_keep_the_same_file() {
    let d = Desk::new().await;
    d.write("A/hi.txt", "hi", 0);
    d.write("A/B/four.txt", "four", 0);
    d.sync().await;
    let (one, two) = (d.far("hi.txt").await.unwrap(), d.far("four.txt").await.unwrap());
    // Here.
    fs::rename(d.at("A"), d.at("Archives")).unwrap();
    fs::create_dir(d.at("Fresh")).unwrap();
    fs::rename(d.at("Archives/hi.txt"), d.at("Fresh/first.txt")).unwrap();
    d.sync().await;
    assert_eq!(id(&d.far("first.txt").await.unwrap()), id(&one));
    assert_eq!((id(&d.far("four.txt").await.unwrap()), d.far("A").await.is_none(), d.c.all().await.iter().filter(|i| !i["trashedAt"].is_null()).count()), (id(&two), true, 0));
    // There.
    let (fresh, arch) = (d.far("Fresh").await.unwrap(), d.far("Archives").await.unwrap());
    d.c.act(json!({"action": "move", "ids": [id(&arch)], "parentId": id(&fresh)})).await;
    d.c.act(json!({"action": "rename", "id": id(&two), "name": "2.txt"})).await;
    d.sync().await;
    assert_eq!((d.read("Fresh/Archives/B/2.txt"), d.at("Archives").exists()), ("four".into(), false));
    // A mere capital letter, on both sides.
    fs::rename(d.at("Fresh"), d.at("fresh")).unwrap();
    d.sync().await;
    assert!(d.far("fresh").await.is_some() && d.far("Fresh").await.is_none());
    d.c.act(json!({"action": "rename", "id": id(&fresh), "name": "FRESH"})).await;
    d.sync().await;
    assert!(fs::read_dir(&d.dir).unwrap().any(|e| e.unwrap().file_name() == "FRESH"));
    assert_eq!(d.sync().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_deleted_is_lost() {
    let d = Desk::new().await;
    for n in 0..12 {
        d.write(&format!("D/{n}.txt"), &format!("text {n}"), 0);
    }
    d.write("E/x.txt", "x", 0);
    d.write("E/y.txt", "y", 0);
    d.write("alone.txt", "alone", 0);
    d.sync().await;
    fs::remove_file(d.at("alone.txt")).unwrap();
    d.sync().await;
    assert!(d.far("alone.txt").await.is_none() && d.c.all().await.iter().any(|i| i["name"] == "alone.txt"), "in Attic's trash");
    // Deleted there, but one of the two files changed here: it comes back, the other is put away.
    d.c.act(json!({"action": "trash", "ids": [id(&d.far("E").await.unwrap())]})).await;
    d.write("E/x.txt", "x changed", 3);
    d.sync().await;
    assert_eq!((d.text("x.txt").await, d.at("E/y.txt").exists()), ("x changed".into(), false));
    let bin = |dir: PathBuf| fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect::<Vec<_>>();
    assert_eq!(fs::read_to_string(bin(d.at(".attic/trash"))[0].join("E/y.txt")).unwrap(), "y");
    // Deleted here, changed there: it comes back.
    fs::remove_file(d.at("E/x.txt")).unwrap();
    d.replace("x.txt", "over there").await;
    d.sync().await;
    assert_eq!(d.read("E/x.txt"), "over there");
    // Almost everything disappears at once: we ask first.
    fs::remove_dir_all(d.at("D")).unwrap();
    assert!(d.try_sync(false).await.unwrap_err().contains("--delete"));
    assert!(d.far("5.txt").await.is_some());
    d.try_sync(true).await.unwrap();
    let gone = d.c.all().await;
    assert_eq!(gone.iter().filter(|i| i["name"] == "D" && !i["trashedAt"].is_null()).count(), 1);
    assert!(gone.iter().any(|i| i["name"] == "5.txt" && i["trashedAt"].is_null()), "the folder went in one piece");
    // Records lost: we merge, without deleting anything.
    fs::remove_file(d.at(".attic/state.json")).unwrap();
    fs::remove_file(d.at("E/x.txt")).unwrap();
    d.sync().await;
    assert_eq!(d.read("E/x.txt"), "over there");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_big_file_and_a_single_folder() {
    let mut d = Desk::new().await;
    let w = d.c.folder("Work", None).await;
    d.c.folder("2026", Some(id(&w))).await;
    d.c.put("outside", None, b"x").await;
    d.account.folder = "Work/2026".into();
    let big: Vec<u8> = (0..45_000_000u32).map(|n| (n % 251) as u8).collect();
    fs::write(d.at("big.bin"), &big).unwrap();
    d.write("small.txt", "p", 0);
    fs::File::options().write(true).open(d.at("big.bin")).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000)).unwrap();
    d.sync().await;
    let f = d.far("big.bin").await.unwrap();
    assert_eq!((f["size"].as_i64(), d.at("outside").exists()), (Some(45_000_000), false));
    assert!(d.c.get(&format!("/api/files/{}", id(&f))).await.2 == big);
    assert_eq!(d.sync().await, 0);
    // Changing the folder followed does not make it look as if everything had been deleted.
    d.account.folder = String::new();
    d.sync().await;
    assert!(d.c.all().await.iter().all(|i| i["trashedAt"].is_null()) && d.at("Work/2026/big.bin").exists());
    d.account.password = "wrong".into();
    assert!(d.try_sync(false).await.is_err());
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(d.at(".attic/account.json")).unwrap().permissions()) & 0o777, 0o600);
}
