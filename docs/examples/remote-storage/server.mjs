// Keeps an Attic folder and an outside storage alike. Contents stay outside until someone opens them.
import { randomBytes } from "node:crypto";
import { download, fail, items, json as api, serve, store } from "./attic.mjs";
import { S3 } from "./places.mjs";

const EVERY = 60_000, MAX_SEND = 150e6; // A file is sent in one piece, from memory.
// places[id] = { user, settings, folder, files: { path: { id, etag, content } }, error, at }
const db = store("places");
const live = new Map(), busy = new Map();
const place = (id) => { if (!live.has(id)) { live.set(id, new S3(db.data[id].settings)); } return live.get(id); };
const usable = (path) => path.split("/").every((n) => n.trim() === n && n && n !== "." && n !== ".." && Buffer.byteLength(n) < 240 && !/[\\\p{Cc}]/u.test(n));

async function sync(id) {
  const p = db.data[id], out = place(id), { user } = p;
  const there = await out.list(), all = await items(user), at = new Map(all.map((i) => [i.id, i]));
  if (!at.has(p.folder) || at.get(p.folder).trashedAt) fail(409, "Its folder is no longer in your files. Nothing is deleted in the storage; restore the folder or remove this storage.");
  /** Where an item is inside the folder; null when outside or in the trash. */
  const where = (i) => { const names = []; for (let x = i; ; x = at.get(x.parentId)) { if (!x || x.trashedAt) return null; if (x.id === p.folder) return names.reverse().join("/"); names.push(x.name); } };
  const remember = (path, item, etag) => { p.files[path] = { id: item.id, etag, content: item.content }; db.save(); };
  const send = async (path, item) => {
    if (item.size > MAX_SEND) throw new Error(`“${item.name}” is over 150 MB: it stays in Attic only.`);
    const etag = await out.put(path, await download(user, item));
    remember(path, item, etag);
    there.set(path, { etag, size: item.size, modified: item.modified });
    await api(user, "POST", "/api/full/remote/sent", { content: item.content, key: `${id}/${path}` });
  };
  const problems = [], attempt = async (f) => { try { await f(); } catch (e) { problems.push(e.message); } };

  // 1. What happened in Attic.
  for (const [path, f] of Object.entries(p.files)) await attempt(async () => {
    const item = at.get(f.id), now = there.get(path);
    // Erased for good in Attic. While it is only in the trash, the storage keeps it.
    if (!item) { if (now?.etag === f.etag) { await out.remove(path); there.delete(path); } delete p.files[path]; db.save(); return; }
    const to = where(item);
    if (to === null) return;
    if (item.content !== f.content && now?.etag === f.etag) { await send(path, item); }
    if (to !== path && now && !there.has(to) && !p.files[to]) {
      const etag = await out.copy(path, to); // The old one only goes once the new one is there.
      remember(to, item, etag); there.set(to, { ...now, etag }); delete p.files[path]; db.save();
      await api(user, "POST", "/api/full/remote/sent", { content: item.content, key: `${id}/${to}` });
      await out.remove(path); there.delete(path);
    }
  });
  const mine = new Set(Object.values(p.files).map((f) => f.id));
  for (const i of all) if (!i.folder && !mine.has(i.id)) await attempt(async () => { const path = where(i); if (path && !there.has(path)) await send(path, i); });

  // 2. What happened outside.
  const folders = new Map(all.filter((i) => i.folder).map((i) => [where(i), i.id]));
  const folder = async (path) => {
    if (!path) return p.folder;
    if (!folders.has(path)) { const cut = path.lastIndexOf("/"); folders.set(path, (await api(user, "POST", "/api/folders", { name: path.slice(cut + 1), parentId: await folder(path.slice(0, Math.max(0, cut))) })).id); }
    return folders.get(path);
  };
  for (const [path, r] of there) await attempt(async () => {
    const f = p.files[path], key = `${id}/${path}`, modified = r.modified || Date.now();
    if (!f) { if (usable(path)) remember(path, await api(user, "POST", "/api/full/remote", { name: path.split("/").pop(), parentId: await folder(path.slice(0, Math.max(0, path.lastIndexOf("/")))), size: r.size, modified, key }), r.etag); }
    // Changed on both sides: the outside one is shown, Attic's stays in the file's history.
    else if (f.etag !== r.etag && at.has(f.id) && !at.get(f.id).trashedAt) remember(path, await api(user, "POST", "/api/full/remote", { id: f.id, size: r.size, modified, key }), r.etag);
  });
  for (const [path, f] of Object.entries(p.files)) if (!there.has(path)) await attempt(async () => {
    const item = at.get(f.id);
    if (item && !item.trashedAt && item.content === f.content) await api(user, "POST", "/api/items", { action: "trash", ids: [f.id] });
    delete p.files[path]; db.save();
  });
  return problems[0];
}
/** One round at a time for each storage. */
function round(id) {
  if (!busy.has(id)) busy.set(id, sync(id).catch((e) => e.message).then((error) => { if (db.data[id]) { Object.assign(db.data[id], { error: error ?? null, at: Date.now() }); db.save(); } }).finally(() => busy.delete(id)));
  return busy.get(id);
}
setInterval(() => Object.keys(db.data).forEach(round), EVERY);
Object.keys(db.data).forEach(round);

serve(async ({ method, path, headers, user, json }) => {
  if (path === "/attic/file") {
    const { key } = json(), cut = key.indexOf("/"), id = key.slice(0, cut);
    if (db.data[id]?.user !== headers["attic-user"]) return { status: 404 };
    return { status: 200, body: (await place(id).get(key.slice(cut + 1))).body };
  }
  if (!user) return { status: 401 };
  const own = (id) => (Object.hasOwn(db.data, id) && db.data[id].user === user.id ? db.data[id] : fail(404, "This storage no longer exists."));
  switch (`${method} ${path}`) {
    case "GET /places": return { places: Object.entries(db.data).filter(([, p]) => p.user === user.id).map(([id, p]) => ({ id, name: p.name, folder: p.folder, files: Object.keys(p.files).length, error: p.error, at: p.at })) };
    case "POST /places": {
      const { name, ...settings } = json();
      if (!String(name ?? "").trim()) fail(400, "Give this storage a name.");
      if (!/^https:|^http:\/\/(localhost|127\.0\.0\.1)[:/]/.test(settings.endpoint)) fail(400, "The storage address must start with https://.");
      await new S3(settings).list(); // Says right away what is wrong.
      const folder = await api(user.id, "POST", "/api/folders", { name, parentId: null }), id = randomBytes(8).toString("hex");
      db.data[id] = { user: user.id, name: folder.name, settings, folder: folder.id, files: {}, error: null, at: 0 }; db.save();
      await round(id);
      return { id };
    }
    case "POST /sync": { const { id } = json(); own(id); await busy.get(id); await round(id); return { error: own(id).error }; }
    case "POST /remove": {
      const { id } = json(), p = own(id);
      await busy.get(id);
      // The folder only showed what is outside: it goes to the trash, the storage is not touched.
      await api(user.id, "POST", "/api/items", { action: "trash", ids: [p.folder] }).catch(() => {});
      delete db.data[id]; live.delete(id); db.save();
      return {};
    }
  }
});
