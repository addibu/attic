//! `attic sync`: keeps a folder on the computer identical to one in Attic, in both directions.
//! Nothing is destroyed: deleting here moves to the trash there, deleting there stores in `.attic/trash` here,
//! and two changes to the same file give two files.
use crate::{files, hex, items, now};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Folder where the tool keeps its records, inside the one it synchronises.
const HOME: &str = ".attic";
/// Beyond this, a file is sent in pieces.
const PIECE: u64 = 20_000_000;
/// A file changed this very moment may still be being written.
const FRESH: i64 = 2000;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub address: String,
    pub name: String,
    pub password: String,
    /// Attic folder to follow; empty for everything.
    pub folder: String,
}
/// What both sides had in common last time.
#[derive(Clone, Serialize, Deserialize)]
struct Known {
    id: String,
    /// Empty for a folder.
    content: Option<String>,
    sha256: Option<String>,
    size: u64,
    mtime: i64,
    inode: u64,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Far {
    id: String,
    parent_id: Option<String>,
    name: String,
    folder: bool,
    size: u64,
    modified: i64,
    trashed_at: Option<i64>,
    owner: Option<String>,
    remote: Option<String>,
    content: Option<String>,
    sha256: Option<String>,
}
#[derive(Clone)]
struct Near {
    path: PathBuf,
    folder: bool,
    size: u64,
    mtime: i64,
    inode: u64,
}

fn same(text: &str) -> String {
    icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(text).into_owned()
}
fn above(key: &str) -> &str {
    key.rsplit_once('/').map_or("", |(p, _)| p)
}
fn last(key: &str) -> &str {
    key.rsplit_once('/').map_or(key, |(_, n)| n)
}
fn under(key: &str, folder: &str) -> bool {
    key.strip_prefix(folder).is_some_and(|r| r.is_empty() || r.starts_with('/'))
}
/// Service files of the system and of open software: they have no business elsewhere.
fn skipped(name: &str) -> bool {
    name == HOME || name == ".DS_Store" || name.starts_with("._") || name.starts_with("~$") || name.eq_ignore_ascii_case("thumbs.db") || name.eq_ignore_ascii_case("desktop.ini") || name.starts_with(".Trash")
}
fn rekey<T>(map: &mut BTreeMap<String, T>, from: &str, to: &str) {
    let moved: Vec<String> = map.keys().filter(|k| under(k, from)).cloned().collect();
    for k in moved {
        if let Some(v) = map.remove(&k) {
            map.insert(format!("{to}{}", &k[from.len()..]), v);
        }
    }
}
fn mtime(m: &fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}
#[cfg(unix)]
fn inode(m: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(m)
}
#[cfg(not(unix))]
fn inode(_: &fs::Metadata) -> u64 {
    0
}
fn digest(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path).map_err(say)?;
    let (mut hash, mut block) = (Sha256::new(), vec![0; 1 << 20]);
    loop {
        match f.read(&mut block).map_err(say)? {
            0 => return Ok(hex(&hash.finalize())),
            n => hash.update(&block[..n]),
        }
    }
}
fn say(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct Api {
    agent: ureq::Agent,
    account: Account,
}
impl Api {
    fn send(&self, method: &str, path: &str, headers: &[(&str, String)], body: impl ureq::AsSendBody) -> Result<axum::http::Response<ureq::Body>> {
        let key = BASE64_STANDARD.encode(format!("{}:{}", self.account.name, self.account.password));
        let mut r = axum::http::Request::builder().method(method).uri(format!("{}{path}", self.account.address)).header("authorization", format!("Basic {key}")).header("accept-language", "en");
        for (k, v) in headers {
            r = r.header(*k, v);
        }
        let mut res = self.agent.run(r.body(body).map_err(say)?).map_err(|e| format!("Attic is not answering ({e})"))?;
        if res.status().is_success() || res.status() == 304 {
            return Ok(res);
        }
        let text = res.body_mut().read_to_string().unwrap_or_default();
        let told = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"].as_str().map(str::to_owned));
        Err(told.unwrap_or_else(|| format!("the server answered {}", res.status().as_u16())))
    }
    fn json<T: DeserializeOwned>(&self, method: &str, path: &str, body: &Value) -> Result<T> {
        let mut res = self.send(method, path, &[("content-type", "application/json".into())], body.to_string())?;
        serde_json::from_reader(res.body_mut().as_reader()).map_err(say)
    }
}

pub struct Sync {
    dir: PathBuf,
    api: Api,
    known: BTreeMap<String, Known>,
    far: BTreeMap<String, Far>,
    near: BTreeMap<String, Near>,
    /// Id of the folder followed, `None` for everything.
    root: Option<String>,
    tag: String,
    all: Vec<Far>,
    /// Already reported: not repeated on every pass.
    told: HashSet<String>,
    pub loud: bool,
    _lock: fs::File,
}
impl Sync {
    /// Empty `account`: uses the one from last time.
    pub fn open(dir: &Path, account: Option<Account>) -> Result<Self> {
        fs::create_dir_all(dir.join(HOME)).map_err(say)?;
        let dir = dir.canonicalize().map_err(say)?;
        let home = dir.join(HOME);
        let lock = fs::File::create(home.join("lock")).map_err(say)?;
        lock.try_lock().map_err(|_| "this folder is already being synchronised")?;
        let kept: Option<Account> = fs::read(home.join("account.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let mut known = BTreeMap::new();
        if let Some(text) = fs::read(home.join("state.json")).ok() {
            known = serde_json::from_slice(&text).map_err(|e| format!("unreadable records, delete them to start afresh: {} ({e})", home.join("state.json").display()))?;
        }
        let account = match (account, kept) {
            (Some(new), Some(old)) => {
                // Another server or another folder: what we knew is worthless, and would look like deletions.
                if (&new.address, &new.name, &new.folder) != (&old.address, &old.name, &old.folder) {
                    known.clear();
                }
                new
            }
            (Some(one), None) | (None, Some(one)) => one,
            (None, None) => return Err("no account is saved for this folder".into()),
        };
        crate::connections::check(&account.address).map_err(|e| e.1)?;
        let secret = home.join("account.json");
        fs::write(&secret, "").map_err(say)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).map_err(say)?;
        }
        fs::write(&secret, serde_json::to_vec(&account).map_err(say)?).map_err(say)?;
        let wait = Some(Duration::from_secs(30));
        let config = ureq::Agent::config_builder().timeout_connect(wait).timeout_recv_response(Some(Duration::from_secs(300))).max_redirects(0).http_status_as_error(false).user_agent("Attic sync").build();
        Ok(Sync { dir, api: Api { agent: config.into(), account }, known, far: BTreeMap::new(), near: BTreeMap::new(), root: None, tag: String::new(), all: vec![], told: HashSet::new(), loud: false, _lock: lock })
    }
    fn tell(&self, text: &str) {
        if self.loud {
            println!("{text}");
        }
    }
    fn once(&mut self, text: String) {
        if self.told.insert(text.clone()) {
            self.tell(&text);
        }
    }

    fn list(&mut self) -> Result<()> {
        let mut res = self.api.send("GET", "/api/items?hashes=true", &[("if-none-match", self.tag.clone())], ())?;
        if res.status() != 304 {
            #[derive(Deserialize)]
            struct All {
                items: Vec<Far>,
            }
            self.tag = res.headers().get("etag").and_then(|t| t.to_str().ok()).unwrap_or_default().to_owned();
            self.all = serde_json::from_reader::<_, All>(res.body_mut().as_reader()).map_err(say)?.items;
        }
        let mut inside: HashMap<Option<&str>, Vec<&Far>> = HashMap::new();
        for i in self.all.iter().filter(|i| i.trashed_at.is_none() && i.owner.is_none()) {
            inside.entry(i.parent_id.as_deref()).or_default().push(i);
        }
        let mut root = None;
        for step in self.api.account.folder.split('/').filter(|s| !s.is_empty()) {
            let found = inside.get(&root).into_iter().flatten().find(|i| i.folder && same(&i.name) == same(step));
            root = Some(found.ok_or_else(|| format!("the folder “{step}” does not exist in Attic"))?.id.as_str());
        }
        let mut far = BTreeMap::new();
        let (mut stack, mut twins) = (vec![(String::new(), root)], vec![]);
        while let Some((at, id)) = stack.pop() {
            let mut names = HashSet::new();
            for i in inside.get(&id).into_iter().flatten() {
                let name = same(&i.name);
                let key = if at.is_empty() { name.clone() } else { format!("{at}/{name}") };
                if skipped(&name) || i.remote.is_some() || items::check_name(&name).is_err() {
                    continue;
                }
                // Many disks do not tell "A" from "a".
                if !names.insert(name.to_lowercase()) {
                    twins.push(key);
                    continue;
                }
                if i.folder {
                    stack.push((key.clone(), Some(&i.id)));
                }
                far.insert(key, (*i).clone());
            }
        }
        self.root = root.map(str::to_owned);
        self.far = far;
        for t in twins {
            self.once(format!("! {t}: left out, another item has the same name apart from capital letters"));
        }
        Ok(())
    }
    fn scan(&mut self) -> Result<()> {
        let mut near = BTreeMap::new();
        let mut stack = vec![(String::new(), self.dir.clone())];
        while let Some((at, dir)) = stack.pop() {
            // An unreadable folder stops everything: taking it for empty would delete its contents elsewhere.
            for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let e = e.map_err(say)?;
                let Ok(name) = e.file_name().into_string() else { continue };
                let meta = e.metadata().map_err(say)?;
                if skipped(&name) || !(meta.is_dir() || meta.is_file()) {
                    continue;
                }
                let name = same(&name);
                let key = if at.is_empty() { name } else { format!("{at}/{name}") };
                if meta.is_dir() {
                    stack.push((key.clone(), e.path()));
                }
                near.insert(key, Near { path: e.path(), folder: meta.is_dir(), size: if meta.is_dir() { 0 } else { meta.len() }, mtime: mtime(&meta), inode: inode(&meta) });
            }
        }
        self.near = near;
        Ok(())
    }

    /// A full pass. Returns the number of changes made, and what went wrong.
    pub fn round(&mut self, sure: bool) -> Result<(usize, usize)> {
        self.list()?;
        self.scan()?;
        let mut done = self.follow_far_moves()?;
        if done > 0 {
            self.scan()?;
        }
        done += self.follow_near_moves()?;
        let files = self.known.values().filter(|k| k.content.is_some()).count();
        let gone = self.known.iter().filter(|(key, k)| k.content.is_some() && !self.near.contains_key(*key) && self.far.contains_key(*key)).count();
        if !sure && gone > 10 && gone * 2 > files {
            self.store()?;
            return Err(format!("{gone} files out of {files} have disappeared from this folder. Nothing was deleted in Attic. If this is intended, run it once more with --delete"));
        }
        done += self.whole_folders()?;
        let mut keys: Vec<String> = self.known.keys().chain(self.near.keys()).chain(self.far.keys()).cloned().collect();
        keys.sort();
        keys.dedup();
        let mut failed = 0;
        for key in keys {
            match self.settle(&key) {
                Ok(true) => done += 1,
                Ok(false) => {}
                Err(e) => {
                    failed += 1;
                    self.once(format!("! {key}: {e}"));
                }
            }
        }
        if done > 0 {
            self.told.clear();
        }
        self.store()?;
        Ok((done, failed))
    }
    fn store(&self) -> Result<()> {
        let home = self.dir.join(HOME);
        fs::write(home.join("state.new"), serde_json::to_vec(&self.known).map_err(say)?).map_err(say)?;
        fs::rename(home.join("state.new"), home.join("state.json")).map_err(say)
    }

    /// Renamed or moved in Attic: the same here, without downloading anything.
    fn follow_far_moves(&mut self) -> Result<usize> {
        let places: HashMap<String, String> = self.far.iter().map(|(k, f)| (f.id.clone(), k.clone())).collect();
        let ids: Vec<(String, String)> = self.known.iter().filter(|(k, v)| places.get(&v.id).is_some_and(|p| p != *k)).map(|(_, v)| (v.id.clone(), places[&v.id].clone())).collect();
        let mut done = 0;
        for (id, to) in ids {
            // A folder above may have taken it along meanwhile.
            let Some(from) = self.known.iter().find(|(_, v)| v.id == id).map(|(k, _)| k.clone()).filter(|k| *k != to) else { continue };
            let Some(here) = self.near.get(&from).cloned() else { continue };
            let there = self.dir.join(&to);
            let taken = fs::symlink_metadata(&there).is_ok_and(|m| inode(&m) != here.inode || here.inode == 0);
            if taken || under(&to, &from) {
                continue;
            }
            fs::create_dir_all(there.parent().unwrap_or(&self.dir)).map_err(say)?;
            fs::rename(&here.path, &there).map_err(say)?;
            self.tell(&format!("→ {from} becomes {to}"));
            rekey(&mut self.known, &from, &to);
            // Paths change with the folder: they are read again right away.
            self.scan()?;
            done += 1;
        }
        Ok(done)
    }
    /// Renamed or moved here: the same in Attic, where the file keeps its history and its shares.
    fn follow_near_moves(&mut self) -> Result<usize> {
        let mut done = 0;
        let new: HashMap<u64, String> = self.near.iter().filter(|(k, n)| n.inode != 0 && !self.known.contains_key(*k)).map(|(k, n)| (n.inode, k.clone())).collect();
        // A renamed folder takes its contents along under a new name: we read the list again after each move.
        let mut seen = HashSet::new();
        while let Some(from) = self.known.keys().find(|k| !self.near.contains_key(*k) && !seen.contains(*k)).cloned() {
            seen.insert(from.clone());
            let Some(k) = self.known.get(&from).cloned() else { continue };
            let Some(to) = new.get(&k.inode).filter(|t| !self.known.contains_key(*t) && !self.far.contains_key(*t)).cloned() else { continue };
            let n = &self.near[&to];
            if n.folder != k.content.is_none() || (!n.folder && (n.size, n.mtime) != (k.size, k.mtime)) || self.far.get(&from).is_none_or(|f| f.id != k.id) || under(&to, &from) {
                continue;
            }
            let parent = self.far_folder(above(&to))?;
            if above(&from) != above(&to) {
                self.api.json::<Value>("POST", "/api/items", &json!({ "action": "move", "ids": [k.id], "parentId": parent }))?;
            }
            self.api.json::<Value>("POST", "/api/items", &json!({ "action": "rename", "id": k.id, "name": last(&to) }))?;
            self.tell(&format!("→ {from} becomes {to} in Attic"));
            rekey(&mut self.known, &from, &to);
            rekey(&mut self.far, &from, &to);
            done += 1;
        }
        Ok(done)
    }
    /// A folder deleted on one side, and unchanged on the other, goes in one piece.
    fn whole_folders(&mut self) -> Result<usize> {
        let mut done = 0;
        let folders: Vec<String> = self.known.iter().filter(|(_, k)| k.content.is_none()).map(|(k, _)| k.clone()).collect();
        for key in folders {
            let Some(k) = self.known.get(&key).cloned() else { continue };
            let (here, there) = (self.near.contains_key(&key), self.far.get(&key).is_some_and(|f| f.id == k.id));
            if !here && there {
                let intact = self.far.iter().filter(|(x, _)| under(x, &key)).all(|(x, f)| !self.near.contains_key(x) && self.known.get(x).is_some_and(|k| k.id == f.id && k.content == f.content));
                if intact {
                    self.api.json::<Value>("POST", "/api/items", &json!({ "action": "trash", "ids": [k.id] }))?;
                    self.tell(&format!("- {key}: in the trash in Attic"));
                    self.far.retain(|x, _| !under(x, &key));
                    self.known.retain(|x, _| !under(x, &key));
                    done += 1;
                }
            } else if here && !self.far.contains_key(&key) {
                let inside: Vec<(String, Near)> = self.near.iter().filter(|(x, n)| under(x, &key) && !n.folder).map(|(x, n)| (x.clone(), n.clone())).collect();
                let new_folder = self.near.iter().any(|(x, n)| n.folder && under(x, &key) && !self.known.contains_key(x));
                let mut intact = !new_folder;
                for (x, n) in &inside {
                    intact = intact && self.known.contains_key(x) && !self.changed(x, n)?;
                }
                if intact {
                    self.bin(&key)?;
                    self.near.retain(|x, _| !under(x, &key));
                    self.known.retain(|x, _| !under(x, &key));
                    done += 1;
                }
            }
        }
        Ok(done)
    }
    /// Stores here what was deleted there.
    fn bin(&self, key: &str) -> Result<()> {
        let to = self.dir.join(HOME).join("trash").join(files::iso(now()).replace(':', "-")).join(key);
        fs::create_dir_all(to.parent().unwrap_or(&self.dir)).map_err(say)?;
        let to = unused(&to);
        fs::rename(&self.near[key].path, &to).map_err(say)?;
        self.tell(&format!("- {key}: stored in {HOME}/trash"));
        Ok(())
    }
    /// Is the content here different from last time? A changed date is not enough.
    fn changed(&mut self, key: &str, n: &Near) -> Result<bool> {
        let Some(k) = self.known.get_mut(key) else { return Ok(true) };
        if (k.size, k.mtime) == (n.size, n.mtime) {
            return Ok(false);
        }
        if k.size == n.size && k.sha256.is_some() && k.sha256 == Some(digest(&n.path)?) {
            (k.mtime, k.inode) = (n.mtime, n.inode);
            return Ok(false);
        }
        Ok(true)
    }

    /// Brings an item into agreement on both sides. Returns true if something moved.
    fn settle(&mut self, key: &str) -> Result<bool> {
        let (known, near, far) = (self.known.get(key).cloned(), self.near.get(key).cloned(), self.far.get(key).cloned());
        match (near, far) {
            (None, None) => {
                self.known.remove(key);
                Ok(false)
            }
            (Some(n), Some(f)) if n.folder && f.folder => {
                self.link(key, &n, &f, None);
                Ok(false)
            }
            (Some(n), Some(f)) if n.folder || f.folder => {
                self.set_aside(key, &n)?;
                Ok(true)
            }
            (Some(n), Some(f)) => {
                let there = known.as_ref().is_none_or(|k| k.id != f.id || k.content != f.content);
                let here = known.is_none() || self.changed(key, &n)?;
                if !here && !there {
                    return Ok(false);
                }
                if here && there && n.size == f.size && f.sha256.is_some() && f.sha256 == Some(digest(&n.path)?) {
                    self.link(key, &n, &f, f.sha256.clone());
                    return Ok(false);
                }
                if here && there {
                    self.set_aside(key, &n)?;
                    self.fetch(key, &f, None)?;
                } else if here {
                    return self.send(key, &n, Some(&f.id));
                } else {
                    self.fetch(key, &f, Some(&n))?;
                }
                Ok(true)
            }
            (Some(n), None) => {
                if known.is_some() && n.folder {
                    // What it still contains has changed: it will be sent again on the next pass if it is not empty.
                    self.known.remove(key);
                    return Ok(fs::remove_dir(&n.path).is_ok());
                }
                if known.is_some() && !self.changed(key, &n)? {
                    self.bin(key)?;
                    self.known.remove(key);
                    return Ok(true);
                }
                if n.folder {
                    self.far_folder(key)?;
                    let f = self.far[key].clone();
                    self.link(key, &n, &f, None);
                    self.tell(&format!("↑ {key}/"));
                    return Ok(true);
                }
                self.send(key, &n, None)
            }
            (None, Some(f)) => {
                if f.folder {
                    fs::create_dir_all(self.dir.join(key)).map_err(say)?;
                    let n = self.look(key)?;
                    self.link(key, &n, &f, None);
                    self.near.insert(key.into(), n);
                    return Ok(true);
                }
                if known.is_some_and(|k| k.id == f.id && k.content == f.content) {
                    self.api.json::<Value>("POST", "/api/items", &json!({ "action": "trash", "ids": [f.id] }))?;
                    self.known.remove(key);
                    self.tell(&format!("- {key}: in the trash in Attic"));
                    return Ok(true);
                }
                self.fetch(key, &f, None)?;
                Ok(true)
            }
        }
    }
    fn link(&mut self, key: &str, n: &Near, f: &Far, sha256: Option<String>) {
        self.known.insert(key.into(), Known { id: f.id.clone(), content: f.content.clone(), sha256: sha256.or_else(|| f.sha256.clone()), size: n.size, mtime: n.mtime, inode: n.inode });
    }
    fn look(&self, key: &str) -> Result<Near> {
        let path = self.dir.join(key);
        let m = fs::metadata(&path).map_err(say)?;
        Ok(Near { path, folder: m.is_dir(), size: if m.is_dir() { 0 } else { m.len() }, mtime: mtime(&m), inode: inode(&m) })
    }
    /// Both sides changed: the version here takes another name, and will be sent as a new file.
    fn set_aside(&mut self, key: &str, n: &Near) -> Result<()> {
        let day = files::iso(now())[..10].to_owned();
        let name = last(key);
        let (base, ext) = match name.rfind('.') {
            Some(i) if i > 0 && !n.folder => name.split_at(i),
            _ => (name, ""),
        };
        let to = unused(&n.path.with_file_name(format!("{base} (conflict, {day}){ext}")));
        fs::rename(&n.path, &to).map_err(say)?;
        self.known.remove(key);
        self.tell(&format!("! {key}: changed on both sides, your version is now called “{}”", to.file_name().unwrap_or_default().to_string_lossy()));
        Ok(())
    }
    /// Id of this folder in Attic, created if needed along with those above it.
    fn far_folder(&mut self, key: &str) -> Result<Option<String>> {
        if key.is_empty() {
            return Ok(self.root.clone());
        }
        if let Some(f) = self.far.get(key) {
            return if f.folder { Ok(Some(f.id.clone())) } else { Err("a file has this folder’s name in Attic".into()) };
        }
        let parent = self.far_folder(above(key))?;
        let made: Far = self.api.json("POST", "/api/folders", &json!({ "name": last(key), "parentId": parent }))?;
        let id = made.id.clone();
        self.far.insert(key.into(), made);
        Ok(Some(id))
    }
    fn send(&mut self, key: &str, n: &Near, replace: Option<&str>) -> Result<bool> {
        if now() - n.mtime < FRESH && now() >= n.mtime {
            return Ok(false);
        }
        let parent = if replace.is_some() { None } else { self.far_folder(above(key))? };
        let sha256 = digest(&n.path)?;
        let made: Far = if n.size > PIECE { self.send_in_pieces(key, n, parent.as_deref(), replace)? } else {
            let mut q = format!("name={}&modified={}", files::escape(last(key)), n.mtime);
            if let Some(p) = &parent {
                q += &format!("&parentId={p}");
            }
            if let Some(r) = replace {
                q += &format!("&replace={r}");
            }
            let bytes = fs::read(&n.path).map_err(say)?;
            let mut res = self.api.send("PUT", &format!("/api/files?{q}"), &[], &bytes[..])?;
            serde_json::from_reader(res.body_mut().as_reader()).map_err(say)?
        };
        // Written to during the upload: what was sent does not match what is here, and will be sent again.
        let now = self.look(key)?;
        let intact = (now.size, now.mtime) == (n.size, n.mtime) && made.sha256.as_deref() == Some(&sha256);
        self.link(key, if intact { &now } else { n }, &made, None);
        if !intact && let Some(k) = self.known.get_mut(key) {
            k.mtime = 0;
        }
        self.far.insert(key.into(), made);
        self.tell(&format!("↑ {key}"));
        Ok(true)
    }
    fn send_in_pieces(&self, key: &str, n: &Near, parent: Option<&str>, replace: Option<&str>) -> Result<Far> {
        let b64 = |t: &str| BASE64_STANDARD.encode(t);
        let tus = || ("tus-resumable", "1.0.0".to_owned());
        let mut meta = format!("filename {},modified {}", b64(last(key)), b64(&n.mtime.to_string()));
        for (k, v) in [("parentId", parent), ("replace", replace)] {
            if let Some(v) = v {
                meta += &format!(",{k} {}", b64(v));
            }
        }
        let res = self.api.send("POST", "/api/uploads", &[tus(), ("upload-length", n.size.to_string()), ("upload-metadata", meta)], ())?;
        let url = res.headers().get("location").and_then(|l| l.to_str().ok()).ok_or("unexpected answer from the server")?.to_owned();
        let mut file = fs::File::open(&n.path).map_err(say)?;
        let (mut at, mut tries) = (0u64, 0);
        loop {
            file.seek(SeekFrom::Start(at)).map_err(say)?;
            let mut piece = vec![];
            file.by_ref().take(PIECE.min(n.size - at)).read_to_end(&mut piece).map_err(say)?;
            let sent = if piece.is_empty() { Err("the file changed during the upload".into()) } else {
                self.api.send("PATCH", &url, &[tus(), ("upload-offset", at.to_string()), ("content-type", "application/offset+octet-stream".into())], &piece[..])
            };
            let res = match sent {
                Ok(r) => r,
                Err(e) if tries >= 5 || piece.is_empty() => {
                    let _ = self.api.send("DELETE", &url, &[tus()], ());
                    return Err(e);
                }
                Err(_) => {
                    // Interrupted: we ask where it stopped, and resume from there.
                    tries += 1;
                    std::thread::sleep(Duration::from_secs(tries));
                    match self.api.send("HEAD", &url, &[tus()], ()) {
                        Ok(r) => r,
                        Err(_) => continue,
                    }
                }
            };
            let header = |k: &str| res.headers().get(k).and_then(|v| v.to_str().ok()).map(str::to_owned);
            if let Some(id) = header("attic-item") {
                let mut all = self.api.send("GET", "/api/items?hashes=true", &[], ())?;
                let all: Value = serde_json::from_reader(all.body_mut().as_reader()).map_err(say)?;
                let found = all["items"].as_array().and_then(|l| l.iter().find(|i| i["id"] == id.as_str())).cloned();
                return serde_json::from_value(found.ok_or("the file has already moved in Attic")?).map_err(say);
            }
            at = header("upload-offset").and_then(|v| v.parse().ok()).ok_or("unexpected answer from the server")?;
        }
    }
    /// `old`: the file here that this one replaces.
    fn fetch(&mut self, key: &str, f: &Far, old: Option<&Near>) -> Result<()> {
        let to = self.dir.join(key);
        let draft = self.dir.join(HOME).join(format!("incoming-{}", f.id));
        let mut res = self.api.send("GET", &format!("/api/files/{}?download=true", f.id), &[], ())?;
        let mut file = fs::File::create(&draft).map_err(say)?;
        let copied = std::io::copy(&mut res.body_mut().as_reader(), &mut file).map_err(say);
        let checked = copied.and_then(|_| file.sync_all().map_err(say)).and_then(|()| digest(&draft)).and_then(|d| {
            if f.sha256.as_ref().is_none_or(|s| *s == d) { Ok(d) } else { Err("arrived incomplete or changed meanwhile, trying again on the next pass".into()) }
        });
        let ready = checked.and_then(|d| {
            let when = SystemTime::UNIX_EPOCH + Duration::from_millis(f.modified.max(0) as u64);
            file.set_modified(when).map_err(say)?;
            fs::create_dir_all(to.parent().unwrap_or(&self.dir)).map_err(say)?;
            // One last check before taking its place: nobody has written here meanwhile.
            let still = match (fs::symlink_metadata(&to), old) {
                (Err(_), _) => true,
                (Ok(m), Some(o)) => (m.len(), mtime(&m)) == (o.size, o.mtime),
                (Ok(_), None) => false,
            };
            if !still {
                return Err("changed here just now, trying again on the next pass".into());
            }
            fs::rename(&draft, &to).map_err(say)?;
            Ok(d)
        });
        let sha = ready.inspect_err(|_| {
            let _ = fs::remove_file(&draft);
        })?;
        let n = self.look(key)?;
        self.link(key, &n, f, Some(sha));
        self.tell(&format!("↓ {key}"));
        Ok(())
    }
}
/// Adds "(2)", "(3)"… as long as this path exists.
fn unused(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let free = items::free_name(&name, |n| Ok(path.with_file_name(n).exists())).unwrap_or(name);
    path.with_file_name(free)
}

/// Runs until stopped, or only once.
pub fn run(dir: &Path, account: Option<Account>, sure: bool, once: bool) -> Result<()> {
    let mut s = Sync::open(dir, account)?;
    s.loud = true;
    println!("Synchronising {} with {}{}", s.dir.display(), s.api.account.address, if once { "" } else { ". Ctrl-C to stop." });
    let (mut sure, mut first, mut trouble) = (sure, true, String::new());
    loop {
        match s.round(sure) {
            Ok((done, failed)) => {
                if first || !trouble.is_empty() {
                    println!("Up to date: {} items, {done} change(s){}", s.known.len(), if failed > 0 { format!(", {failed} to try again") } else { String::new() });
                }
                trouble.clear();
                (sure, first) = (false, false);
                if once {
                    return if failed > 0 { Err(format!("{failed} item(s) could not be synchronised")) } else { Ok(()) };
                }
            }
            Err(e) if once => return Err(e),
            Err(e) => {
                if e != trouble {
                    eprintln!("Waiting: {e}");
                }
                trouble = e;
            }
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}
