//! Background tasks: one JavaScript file per extension, run by the server even when nobody is around.
//! The engine (QuickJS) gives no access to the disk, the network or the system: everything goes through `Caller`.
use crate::{Error, Result, State, auth::User, extensions::Manifest, host::Caller, items, now};
use base64::{Engine, prelude::BASE64_STANDARD};
use rquickjs::{CatchResultExt, Context, Ctx, Function, Promise, Runtime};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fs,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

const MEMORY: usize = 128_000_000;
/// Total time allowed for one run, network calls included.
const PATIENCE: Duration = Duration::from_secs(60);
/// Someone is waiting for the answer.
pub const QUICK: Duration = Duration::from_secs(15);
/// Files shown at once.
const BATCH: usize = 100;
const PRELUDE: &str = include_str!("background.js");

fn text_of(bytes: Vec<u8>) -> String {
    // Many old files and old sites are not in UTF-8.
    String::from_utf8(bytes).unwrap_or_else(|e| e.into_bytes().into_iter().map(char::from).collect())
}
/// Prepares the engine, loads the script and hands over to `work`.
fn engine<T>(script: &str, patience: Duration, host: impl Fn(&str, Vec<Value>) -> Result<Value> + 'static, work: impl FnOnce(&Ctx) -> std::result::Result<T, String>) -> std::result::Result<T, String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_memory_limit(MEMORY);
    runtime.set_max_stack_size(512 * 1024);
    let end = Instant::now() + patience;
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > end)));
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    let done = context.with(|ctx| {
        let call = move |method: String, args: String| -> String {
            let args: Vec<Value> = serde_json::from_str(&args).unwrap_or_default();
            let first = || args.first().and_then(Value::as_str).unwrap_or_default().to_owned();
            match method.as_str() {
                "text.encode" => return BASE64_STANDARD.encode(first()),
                "text.decode" => return text_of(BASE64_STANDARD.decode(first()).unwrap_or_default()),
                _ => {}
            }
            match host(&method, args) {
                Ok(value) => json!({ "value": value }),
                Err(e) => json!({ "error": e.1 }),
            }
            .to_string()
        };
        let say = |e: rquickjs::CaughtError| match e {
            rquickjs::CaughtError::Exception(x) => format!("{}{}", x.message().unwrap_or_default(), x.stack().and_then(|s| s.lines().next().map(|l| format!(" ({})", l.trim()))).unwrap_or_default()),
            other => other.to_string(),
        };
        let host = Function::new(ctx.clone(), call).catch(&ctx).map_err(say)?;
        ctx.globals().set("__host", host).catch(&ctx).map_err(say)?;
        ctx.eval::<(), _>(PRELUDE).catch(&ctx).map_err(say)?;
        ctx.eval::<(), _>(script).catch(&ctx).map_err(say)?;
        if !ctx.eval::<bool, _>("__ready()").catch(&ctx).map_err(say)? {
            return Err("the script does not call attic.background(…)".into());
        }
        work(&ctx)
    });
    if Instant::now() > end { Err(format!("stopped: it runs for more than {} seconds", patience.as_secs())) } else { done }
}
/// What would stop this script from starting, for the developers' tool.
pub fn problem(script: &str) -> Option<String> {
    engine(script, Duration::from_secs(5), |m, _| if m == "log" { Ok(Value::Null) } else { Err(Error::missing()) }, |_| Ok(())).err()
}

/// Runs the background task and returns its answer. Blocking.
pub fn run(c: Caller, event: &Value, patience: Duration) -> std::result::Result<Value, String> {
    let entry = c.manifest.background.as_ref().map(|b| b.entry.clone()).ok_or("no background task")?;
    let script = fs::read_to_string(c.state.extensions.join(&c.id).join(entry)).map_err(|_| "the script can’t be found")?;
    let mine = Rc::new(RefCell::new(vec![]));
    let watches = c.manifest.background.as_ref().is_some_and(|b| b.on.iter().any(|o| o == "files"));
    let (state, who) = (c.state.clone(), (c.user.id.clone(), c.id.clone()));
    let made = mine.clone();
    let host = move |method: &str, args: Vec<Value>| {
        if method == "log" {
            println!("[{}] {}", c.id, args.first().and_then(Value::as_str).unwrap_or_default().chars().take(2000).collect::<String>());
            return Ok(Value::Null);
        }
        c.call_files(method, &args, &mut made.borrow_mut())
    };
    let event = event.to_string();
    let done = engine(&script, patience, host, |ctx| {
        let started: rquickjs::Result<String> = (|| ctx.globals().get::<_, Function>("__run")?.call::<_, Promise>((event,))?.finish::<String>())();
        let out = match started.catch(ctx) {
            Ok(o) => o,
            Err(rquickjs::CaughtError::Exception(e)) => return Err(e.message().unwrap_or_else(|| "unknown error".into())),
            Err(rquickjs::CaughtError::Error(rquickjs::Error::WouldBlock)) => return Err("it is waiting for a promise that never settles".into()),
            Err(e) => return Err(e.to_string()),
        };
        serde_json::from_str(&out).map_err(|e| e.to_string())
    });
    // What it wrote itself will not wake it up.
    if watches {
        let mut own = state.own.lock().unwrap_or_else(|e| e.into_inner());
        own.extend(mine.borrow_mut().drain(..).map(|item| (who.clone(), item)));
    }
    done
}

/// Follows an extension from now on: what was already there does not count as an arrival.
pub fn enroll(db: &rusqlite::Connection, user: &str, id: &str) -> rusqlite::Result<()> {
    db.execute("INSERT OR IGNORE INTO extension_state (user_id, extension, seen) SELECT ?, ?, COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'arrivals'), 0)", [user, id]).map(|_| ())
}

struct Job {
    user: User,
    id: String,
    manifest: Manifest,
    seen: i64,
    next: i64,
}
/// The background tasks turned on, one per person and per extension.
fn jobs(state: &State) -> Result<Vec<Job>> {
    let found: Vec<(User, String)> = state
        .db()
        .prepare("SELECT u.id, u.name, u.admin, e.id FROM extensions e JOIN users u ON u.id = e.user_id WHERE e.ready")?
        .query_map([], |r| Ok((User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)? }, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut jobs = vec![];
    for (user, id) in found {
        let Ok(manifest) = crate::extensions::allowed(state, &user.id, &id) else { continue };
        if manifest.background.as_ref().is_none_or(|b| b.every.is_none() && b.on.is_empty()) {
            continue;
        }
        let db = state.db();
        enroll(&db, &user.id, &id)?;
        let (seen, next) = db.query_row("SELECT seen, next FROM extension_state WHERE user_id = ? AND extension = ?", [&user.id, &id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        jobs.push(Job { user, id, manifest, seen, next });
    }
    Ok(jobs)
}
/// One round: runs what is due, one after the other. Called every few seconds.
pub async fn tick(state: &State) -> Result<()> {
    let state = state.clone();
    tokio::task::spawn_blocking(move || {
        for j in jobs(&state)? {
            let b = j.manifest.background.as_ref().expect("checked by jobs");
            if b.on.iter().any(|o| o == "files") {
                let (files, seen) = arrived(&state, &j)?;
                if seen > j.seen {
                    // Recorded first: a task that fails does not start over endlessly on the same files.
                    state.db().execute("UPDATE extension_state SET seen = ? WHERE user_id = ? AND extension = ?", params![seen, j.user.id, j.id])?;
                }
                if !files.is_empty() {
                    launch(&state, &j, &json!({ "type": "files", "files": files }))?;
                }
            }
            if let Some(every) = b.every.filter(|_| j.next <= now()) {
                state.db().execute("UPDATE extension_state SET next = ? WHERE user_id = ? AND extension = ?", params![now() + i64::from(every) * 60_000, j.user.id, j.id])?;
                launch(&state, &j, &json!({ "type": "schedule" }))?;
            }
        }
        forget(&state)
    })
    .await
    .map_err(crate::internal)?
}
fn launch(state: &State, j: &Job, event: &Value) -> Result<()> {
    // Read again each time: the person may have turned it off meanwhile.
    let Ok(c) = Caller::open(state, j.user.clone(), &j.id) else { return Ok(()) };
    let error = run(c, event, PATIENCE).err();
    if let Some(e) = &error {
        eprintln!("[{}] background task failed: {}", j.id, e.to_string());
    }
    state.db().execute("UPDATE extension_state SET error = ? WHERE user_id = ? AND extension = ?", params![error, j.user.id, j.id])?;
    Ok(())
}
/// The files that arrived since last time, among those this person can see.
fn arrived(state: &State, j: &Job) -> Result<(Vec<Value>, i64)> {
    let db = state.db();
    let rows: Vec<(i64, String)> =
        db.prepare("SELECT seq, item_id FROM arrivals WHERE seq > ? ORDER BY seq")?.query_map([j.seen], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let (mut files, mut ids, mut last) = (vec![], std::collections::HashSet::new(), j.seen);
    for (seq, id) in rows {
        if files.len() == BATCH {
            break;
        }
        last = seq;
        let mine = state.own.lock().unwrap_or_else(|e| e.into_inner()).remove(&((j.user.id.clone(), j.id.clone()), id.clone()));
        if mine || !ids.insert(id.clone()) {
            continue;
        }
        let Ok(item) = items::readable(&db, &j.user.id, &id) else { continue };
        if items::lineage(&db, &id)?.iter().any(|s| s.trashed) {
            continue;
        }
        files.push(serde_json::to_value(item).map_err(crate::internal)?);
    }
    Ok((files, last))
}
/// Forgets the arrivals that every task has seen.
fn forget(state: &State) -> Result<()> {
    let waiting: Option<i64> = state.db().query_row("SELECT seq FROM arrivals LIMIT 1", [], |r| r.get(0)).optional()?;
    if waiting.is_none() {
        return Ok(());
    }
    let seen = jobs(state)?.iter().filter(|j| j.manifest.background.as_ref().is_some_and(|b| b.on.iter().any(|o| o == "files"))).map(|j| j.seen).min();
    // With no task to notify, there is no point in keeping them.
    state.db().execute("DELETE FROM arrivals WHERE ?1 IS NULL OR seq <= ?1", [seen])?;
    Ok(())
}

pub fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().and_then(|s| problem(&s))
}
