use crate::{Error, Result, State, accounts, auth::User, news, now, random};
use axum::{
    Json,
    extract::{Query, State as Ax},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

const TRASH_DAYS: i64 = 30;

/// What a person can do with an item, from least to most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Read,
    Edit,
    Owner,
}

/// An item as a given person sees it.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    /// Empty at the root, and for what is shared with them without its parent folder.
    pub parent_id: Option<String>,
    pub name: String,
    pub folder: bool,
    pub size: i64,
    pub modified: i64,
    pub added: i64,
    pub trashed_at: Option<i64>,
    pub starred: bool,
    pub role: Role,
    /// Can be renamed, moved and put in the trash.
    pub movable: bool,
    /// Name of the person it belongs to, if it is someone else.
    pub owner: Option<String>,
    /// The person has shared it, directly or through a link.
    pub shared: bool,
    /// Number of previous versions.
    pub versions: i64,
    /// The extension that keeps its content somewhere other than Attic.
    pub remote: Option<String>,
    /// Content on disk; changes with each new version. Absent for a folder.
    pub content: Option<String>,
    pub tags: Vec<String>,
    /// Number of comments.
    pub comments: i64,
    /// Date taken, for a photo that gives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken: Option<i64>,
    #[serde(skip)]
    pub owner_id: String,
    /// In the list, only on request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}
/// `?1` is the person looking; empty for a public link.
const SELECT: &str = "SELECT i.id, i.parent_id, i.name, i.folder, i.size, i.modified, COALESCE(i.added, i.modified), i.trashed_at,
    EXISTS (SELECT 1 FROM stars WHERE item_id = i.id AND user_id = ?1),
    i.owner_id = ?1 AND (EXISTS (SELECT 1 FROM shares WHERE item_id = i.id) OR EXISTS (SELECT 1 FROM group_shares WHERE item_id = i.id) OR EXISTS (SELECT 1 FROM links WHERE item_id = i.id)),
    (SELECT COUNT(*) FROM versions WHERE item_id = i.id), i.content, i.owner_id, i.sha256,
    (SELECT name FROM users WHERE id = i.owner_id AND id <> ?1), i.owner_id = ?1,
    (SELECT group_concat(name, char(31) ORDER BY name) FROM tags WHERE item_id = i.id),
    (SELECT extension FROM remote WHERE content = i.content),
    (SELECT COUNT(*) FROM comments WHERE item_id = i.id), (SELECT taken FROM photos WHERE content = i.content) FROM items i";
fn read(r: &Row) -> rusqlite::Result<Item> {
    let mine: bool = r.get(15)?;
    Ok(Item {
        id: r.get(0)?,
        parent_id: r.get(1)?,
        name: r.get(2)?,
        folder: r.get(3)?,
        size: r.get(4)?,
        modified: r.get(5)?,
        added: r.get(6)?,
        trashed_at: r.get(7)?,
        starred: r.get(8)?,
        shared: r.get(9)?,
        versions: r.get(10)?,
        content: r.get(11)?,
        owner_id: r.get(12)?,
        sha256: r.get(13)?,
        owner: r.get(14)?,
        role: if mine { Role::Owner } else { Role::Read },
        movable: mine,
        remote: r.get(17)?,
        tags: r.get::<_, Option<String>>(16)?.map_or(vec![], |t| t.split('\u{1f}').map(str::to_owned).collect()),
        comments: r.get(18)?,
        taken: r.get(19)?,
    })
}

/// Reads an item WITHOUT checking that the person has a right to it. Everywhere else: `find`.
pub(crate) fn unchecked(db: &Connection, me: &str, id: &str) -> Result<Item> {
    db.prepare_cached(&format!("{SELECT} WHERE i.id = ?2"))?.query_row([me, id], read).optional()?.ok_or_else(Error::missing)
}
/// The item, if this person has access to it. The only way in to the files: "not found"
/// and "forbidden" give the same answer, so as not to reveal what exists.
pub fn find(db: &Connection, me: &str, id: &str) -> Result<Item> {
    let mut item = unchecked(db, me, id)?;
    if item.role == Role::Owner {
        return Ok(item);
    }
    // The widest share wins, whether it is on the item or on a folder above it.
    let (mut own, mut above) = (None, None);
    for (n, step) in lineage(db, id)?.iter().enumerate() {
        let given: Option<bool> = db
            .prepare_cached("SELECT MAX(edit) FROM access WHERE item_id = ? AND user_id = ?")?
            .query_row([&step.id, me], |r| r.get(0))?;
        let given = given.map(|edit| if edit { Role::Edit } else { Role::Read });
        if n == 0 {
            own = given;
        } else {
            above = above.max(given);
            if step.trashed {
                return Err(Error::missing());
            }
        }
    }
    // Put in the trash by its owner, a share disappears. An item deleted
    // INSIDE a shared folder can still be reached, so that it can be undone.
    if above.is_none() && item.trashed_at.is_some() {
        return Err(Error::missing());
    }
    item.role = own.max(above).ok_or_else(Error::missing)?;
    item.movable = above == Some(Role::Edit);
    if above.is_none() {
        item.parent_id = None;
    }
    Ok(item)
}
/// For reading a content: what is in the trash can only be read by its owner.
pub fn readable(db: &Connection, me: &str, id: &str) -> Result<Item> {
    find(db, me, id).and_then(|i| if i.trashed_at.is_some() && i.role != Role::Owner { Err(Error::missing()) } else { Ok(i) })
}
pub fn read_only() -> Error {
    Error::new(StatusCode::FORBIDDEN, "This item is shared with you as read-only.")
}
/// For renaming, moving or deleting.
fn movable(db: &Connection, me: &str, id: &str) -> Result<Item> {
    find(db, me, id).and_then(|i| if i.movable { Ok(i) } else { Err(read_only()) })
}
/// For what only the owner decides: sharing, deleting for good.
pub fn owned(db: &Connection, me: &str, id: &str) -> Result<Item> {
    find(db, me, id).and_then(|i| if i.role == Role::Owner { Ok(i) } else { Err(Error::new(StatusCode::FORBIDDEN, "Only its owner can do that.")) })
}

pub struct Step {
    pub id: String,
    pub trashed: bool,
}
/// The item, then the folders above it, up to the root.
pub fn lineage(db: &Connection, id: &str) -> Result<Vec<Step>> {
    let mut path = vec![];
    let mut next = Some(id.to_owned());
    while let Some(id) = next {
        let (parent, trashed) = db
            .prepare_cached("SELECT parent_id, trashed_at IS NOT NULL FROM items WHERE id = ?")?
            .query_row([&id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
            .ok_or_else(Error::missing)?;
        path.push(Step { id, trashed });
        next = parent;
    }
    Ok(path)
}
/// Contents of a folder already checked, trash excluded. The folder's permissions carry over to them.
pub fn children(db: &Connection, me: &str, folder: &Item) -> Result<Vec<Item>> {
    let mut q = db.prepare_cached(&format!("{SELECT} WHERE i.parent_id = ?2 AND i.trashed_at IS NULL"))?;
    let mut list = q.query_map([me, &folder.id], read)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for i in &mut list {
        i.role = folder.role;
        i.movable = folder.role >= Role::Edit;
    }
    Ok(list)
}
/// A folder something is about to be stored in.
pub struct Place {
    /// Who owns what is stored there.
    pub owner: String,
    /// This folder and those above it.
    pub path: Vec<Step>,
}
pub fn target(db: &Connection, me: &str, parent: Option<&str>) -> Result<Place> {
    let Some(p) = parent else { return Ok(Place { owner: me.into(), path: vec![] }) };
    let folder = find(db, me, p)?;
    let path = lineage(db, p)?;
    if !folder.folder || path.iter().any(|s| s.trashed) {
        return Err(Error::new(StatusCode::CONFLICT, "This folder is no longer available."));
    }
    if folder.role < Role::Edit {
        return Err(Error::new(StatusCode::FORBIDDEN, "This folder is shared with you as read-only."));
    }
    Ok(Place { owner: folder.owner_id, path })
}

pub fn check_name(name: &str) -> Result<&str> {
    let n = name.trim();
    if n.is_empty() || n == "." || n == ".." || n.len() > 255 || n.contains(['/', '\\']) || n.chars().any(char::is_control) {
        return Err(Error::new(StatusCode::BAD_REQUEST, "This name can’t be used."));
    }
    Ok(n)
}
pub const MAX_TAGS: i64 = 50;
fn check_tag(name: &str) -> Result<&str> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 50 || n.contains(',') || n.chars().any(char::is_control) {
        return Err(Error::new(StatusCode::BAD_REQUEST, "A tag is 1 to 50 characters long, without commas."));
    }
    Ok(n)
}
fn taken(db: &Connection, owner: &str, parent: Option<&str>, name: &str, except: &str) -> Result<bool> {
    Ok(db
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM items WHERE owner_id = ? AND parent_id IS ? AND name = ? AND id <> ? AND trashed_at IS NULL)",
        )?
        .query_row(params![owner, parent, name, except], |r| r.get(0))?)
}
/// Adds "(2)", "(3)"… as long as `used` refuses the name.
pub fn free_name(name: &str, mut used: impl FnMut(&str) -> Result<bool>) -> Result<String> {
    if !used(name)? {
        return Ok(name.into());
    }
    let (base, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    for n in 2.. {
        let candidate = format!("{base} ({n}){ext}");
        if !used(&candidate)? {
            return Ok(candidate);
        }
    }
    unreachable!()
}

pub struct New<'a> {
    pub id: &'a str,
    pub parent: Option<&'a str>,
    pub name: &'a str,
    pub modified: i64,
    /// Absent for a folder.
    pub content: Option<Content>,
}
/// A content already stored on disk.
#[derive(Clone)]
pub struct Content {
    pub id: String,
    pub size: i64,
    pub sha256: Option<String>,
}
pub fn insert(db: &Connection, me: &str, n: New) -> Result<Item> {
    let owner = target(db, me, n.parent)?.owner;
    let name = free_name(n.name, |x| taken(db, &owner, n.parent, x, n.id))?;
    let (content, size, sha256) = n.content.map_or((None, 0, None), |c| (Some(c.id), c.size, c.sha256));
    db.execute(
        "INSERT INTO items (id, owner_id, parent_id, name, folder, size, modified, sha256, added, content, author) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![n.id, owner, n.parent, name, content.is_none(), size, n.modified, sha256, now(), content, me],
    )?;
    find(db, me, n.id)
}

pub fn path_of(dir: &Path, id: &str) -> PathBuf {
    dir.join("files").join(&id[..2]).join(id)
}

// ---------- Endpoints ----------

#[derive(Deserialize)]
pub struct Listing {
    /// Adds each file's hash, for synchronisation tools.
    #[serde(default)]
    hashes: bool,
}
/// The whole list. Answers 304, without reading anything, if the browser already has the latest version.
pub async fn list(Ax(state): Ax<State>, user: User, Query(q): Query<Listing>, headers: HeaderMap) -> Result<Response> {
    let tag = format!("\"{}-{}{}\"", user.id, state.revision.load(Ordering::Relaxed), if q.hashes { "h" } else { "" });
    if headers.get(header::IF_NONE_MATCH).is_some_and(|v| v.as_bytes() == tag.as_bytes()) {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    let (mut items, versions, badges, quota, unread) = {
        let db = state.db();
        // Space used by the previous versions of their files.
        let versions: i64 = db.query_row(
            "SELECT COALESCE(SUM(v.size), 0) FROM versions v JOIN items i ON i.id = v.item_id WHERE i.owner_id = ?",
            [&user.id],
            |r| r.get(0),
        )?;
        let badges = db
            .prepare("SELECT s.extension, s.badge FROM extension_state s JOIN extensions e ON e.id = s.extension AND e.user_id = s.user_id WHERE s.user_id = ? AND s.badge > 0")?
            .query_map([&user.id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<HashMap<String, i64>>>()?;
        let quota: Option<i64> = db.query_row("SELECT quota FROM users WHERE id = ?", [&user.id], |r| r.get(0))?;
        (visible(&db, &user.id)?, versions, badges, quota, news::unread(&db, &user.id)?)
    };
    if !q.hashes {
        items.iter_mut().for_each(|i| i.sha256 = None);
    }
    let host = gethostname::gethostname().to_string_lossy().trim_end_matches(".local").to_owned();
    let body = Json(serde_json::json!({
        "items": items,
        "host": host,
        "versions": versions,
        "badges": badges,
        "quota": quota,
        "unread": unread,
        "disk": { "total": fs4::total_space(&state.dir)?, "free": fs4::available_space(&state.dir)? },
    }));
    Ok(([(header::ETAG, tag)], body).into_response())
}

/// Everything this person can see, trash excluded.
pub fn alive(db: &Connection, me: &str) -> Result<Vec<Item>> {
    let all = visible(db, me)?;
    let at: HashMap<&str, &Item> = all.iter().map(|i| (i.id.as_str(), i)).collect();
    let trashed = |i: &Item| {
        let mut next = Some(i);
        while let Some(i) = next {
            if i.trashed_at.is_some() {
                return true;
            }
            next = i.parent_id.as_deref().and_then(|p| at.get(p).copied());
        }
        false
    };
    Ok(all.iter().filter(|i| !trashed(i)).cloned().collect())
}
/// What is at the root: theirs, then what is shared with them. Trash excluded.
pub fn roots(db: &Connection, me: &str) -> Result<(Vec<Item>, Vec<Item>)> {
    let mine = db.prepare_cached(&format!("{SELECT} WHERE i.owner_id = ?1 AND i.parent_id IS NULL AND i.trashed_at IS NULL"))?.query_map([me], read)?.collect::<rusqlite::Result<_>>()?;
    let ids: Vec<String> = db.prepare_cached("SELECT DISTINCT item_id FROM access WHERE user_id = ? ORDER BY item_id")?.query_map([me], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let given = ids.iter().filter_map(|id| readable(db, me, id).ok()).filter(|i| i.role != Role::Owner && i.parent_id.is_none()).collect();
    Ok((mine, given))
}
/// The content of `from` becomes the new version of `to`, and `from` disappears.
/// False, without doing anything, if `from` has a history of its own.
pub fn supersede(state: &State, me: &str, from: &str, to: &str) -> Result<bool> {
    let gone = {
        let mut db = state.db();
        let tx = db.transaction()?;
        let (new, old) = (movable(&tx, me, from)?, find(&tx, me, to)?);
        let Some(content) = new.content.clone().filter(|_| !old.folder) else { return Ok(false) };
        if new.owner_id != old.owner_id || old.role < Role::Edit || new.versions > 0 || new.shared || new.comments > 0 || new.remote.is_some() {
            return Ok(false);
        }
        let mut gone = vec![];
        if new.sha256.is_none() || new.sha256 != old.sha256 {
            tx.execute("UPDATE items SET content = NULL WHERE id = ?", [from])?;
            gone = crate::versions::push(&tx, &state.dir, me, to, &Content { id: content, size: new.size, sha256: new.sha256 }, new.modified)?;
            news::record(&tx, me, "change", to, None)?;
        }
        gone.extend(delete(&tx, from)?);
        tx.commit()?;
        gone
    };
    state.touch();
    erase(state, &gone)?;
    Ok(true)
}
/// This person's items, then those shared with them.
fn visible(db: &Connection, me: &str) -> Result<Vec<Item>> {
    let mut all: Vec<Item> = db.prepare_cached(&format!("{SELECT} WHERE i.owner_id = ?1"))?.query_map([me], read)?.collect::<rusqlite::Result<_>>()?;
    let given: HashMap<String, bool> = db
        .prepare_cached("SELECT item_id, MAX(edit) FROM access WHERE user_id = ? GROUP BY item_id")?
        .query_map([me], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut seen = HashSet::new();
    for id in given.keys() {
        // The owner may belong to the group they share with.
        let mut stack: Vec<Item> = readable(db, me, id).into_iter().filter(|i| i.role != Role::Owner).collect();
        while let Some(i) = stack.pop() {
            // A share inside another one has already been visited.
            if !seen.insert(i.id.clone()) {
                continue;
            }
            if i.folder {
                stack.extend(children(db, me, &i)?.into_iter().map(|mut c| {
                    if given.get(&c.id) == Some(&true) {
                        c.role = c.role.max(Role::Edit);
                    }
                    c
                }));
            }
            all.push(i);
        }
    }
    Ok(all)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    name: String,
    parent_id: Option<String>,
}
pub async fn create_folder(Ax(state): Ax<State>, user: User, Json(f): Json<Folder>) -> Result<Json<Item>> {
    let new = New { id: &random::<16>(), parent: f.parent_id.as_deref(), name: check_name(&f.name)?, modified: now(), content: None };
    let item = {
        let mut db = state.db();
        let tx = db.transaction()?;
        let item = insert(&tx, &user.id, new)?;
        news::record(&tx, &user.id, "add", &item.id, None)?;
        tx.commit()?;
        item
    };
    state.touch();
    Ok(Json(item))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Action {
    Rename { id: String, name: String },
    Star { ids: Vec<String>, starred: bool },
    Trash { ids: Vec<String> },
    Restore { ids: Vec<String> },
    Move {
        ids: Vec<String>,
        parent_id: Option<String>,
        /// Files in the destination folder to be replaced: they go to the trash.
        #[serde(default)]
        replace: Vec<String>,
    },
    Destroy { ids: Vec<String> },
    Tag {
        ids: Vec<String>,
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
    },
}

/// Applies an action entirely or not at all, and returns the items changed.
pub async fn act(Ax(state): Ax<State>, user: User, Json(action): Json<Action>) -> Result<Json<Vec<Item>>> {
    // As in the list: the hash is only sent on request.
    apply(&state, &user.id, action).map(|all| Json(all.into_iter().map(|i| Item { sha256: None, ..i }).collect()))
}
pub fn apply(state: &State, me: &str, action: Action) -> Result<Vec<Item>> {
    let mut db = state.db();
    let tx = db.transaction()?;
    let touched = match action {
        Action::Rename { id, name } => {
            let name = check_name(&name)?;
            let item = movable(&tx, me, &id)?;
            if taken(&tx, &item.owner_id, item.parent_id.as_deref(), name, &id)? {
                return Err(Error::new(StatusCode::CONFLICT, "An item in this folder already has this name."));
            }
            tx.execute("UPDATE items SET name = ? WHERE id = ?", [name, &id])?;
            if item.name != name {
                news::record(&tx, me, "rename", &id, Some(&item.name))?;
            }
            vec![id]
        }
        Action::Star { ids, starred } => {
            for id in &ids {
                find(&tx, me, id)?;
                tx.execute(if starred { "INSERT OR IGNORE INTO stars VALUES (?, ?)" } else { "DELETE FROM stars WHERE item_id = ? AND user_id = ?" }, [id.as_str(), me])?;
            }
            ids
        }
        Action::Trash { ids } => {
            for id in &ids {
                movable(&tx, me, id)?;
                if tx.execute("UPDATE items SET trashed_at = ? WHERE id = ? AND trashed_at IS NULL", params![now(), id])? > 0 {
                    news::record(&tx, me, "trash", id, None)?;
                }
            }
            ids
        }
        Action::Restore { ids } => {
            // The highest folders first: their contents find their place there again.
            let mut order = ids.iter().map(|id| Ok((lineage(&tx, id)?.len(), id))).collect::<Result<Vec<_>>>()?;
            order.sort();
            for (_, id) in order {
                let item = movable(&tx, me, id)?;
                if item.trashed_at.is_none() {
                    continue;
                }
                // The original folder is itself in the trash: back to the root.
                let parent = item.parent_id.filter(|p| target(&tx, me, Some(p)).is_ok());
                let name = free_name(&item.name, |x| taken(&tx, &item.owner_id, parent.as_deref(), x, id))?;
                tx.execute("UPDATE items SET trashed_at = NULL, parent_id = ?, name = ? WHERE id = ?", params![parent, name, id])?;
                news::record(&tx, me, "restore", id, None)?;
            }
            ids
        }
        Action::Move { mut ids, parent_id, replace } => {
            let place = target(&tx, me, parent_id.as_deref())?;
            for id in &replace {
                let old = movable(&tx, me, id)?;
                if old.folder || old.trashed_at.is_some() || old.parent_id != parent_id || ids.contains(id) {
                    return Err(Error::new(StatusCode::CONFLICT, "This folder has changed in the meantime. Try again."));
                }
                tx.execute("UPDATE items SET trashed_at = ? WHERE id = ?", params![now(), id])?;
            }
            for id in &ids {
                if place.path.iter().any(|p| p.id == *id) {
                    return Err(Error::new(StatusCode::BAD_REQUEST, "A folder can’t be placed inside itself."));
                }
                let item = movable(&tx, me, id)?;
                // Changing owner would also hand over the previous versions and what the folder has in the trash.
                if item.owner_id != place.owner {
                    return Err(Error::new(StatusCode::CONFLICT, "This item doesn’t belong to the same person as this folder. Make a copy instead."));
                }
                let name = free_name(&item.name, |x| taken(&tx, &place.owner, parent_id.as_deref(), x, id))?;
                tx.execute("UPDATE items SET parent_id = ?, name = ? WHERE id = ?", params![parent_id, name, id])?;
                if item.parent_id != parent_id {
                    news::record(&tx, me, "move", id, None)?;
                }
            }
            ids.extend(replace);
            ids
        }
        Action::Tag { ids, add, remove } => {
            for id in &ids {
                if find(&tx, me, id)?.role < Role::Edit {
                    return Err(read_only());
                }
                for t in &remove {
                    tx.execute("DELETE FROM tags WHERE item_id = ? AND name = ?", [id, t.trim()])?;
                }
                for t in &add {
                    tx.execute("INSERT OR IGNORE INTO tags VALUES (?, ?)", [id, check_tag(t)?])?;
                }
                if tx.query_row("SELECT COUNT(*) FROM tags WHERE item_id = ?", [id], |r| r.get::<_, i64>(0))? > MAX_TAGS {
                    return Err(Error::new(StatusCode::BAD_REQUEST, "An item can have at most 50 tags."));
                }
            }
            ids
        }
        Action::Destroy { ids } => {
            let mut gone = vec![];
            for id in &ids {
                // A folder in the same request may already have taken it along.
                let item = match owned(&tx, me, id) {
                    Err(e) if e.0 == StatusCode::NOT_FOUND => continue,
                    found => found?,
                };
                if item.trashed_at.is_none() {
                    return Err(Error::new(StatusCode::CONFLICT, "Move this item to the trash first."));
                }
                gone.extend(delete(&tx, id)?);
            }
            tx.commit()?;
            drop(db);
            state.touch();
            erase(state, &gone)?;
            return Ok(vec![]);
        }
    };
    let items = touched.iter().map(|id| find(&tx, me, id)).collect::<Result<_>>()?;
    tx.commit()?;
    state.touch();
    Ok(items)
}

/// Removes an item and its contents from the database; returns the contents to delete from disk.
pub fn delete(db: &Connection, id: &str) -> Result<Vec<String>> {
    let all: Vec<String> = db
        .prepare_cached(
            "WITH RECURSIVE t(id, depth) AS (SELECT id, 0 FROM items WHERE id = ?1
               UNION ALL SELECT i.id, depth + 1 FROM items i JOIN t ON i.parent_id = t.id)
             SELECT id FROM t ORDER BY depth DESC",
        )?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    // From the deepest to the highest: SQLite limits cascading deletions to 1000 levels.
    let mut gone = vec![];
    for id in all {
        let contents: Vec<String> = db
            .prepare_cached("SELECT content FROM items WHERE id = ?1 AND content IS NOT NULL UNION ALL SELECT id FROM versions WHERE item_id = ?1")?
            .query_map([&id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        db.prepare_cached("DELETE FROM items WHERE id = ?")?.execute([&id])?;
        gone.extend(contents);
    }
    loosen(db, &gone)?;
    Ok(gone)
}
/// Notes contents to delete. To be passed on to `erase` once the transaction is committed.
pub fn loosen(db: &Connection, contents: &[String]) -> Result<()> {
    for id in contents {
        db.prepare_cached("INSERT INTO loose VALUES (?)")?.execute([id])?;
    }
    Ok(())
}
/// Deletes from disk the contents noted in `loose`. Those that resist will be dealt with at the next start.
pub fn erase(state: &State, ids: &[String]) -> Result<()> {
    let mut done = vec![];
    for id in ids {
        let _ = std::fs::remove_file(crate::thumbs::path_of(&state.dir, id));
        match std::fs::remove_file(path_of(&state.dir, id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => eprintln!("File {id} not deleted: {e}"),
            _ => done.push(id),
        }
    }
    let mut db = state.db();
    let tx = db.transaction()?;
    for id in done {
        tx.prepare_cached("DELETE FROM loose WHERE id = ?")?.execute([id])?;
        tx.prepare_cached("DELETE FROM remote WHERE content = ?")?.execute([id])?;
        tx.prepare_cached("DELETE FROM photos WHERE content = ?")?.execute([id])?;
    }
    Ok(tx.commit()?)
}
/// On startup: finishes what an interruption cut short.
pub fn sweep(state: &State) -> rusqlite::Result<()> {
    let ids: Vec<String> = state.db().prepare("SELECT id FROM loose")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if let Err(e) = erase(state, &ids) {
        eprintln!("Disk clean-up incomplete: {}", e.1);
    }
    // Files from before the arrival date existed: the one on disk gives it.
    let db = state.db();
    let undated: Vec<String> = db.prepare("SELECT content FROM items WHERE added IS NULL AND folder = 0")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in undated {
        let written = std::fs::metadata(path_of(&state.dir, &id)).and_then(|m| m.modified()).ok();
        if let Some(d) = written.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
            db.execute("UPDATE items SET added = ? WHERE content = ?", params![d.as_millis() as i64, id])?;
        }
    }
    Ok(())
}

/// Empties from the trash what has been there for more than 30 days, and removes what has expired.
pub fn purge(state: &State) -> Result<()> {
    let mut gone = vec![];
    {
        let mut db = state.db();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM links WHERE expires <= ?", [now()])?;
        tx.execute("DELETE FROM invites WHERE expires <= ?", [now()])?;
        tx.execute("DELETE FROM public_pages WHERE expires <= ?", [now()])?;
        news::forget(&tx)?;
        let old: Vec<String> = tx
            .prepare("SELECT id FROM items WHERE trashed_at < ?")?
            .query_map([now() - TRASH_DAYS * 86_400_000], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in old {
            // A folder above may already have taken it along: `delete` then finds nothing.
            gone.extend(delete(&tx, &id)?);
        }
        tx.commit()?;
    }
    if !gone.is_empty() {
        state.touch();
    }
    erase(state, &gone)
}

// ---------- Copying ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Copy {
    pub ids: Vec<String>,
    pub parent_id: Option<String>,
}
/// Copies items, contents included, without their previous versions or their shares.
pub async fn copy(Ax(state): Ax<State>, user: User, Json(c): Json<Copy>) -> Result<Json<Vec<Item>>> {
    // All in a separate task: closing the page does not stop the copy halfway.
    tokio::task::spawn_blocking(move || copy_all(&state, &user.id, &c)).await.map_err(crate::internal)?.map(Json)
}
pub fn copy_all(state: &State, me: &str, c: &Copy) -> Result<Vec<Item>> {
    struct Twin {
        id: String,
        parent: Option<String>,
        from: Item,
        content: Option<Content>,
    }
    let mut twins: Vec<Twin> = vec![];
    {
        let mut db = state.db();
        let owner = target(&db, me, c.parent_id.as_deref())?.owner;
        let mut stack = vec![];
        for id in &c.ids {
            stack.push((c.parent_id.clone(), readable(&db, me, id)?));
        }
        // The list is made before writing: copying a folder into itself does come to an end.
        while let Some((parent, from)) = stack.pop() {
            let id = random::<16>();
            if from.folder {
                stack.extend(children(&db, me, &from)?.into_iter().map(|x| (Some(id.clone()), x)));
            }
            let content = from.content.as_ref().map(|_| Content { id: random::<16>(), size: from.size, sha256: from.sha256.clone() });
            twins.push(Twin { id, parent, from, content });
        }
        let size: i64 = twins.iter().map(|t| t.from.size).sum();
        crate::files::room(state, size as u64)?;
        accounts::allow(&db, &owner, size)?;
        let tx = db.transaction()?;
        loosen(&tx, &twins.iter().filter_map(|t| Some(t.content.as_ref()?.id.clone())).collect::<Vec<_>>())?;
        tx.commit()?;
    }
    let done = (|| {
        for t in &twins {
            let (Some(from), Some(to)) = (&t.from.content, &t.content) else { continue };
            let path = path_of(&state.dir, &to.id);
            std::fs::create_dir_all(path.parent().unwrap())?;
            crate::full::bring_blocking(state, from)?;
            // On disks that allow it, the copy shares the original's space.
            std::fs::copy(path_of(&state.dir, from), &path)?;
            std::fs::File::options().write(true).open(&path)?.sync_all()?;
        }
        let mut db = state.db();
        let tx = db.transaction()?;
        let mut tops = vec![];
        for t in &twins {
            if let Some(c) = &t.content {
                tx.prepare_cached("DELETE FROM loose WHERE id = ?")?.execute([&c.id])?;
            }
            let item = insert(&tx, me, New { id: &t.id, parent: t.parent.as_deref(), name: &t.from.name, modified: t.from.modified, content: t.content.clone() })?;
            tx.prepare_cached("INSERT INTO tags SELECT ?, name FROM tags WHERE item_id = ?")?.execute([&t.id, &t.from.id])?;
            if t.parent == c.parent_id {
                news::record(&tx, me, "add", &t.id, None)?;
            }
            tops.push(Item { tags: t.from.tags.clone(), ..item });
        }
        tx.commit()?;
        Ok(tops)
    })();
    if done.is_err() {
        erase(state, &twins.iter().filter_map(|t| Some(t.content.as_ref()?.id.clone())).collect::<Vec<_>>())?;
    }
    state.touch();
    done
}
