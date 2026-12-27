//! Where extensions come from: the project's own, built into the program, or a GitHub repository.
//! Installing turns nothing on: each person then accepts the permissions for themselves.
use crate::{
    Error, Result, State,
    auth::{Admin, User},
    background,
    extensions::{Manifest, manifest, relative, valid_id, wipe},
    internal, random,
};
use axum::{
    Json,
    extract::{Path as UrlPath, State as Ax},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    time::Duration,
};

/// Extensions contributed to the project by pull request.
#[derive(rust_embed::Embed)]
#[folder = "../extensions"]
struct Bundled;
const PROJECT: &str = "attic";

pub const GITHUB: &str = "https://codeload.github.com";
const MAX_ARCHIVE: u64 = 30_000_000;
const MAX_SIZE: u64 = 20_000_000;
const MAX_FILES: usize = 500;
/// Written next to the extension: where it comes from, and which version of the repository.
const ORIGIN: &str = ".attic.json";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    /// `attic`, or the GitHub address.
    pub source: String,
    #[serde(default)]
    commit: String,
}
pub fn origin(dir: &Path) -> Option<Origin> {
    serde_json::from_slice(&fs::read(dir.join(ORIGIN)).ok()?).ok()
}

fn refuse(text: impl Into<String>) -> Error {
    Error(StatusCode::BAD_REQUEST, text.into())
}

/// An extension on GitHub: `https://github.com/account/repository`, or `…/tree/branch/folder`.
#[derive(Debug, PartialEq)]
pub struct Repo {
    owner: String,
    name: String,
    branch: String,
    folder: PathBuf,
}
impl Repo {
    pub fn parse(url: &str) -> Option<Self> {
        let url = url.trim().split(['?', '#']).next()?;
        let path = url.trim_start_matches("https://").trim_start_matches("www.").strip_prefix("github.com/")?;
        let mut parts = path.trim_end_matches('/').split('/');
        let word = |s: &str| {
            let ok = !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
            ok.then(|| s.to_owned())
        };
        let (owner, name) = (word(parts.next()?)?, parts.next()?);
        let name = word(name.strip_suffix(".git").unwrap_or(name))?;
        let (branch, folder) = match parts.next() {
            None => ("HEAD".into(), PathBuf::new()),
            Some("tree") => (word(parts.next()?)?, parts.map(word).collect::<Option<PathBuf>>()?),
            Some(_) => return None,
        };
        Some(Repo { owner, name, branch, folder })
    }
    pub fn url(&self) -> String {
        let base = format!("https://github.com/{}/{}", self.owner, self.name);
        if self.branch == "HEAD" { base } else { format!("{base}/tree/{}/{}", self.branch, self.folder.display()).trim_end_matches('/').into() }
    }
    /// Name of the installation folder: that of the chosen folder, or else of the repository.
    pub fn id(&self) -> String {
        let last = self.folder.file_name().map_or(self.name.clone(), |f| f.to_string_lossy().into_owned());
        last.to_ascii_lowercase().replace(['_', '.'], "-")
    }
    fn download(&self, base: &str) -> Result<Vec<u8>> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .https_only(base.starts_with("https://"))
            .max_redirects(3)
            .user_agent("Attic")
            .build()
            .into();
        let res = agent.get(format!("{base}/{}/{}/zip/{}", self.owner, self.name, self.branch)).call().map_err(|e| match e {
            ureq::Error::StatusCode(404) => Error::new(StatusCode::NOT_FOUND, "This repository or branch can’t be found. A private repository can’t be installed."),
            e => {
                eprintln!("Could not download the extension: {e}");
                Error::new(StatusCode::BAD_GATEWAY, "GitHub is not responding as expected. Check the connection and try again.")
            }
        })?;
        let mut data = vec![];
        res.into_body().into_reader().take(MAX_ARCHIVE + 1).read_to_end(&mut data).map_err(|_| Error::new(StatusCode::BAD_GATEWAY, "The download was cut off. Try again."))?;
        if data.len() as u64 > MAX_ARCHIVE {
            return Err(refuse("This repository is larger than 30 MB: it is probably not an extension."));
        }
        Ok(data)
    }
    /// Copies the extension's folder into `to`, and returns the repository's version.
    fn unpack(&self, data: Vec<u8>, to: &Path) -> Result<String> {
        let broken = |_| refuse("The archive received from GitHub can’t be read.");
        let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(broken)?;
        // GitHub writes the commit hash there.
        let commit = String::from_utf8_lossy(zip.comment()).into_owned();
        let (mut size, mut files) = (0, 0);
        for n in 0..zip.len() {
            let file = zip.by_index(n).map_err(broken)?;
            let Some(path) = file.enclosed_name() else { continue };
            // Everything is stored under "repository-version/".
            let inner: PathBuf = path.components().skip(1).collect();
            let Ok(inner) = inner.strip_prefix(&self.folder) else { continue };
            let hidden = inner.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
            if file.is_dir() || file.is_symlink() || hidden || !inner.to_str().is_some_and(relative) {
                continue;
            }
            let mut body = vec![];
            file.take(MAX_SIZE - size + 1).read_to_end(&mut body).map_err(|_| refuse("The archive received from GitHub can’t be read."))?;
            size += body.len() as u64;
            files += 1;
            if size > MAX_SIZE || files > MAX_FILES {
                return Err(refuse("This extension is larger than 20 MB or has more than 500 files."));
            }
            write(to, inner, &body)?;
        }
        if !to.join("extension.json").exists() {
            return Err(refuse("There is no extension.json file at this address. If the extension is in a subfolder, copy the address of that folder on GitHub."));
        }
        Ok(commit)
    }
}
fn write(to: &Path, inner: &Path, body: &[u8]) -> Result<()> {
    let target = to.join(inner);
    fs::create_dir_all(target.parent().unwrap_or(to))?;
    Ok(fs::write(target, body)?)
}

#[derive(Deserialize, Serialize)]
pub struct Linked {
    #[serde(default)]
    id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    #[serde(rename = "url")]
    pub source: String,
}
/// Extensions hosted elsewhere, listed in `extensions/catalogue.json`.
pub fn linked() -> std::result::Result<Vec<Linked>, String> {
    let file = Bundled::get("catalogue.json").ok_or("catalogue.json is missing")?;
    let mut all: Vec<Linked> = serde_json::from_slice(&file.data).map_err(|e| format!("catalogue.json is not valid: {e}"))?;
    for l in &mut all {
        l.id = Repo::parse(&l.source).ok_or(format!("invalid GitHub address: {}", l.source))?.id();
    }
    Ok(all)
}
/// The project's extensions, read from the program.
pub fn bundled() -> Vec<(String, Manifest)> {
    let ids = Bundled::iter().filter_map(|f| f.strip_suffix("/extension.json").map(str::to_owned));
    let mut all: Vec<_> = ids.filter_map(|id| Some((serde_json::from_slice(&Bundled::get(&format!("{id}/extension.json"))?.data).ok()?, id))).map(|(m, id)| (id, m)).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}
pub async fn show(_: User, language: crate::language::Language) -> Result<Json<serde_json::Value>> {
    let project: Vec<_> = bundled().into_iter().map(|(id, m)| (id, m.speak(language))).map(|(id, m)| serde_json::json!({ "id": id, "name": m.name, "description": m.description, "author": m.author, "version": m.version, "source": PROJECT })).collect();
    let others: Vec<_> = linked().map_err(internal)?.into_iter().map(|l| serde_json::json!({ "id": l.id, "name": l.name, "description": l.description, "author": l.author, "source": l.source })).collect();
    Ok(Json([project, others].concat().into()))
}

/// Prepares the extension in a separate folder, checks it, and returns its origin.
fn prepare(state: &State, source: &str, id: &str, tmp: &Path) -> Result<Origin> {
    fs::create_dir_all(tmp)?;
    let origin = if source == PROJECT {
        let prefix = format!("{id}/");
        for f in Bundled::iter().filter(|f| f.starts_with(&prefix)) {
            write(tmp, Path::new(&f[prefix.len()..]), &Bundled::get(&f).ok_or_else(Error::missing)?.data)?;
        }
        Origin { source: PROJECT.into(), commit: String::new() }
    } else {
        let repo = Repo::parse(source).ok_or_else(|| refuse("This is not the address of a GitHub repository. Example: https://github.com/account/extension"))?;
        let commit = repo.unpack(repo.download(state.github.get().map_or(GITHUB, String::as_str))?, tmp)?;
        Origin { source: repo.url(), commit }
    };
    manifest(tmp, id).map_err(refuse)?;
    fs::write(tmp.join(ORIGIN), serde_json::to_vec(&origin).map_err(internal)?)?;
    Ok(origin)
}
/// Works in a hidden folder, always deleted at the end.
fn aside<T>(state: &State, work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let tmp = state.extensions.join(format!("{TMP}{}", random::<8>()));
    let done = work(&tmp);
    let _ = fs::remove_dir_all(&tmp);
    done
}
const TMP: &str = ".attic-";
/// Deletes what a sudden stop left behind.
pub fn sweep(extensions: &Path) -> std::io::Result<()> {
    for d in fs::read_dir(extensions)? {
        let d = d?;
        if d.file_name().to_string_lossy().starts_with(TMP) {
            fs::remove_dir_all(d.path())?;
        }
    }
    Ok(())
}
async fn blocking<T: Send + 'static>(state: &State, work: impl FnOnce(&State) -> Result<T> + Send + 'static) -> Result<T> {
    // One installation at a time.
    let _turn = state.installing.lock().await;
    let state = state.clone();
    tokio::task::spawn_blocking(move || work(&state)).await.map_err(internal)?
}

#[derive(Deserialize)]
pub struct Install {
    /// `attic` with an `id`, or a GitHub address.
    source: String,
    #[serde(default)]
    id: String,
}
pub async fn install(Ax(state): Ax<State>, _: Admin, Json(i): Json<Install>) -> Result<Json<serde_json::Value>> {
    let id = if i.source == PROJECT { i.id } else { Repo::parse(&i.source).map(|r| r.id()).unwrap_or_default() };
    blocking(&state, move |state| {
        let to = state.extensions.join(&id);
        if valid_id(&id) && to.exists() {
            return Err(Error(StatusCode::CONFLICT, format!("An extension “{id}” is already installed. Remove it first.")));
        }
        aside(state, |tmp| {
            prepare(state, &i.source, &id, tmp)?;
            // Neither the consent nor the data of a former extension with the same name goes to this one.
            wipe(state, &id)?;
            Ok(fs::rename(tmp, &to)?)
        })?;
        Ok(Json(serde_json::json!({ "id": id })))
    })
    .await
}
/// Only extensions installed from here can be changed: a folder dropped in by hand may be the one someone is working in.
fn installed(state: &State, id: &str) -> Result<(PathBuf, Origin)> {
    let dir = state.extensions.join(id);
    if !valid_id(id) || !dir.is_dir() {
        return Err(Error::new(StatusCode::NOT_FOUND, "This extension is no longer installed."));
    }
    let origin = origin(&dir).ok_or_else(|| Error::new(StatusCode::CONFLICT, "This extension was added by hand: change or remove its folder yourself."))?;
    Ok((dir, origin))
}
pub async fn update(Ax(state): Ax<State>, _: Admin, UrlPath(id): UrlPath<String>) -> Result<Json<serde_json::Value>> {
    blocking(&state, move |state| {
        let (dir, old) = installed(state, &id)?;
        let updated = aside(state, |tmp| {
            let new = prepare(state, &old.source, &id, tmp)?;
            let same = if new.source == PROJECT { version(tmp, &id) == version(&dir, &id) } else { !new.commit.is_empty() && new == old };
            if same {
                return Ok(false);
            }
            crate::full::stop(state, &id);
            aside(state, |before| {
                fs::rename(&dir, before)?;
                // If it fails, the old one takes its place back.
                fs::rename(tmp, &dir).or_else(|e| fs::rename(before, &dir).and(Err(e)))?;
                Ok(true)
            })
        });
        // Started again, whether or not the update succeeded.
        crate::full::sync(state)?;
        Ok(Json(serde_json::json!({ "updated": updated? })))
    })
    .await
}
fn version(dir: &Path, id: &str) -> Option<String> {
    manifest(dir, id).ok().map(|m| m.version)
}
pub async fn remove(Ax(state): Ax<State>, _: Admin, UrlPath(id): UrlPath<String>) -> Result<StatusCode> {
    blocking(&state, move |state| {
        let (dir, _) = installed(state, &id)?;
        crate::full::stop(state, &id);
        aside(state, |tmp| Ok(fs::rename(&dir, tmp)?))?;
        wipe(state, &id)?;
        state.touch();
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

// ---------- Tools for developers ----------


/// Creates an extension that works, ready to be changed.
pub fn create(dir: &Path) -> std::result::Result<(), String> {
    let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !valid_id(&id) {
        return Err("the name can only contain lowercase letters, digits and hyphens".into());
    }
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    let name = id.replace('-', " ");
    let name = name[..1].to_uppercase() + &name[1..];
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (file, text) in [("extension.json", include_str!("template/extension.json")), ("index.html", include_str!("template/index.html")), ("README.md", include_str!("template/README.md"))] {
        fs::write(dir.join(file), text.replace("NAME", &name)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

const SLOTS: [&str; 6] = ["actions", "viewers", "pages", "topbar", "widgets", "public"];
/// Everything that would stop the extension from working or being accepted. Empty: it is ready.
pub fn review(dir: &Path) -> Vec<String> {
    let id = dir.canonicalize().ok().and_then(|d| Some(d.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
    let m = match manifest(dir, &id) {
        Ok(m) => m,
        Err(e) => return vec![e],
    };
    let mut found = vec![];
    for (value, field) in [(&m.name, "name"), (&m.version, "version"), (&m.description, "description"), (&m.author, "author")] {
        if value.trim().is_empty() {
            found.push(format!("extension.json: fill in “{field}”."));
        }
    }
    let raw: serde_json::Value = fs::read(dir.join("extension.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    let unknown = |found: &mut Vec<String>, v: &serde_json::Value, known: &[&str]| {
        for k in v.as_object().into_iter().flat_map(|o| o.keys()).filter(|k| !known.contains(&k.as_str())) {
            found.push(format!("extension.json: “{k}” does not exist in API 1."));
        }
    };
    unknown(&mut found, &raw, &["api", "name", "version", "description", "author", "permissions", "connections", "background", "contributes", "translations", "server", "script"]);
    unknown(&mut found, &raw["server"], &["command", "paths", "passwords", "signIn"]);
    let places: Vec<&str> = SLOTS.iter().copied().chain(["setup"]).collect();
    unknown(&mut found, &raw["contributes"], &places);
    unknown(&mut found, &raw["contributes"]["setup"], &["title", "entry"]);
    for c in SLOTS.iter().flat_map(|k| raw["contributes"][k].as_array().cloned().unwrap_or_default()) {
        unknown(&mut found, &c, &["id", "title", "entry", "fileTypes", "folders", "icon"]);
        for t in c["fileTypes"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).filter(|t| !t.starts_with('.')) {
            found.push(format!("extension.json: “{t}” must start with a dot, like “.csv”."));
        }
    }
    unknown(&mut found, &raw["background"], &["entry", "every", "on"]);
    for k in raw["connections"].as_array().into_iter().flatten() {
        unknown(&mut found, k, &["id", "title", "description", "example", "secret"]);
        unknown(&mut found, &k["secret"], &["title", "header", "prefix"]);
    }
    let mut m = m;
    let texts: Vec<String> = m.texts().into_iter().map(|t| t.clone()).collect();
    for (language, words) in &m.translations {
        if !["fr", "en"].contains(&language.as_str()) {
            found.push(format!("extension.json: translations only knows “fr” and “en”, not “{language}”."));
        }
        for t in words.keys().filter(|t| !texts.contains(t)) {
            found.push(format!("extension.json: translations translates “{t}”, which is not a text in this file."));
        }
    }
    let script = m.background.as_ref().map(|b| dir.join(&b.entry));
    if let (Some(b), Some(e)) = (&m.background, script.as_deref().and_then(background::read)) {
        found.push(format!("{}: {}", b.entry, e));
    }
    if m.count() == 0 && m.background.is_none() && m.server.is_none() && m.script.is_none() {
        found.push("extension.json: “contributes” is empty, the extension would not appear anywhere.".into());
    }
    let (mut size, mut files, mut dirs) = (0, 0, vec![dir.to_path_buf()]);
    while let Some(d) = dirs.pop() {
        for f in fs::read_dir(d).into_iter().flatten().flatten() {
            let path = f.path();
            if f.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            files += 1;
            size += f.metadata().map_or(0, |m| m.len());
            // Full access is not isolated: nothing will be blocked.
            if !m.is_full() && matches!(path.extension().and_then(|e| e.to_str()), Some("html" | "js" | "mjs" | "css")) {
                let name = path.strip_prefix(dir).unwrap_or(&path).display().to_string();
                let text = fs::read_to_string(&path).unwrap_or_default();
                found.extend(blocked(&text, &m.permissions).into_iter().map(|(line, why)| format!("{name}, line {line}: {why}")));
            }
        }
    }
    if size > MAX_SIZE || files > MAX_FILES {
        found.push("The extension is larger than 20 MB or 500 files.".into());
    }
    found
}
/// What the isolation is certain to block.
fn blocked(text: &str, permissions: &[String]) -> Vec<(usize, String)> {
    const OUTSIDE: [&str; 9] = ["src=\"http", "src='http", "src=\"//", "from \"http", "from 'http", "import(\"http", "import \"http", "url(http", "url(\"http"];
    const STORAGE: [&str; 4] = ["localStorage.", "sessionStorage.", "document.cookie", "indexedDB."];
    let mut found = vec![];
    for (n, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        if OUTSIDE.iter().any(|p| line.contains(p)) || (line.contains("<link") && line.contains("href=\"http")) {
            found.push((n + 1, "file loaded from another site, it will be blocked. Copy it into the extension.".into()));
        }
        if let Some(s) = STORAGE.iter().find(|s| line.contains(*s)) {
            found.push((n + 1, format!("“{}” is not available in an extension. Use attic.storage.", s.trim_end_matches('.'))));
        }
        for q in ["fetch(\"https://", "fetch('https://", "fetch(`https://"] {
            if let Some((_, rest)) = line.split_once(q) {
                let host: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || ".-:".contains(*c)).collect();
                let need = format!("network:https://{host}");
                if !permissions.contains(&need) {
                    found.push((n + 1, format!("declare “{need}” in permissions, or the call will be blocked.")));
                }
            }
        }
    }
    found
}
