//! What an extension can ask of the server. Pages (through `rpc`) and background tasks all go
//! through `Caller::call`, which checks the person's consent on every request.
use crate::{
    Error, Result, State, auth::User, connections, endpoints,
    extensions::{Manifest, allowed},
    files, hex, internal,
    items::{self, Action, Item},
    now, pages, random, spaces,
};
use axum::{
    Json,
    extract::{Path as UrlPath, State as Ax},
    http::StatusCode,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MAX_VALUE: usize = 1_000_000;
pub const MAX_STORAGE: i64 = 50_000_000;
/// A background task keeps everything in memory.
const MAX_READ: i64 = 20_000_000;

/// An extension acting for a person.
pub struct Caller {
    pub state: State,
    pub user: User,
    pub id: String,
    pub manifest: Manifest,
}
pub fn bad(text: impl Into<String>) -> Error {
    Error(StatusCode::BAD_REQUEST, text.into())
}
/// Argument number `n`; a missing argument counts as `null`.
pub fn arg<T: DeserializeOwned>(args: &[Value], n: usize) -> Result<T> {
    serde_json::from_value(args.get(n).cloned().unwrap_or_default()).map_err(|e| bad(format!("Invalid argument {}: {e}", n + 1)))
}

/// Checks a key and its value before writing them.
pub fn key_value(key: &str, value: Option<&Value>) -> Result<String> {
    if key.is_empty() || key.len() > 200 {
        return Err(bad("A key must be 1 to 200 characters long."));
    }
    let value = value.unwrap_or(&Value::Null).to_string();
    if value.len() > MAX_VALUE {
        return Err(bad("This value is larger than 1 MB. Split it across several keys, or create a file."));
    }
    Ok(value)
}

impl Caller {
    pub fn open(state: &State, user: User, id: &str) -> Result<Self> {
        let manifest = allowed(state, &user.id, id)?;
        Ok(Caller { state: state.clone(), user, id: id.into(), manifest })
    }
    pub fn need(&self, permission: &str) -> Result<()> {
        if self.manifest.permissions.iter().any(|p| p == permission || p == "full") {
            return Ok(());
        }
        Err(Error(StatusCode::FORBIDDEN, format!("Permission “{permission}” is missing from the manifest.")))
    }
    /// Blocking: to be called outside asynchronous tasks.
    pub fn call(&self, method: &str, args: &[Value]) -> Result<Value> {
        let (me, ext) = (self.user.id.as_str(), self.id.as_str());
        match method {
            "storage.get" => {
                let found: Option<String> = self
                    .state
                    .db()
                    .query_row("SELECT value FROM extension_data WHERE user_id = ? AND extension = ? AND key = ?", params![me, ext, arg::<String>(args, 0)?], |r| r.get(0))
                    .optional()?;
                found.map_or(Ok(Value::Null), |v| serde_json::from_str(&v).map_err(internal))
            }
            "storage.set" => {
                let key: String = arg(args, 0)?;
                let value = key_value(&key, args.get(1))?;
                let db = self.state.db();
                let used: i64 = db.query_row(
                    "SELECT COALESCE(SUM(LENGTH(CAST(value AS BLOB))), 0) FROM extension_data WHERE user_id = ? AND extension = ? AND key <> ?",
                    [me, ext, &key],
                    |r| r.get(0),
                )?;
                if used + value.len() as i64 > MAX_STORAGE {
                    return Err(bad("This extension has filled its 50 MB of storage."));
                }
                db.execute("INSERT OR REPLACE INTO extension_data VALUES (?, ?, ?, ?)", params![me, ext, key, value])?;
                Ok(Value::Null)
            }
            "storage.remove" => {
                self.state.db().execute("DELETE FROM extension_data WHERE user_id = ? AND extension = ? AND key = ?", params![me, ext, arg::<String>(args, 0)?])?;
                Ok(Value::Null)
            }
            "storage.list" => {
                let prefix = arg::<Option<String>>(args, 0)?.unwrap_or_default();
                let db = self.state.db();
                let mut q = db.prepare("SELECT key, value FROM extension_data WHERE user_id = ?1 AND extension = ?2 AND substr(key, 1, length(?3)) = ?3 ORDER BY key")?;
                let all = q.query_map([me, ext, &prefix], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<(String, String)>>>()?;
                Ok(all.into_iter().map(|(key, v)| json!({ "key": key, "value": serde_json::from_str::<Value>(&v).unwrap_or_default() })).collect())
            }
            "ui.badge" => {
                let n = arg::<Option<u32>>(args, 0)?.unwrap_or(0).min(9999);
                let changed = self.state.db().execute("UPDATE extension_state SET badge = ?1 WHERE user_id = ?2 AND extension = ?3 AND badge <> ?1", params![n, me, ext])?;
                if changed > 0 {
                    self.state.touch();
                }
                Ok(Value::Null)
            }
            m if m.starts_with("connections.") => {
                self.need("connections")?;
                connections::call(self, m, args)
            }
            m if m.starts_with("publicPages.") => {
                self.need("public")?;
                pages::call(self, m, args)
            }
            m if m.starts_with("spaces.") => {
                self.need("spaces")?;
                spaces::call(self, m, args)
            }
            m if m.starts_with("endpoints.") => {
                self.need("endpoints")?;
                endpoints::call(self, m, args)
            }
            "files.tag" => {
                #[derive(Deserialize, Default)]
                #[serde(default)]
                struct Change {
                    add: Vec<String>,
                    remove: Vec<String>,
                }
                self.need("files:write")?;
                let c: Change = arg(args, 1)?;
                self.act(Action::Tag { ids: arg(args, 0)?, add: c.add, remove: c.remove })
            }
            _ => Err(bad(format!("Unknown method: {method}"))),
        }
    }
    fn act(&self, action: Action) -> Result<Value> {
        items::apply(&self.state, &self.user.id, action).and_then(|l| serde_json::to_value(l).map_err(internal))
    }
    /// The files, for a background task. In a page, the interface answers: it already has the list.
    /// `mine`: what the extension has just written, so as not to wake it up with it.
    pub fn call_files(&self, method: &str, args: &[Value], mine: &mut Vec<String>) -> Result<Value> {
        let me = self.user.id.as_str();
        match method {
            "files.list" | "files.base64" => self.need("files:read")?,
            "files.create" | "files.write" | "files.createFolder" | "files.rename" | "files.move" | "files.trash" => self.need("files:write")?,
            _ => return self.call(method, args),
        }
        let one = |i: Item| serde_json::to_value(i).map_err(internal);
        match method {
            "files.list" => serde_json::to_value(items::alive(&self.state.db(), me)?).map_err(internal),
            "files.base64" => {
                let item = items::readable(&self.state.db(), me, &arg::<String>(args, 0)?)?;
                let content = item.content.ok_or_else(Error::missing)?;
                if item.size > MAX_READ {
                    return Err(bad("A background task can’t read a file larger than 20 MB."));
                }
                crate::full::bring_blocking(&self.state, &content)?;
                Ok(BASE64_STANDARD.encode(std::fs::read(items::path_of(&self.state.dir, &content))?).into())
            }
            "files.create" => {
                let item = self.store(&arg::<String>(args, 0)?, arg::<Option<String>>(args, 2)?.as_deref(), None, &arg::<String>(args, 1)?)?;
                mine.push(item.id.clone());
                one(item)
            }
            "files.write" => {
                let old = items::readable(&self.state.db(), me, &arg::<String>(args, 0)?)?;
                if old.role < items::Role::Edit {
                    return Err(items::read_only());
                }
                mine.push(old.id.clone());
                one(self.store(&old.name, old.parent_id.as_deref(), Some(&old.id), &arg::<String>(args, 1)?)?)
            }
            "files.createFolder" => {
                let (name, parent): (String, Option<String>) = (arg(args, 0)?, arg(args, 1)?);
                let new = items::New { id: &random::<16>(), parent: parent.as_deref(), name: items::check_name(&name)?, modified: now(), content: None };
                let item = items::insert(&self.state.db(), me, new)?;
                self.state.touch();
                one(item)
            }
            "files.rename" => self.act(Action::Rename { id: arg(args, 0)?, name: arg(args, 1)? }),
            "files.move" => self.act(Action::Move { ids: arg(args, 0)?, parent_id: arg(args, 1)?, replace: vec![] }),
            _ => self.act(Action::Trash { ids: arg(args, 0)? }),
        }
    }
    fn store(&self, name: &str, parent: Option<&str>, replace: Option<&str>, base64: &str) -> Result<Item> {
        let data = BASE64_STANDARD.decode(base64).map_err(|_| bad("Invalid content."))?;
        let to = files::Arrival { name: items::check_name(name)?, parent, replace, modified: now() };
        to.check(&self.state.db(), &self.user.id)?;
        files::room(&self.state, data.len() as u64)?;
        let id = random::<16>();
        let partial = files::Partial(self.state.dir.join("uploads").join(&id));
        std::fs::write(&partial.0, &data)?;
        std::fs::File::options().write(true).open(&partial.0)?.sync_all()?;
        let content = items::Content { id, size: data.len() as i64, sha256: Some(hex(&Sha256::digest(&data))) };
        files::arrive(&self.state, &self.user.id, &partial.0, content, &to, |_, _| Ok(()))
    }
}

#[derive(Deserialize)]
pub struct Rpc {
    method: String,
    #[serde(default)]
    args: Vec<Value>,
}
pub async fn rpc(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Json(r): Json<Rpc>) -> Result<Json<Value>> {
    tokio::task::spawn_blocking(move || Caller::open(&state, user, &id)?.call(&r.method, &r.args)).await.map_err(internal)?.map(Json)
}
