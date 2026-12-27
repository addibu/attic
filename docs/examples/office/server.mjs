// A WOPI host: the office server reads and saves Attic's files through these addresses.
import { randomBytes } from "node:crypto";
import { call, fail, items, serve, store, upload } from "./attic.mjs";

const conf = store("config", { office: "", attic: "" });
/** What each open document may do. Kept in memory: after a restart, people open their document again. */
const tokens = new Map();
/** Shared by everyone editing the same file. */
const locks = new Map();
const LIFE = 10 * 3_600_000, LOCK = 30 * 60_000;

/** The office server says which address opens which kind of file. */
async function address(office, name) {
  const r = await fetch(`${office}/hosting/discovery`, { signal: AbortSignal.timeout(10_000) }).catch(() => null);
  if (!r?.ok) fail(502, "The office server is not responding.");
  const actions = [...(await r.text()).matchAll(/<action\s([^>]*)>/g)].map(([, a]) => Object.fromEntries([...a.matchAll(/([\w-]+)="([^"]*)"/g)].map(([, k, v]) => [k, v.replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&amp;", "&")])));
  const ext = name.toLowerCase().split(".").pop(), found = ["edit", "view"].map((n) => actions.find((a) => a.ext === ext && a.name === n)).find(Boolean);
  if (!found) fail(415, "The office server does not open this type of file.");
  return found.urlsrc.replace(/<[^>]*>/g, ""); // Optional parts, that we don't use.
}
async function find(user, id) {
  const item = (await items(user)).find((i) => i.id === id && !i.folder && !i.trashedAt);
  if (!item) fail(404, "This file no longer exists.");
  return item;
}

async function wopi({ method, path, query, headers, body }) {
  const [, , , id, contents] = path.split("/"), t = tokens.get(query.get("access_token"));
  if (!t || t.id !== id || t.end < Date.now()) return { status: 401 };
  const item = await find(t.user, id), write = item.role !== "read", op = headers["x-wopi-override"];
  const lock = locks.get(id)?.end > Date.now() ? locks.get(id).value : "", given = headers["x-wopi-lock"] ?? "";
  const conflict = { status: 409, headers: { "X-WOPI-Lock": lock } };
  if (method === "GET" && contents) return { status: 200, headers: { "Content-Type": "application/octet-stream", "X-WOPI-ItemVersion": item.content }, body: (await call(t.user, "GET", `/api/files/${id}?v=${item.content}`)).body };
  if (method === "GET") return { BaseFileName: item.name, Size: item.size, Version: item.content, LastModifiedTime: new Date(item.modified).toISOString(), OwnerId: item.owner ?? t.user, UserId: t.user, UserFriendlyName: t.name,
    UserCanWrite: write, ReadOnly: !write, SupportsUpdate: true, SupportsLocks: true, SupportsGetLock: true, UserCanNotWriteRelative: true, PostMessageOrigin: conf.data.attic };
  if (!write) return { status: 401 };
  if (contents) {
    if (lock !== given && lock) return conflict;
    // Some office servers say which version they started from: if the file has changed since, it asks the person.
    const from = headers["x-cool-wopi-timestamp"] ?? headers["x-lool-wopi-timestamp"];
    if (from && Date.parse(from) !== item.modified) return { status: 409, headers: { "Content-Type": "application/json" }, body: '{"COOLStatusCode":1010}' };
    const saved = await upload(t.user, { name: item.name, parentId: item.parentId, replace: id }, body);
    return { status: 200, headers: { "Content-Type": "application/json", "X-WOPI-ItemVersion": saved.content }, body: JSON.stringify({ LastModifiedTime: new Date(saved.modified).toISOString() }) };
  }
  const old = headers["x-wopi-oldlock"], hold = () => { locks.set(id, { value: given, end: Date.now() + LOCK }); return { status: 200 }; };
  switch (op) {
    case "LOCK": return lock && lock !== (old ?? given) ? conflict : hold();
    case "REFRESH_LOCK": return lock !== given ? conflict : hold();
    case "GET_LOCK": return { status: 200, headers: { "X-WOPI-Lock": lock } };
    case "UNLOCK": if (lock !== given) return conflict; locks.delete(id); return { status: 200 };
    default: return { status: 501 };
  }
}

serve(async (r) => {
  if (r.path.startsWith("/wopi/files/")) return wopi(r);
  if (!r.user) return { status: 401 };
  if (r.path === "/open") {
    const { office, attic } = conf.data;
    if (!office) fail(503, "The person who manages Attic must first enter the office server (Office page).");
    const item = await find(r.user.id, r.query.get("id")), token = randomBytes(32).toString("base64url"), url = new URL(await address(office, item.name));
    for (const [k, t] of tokens) if (t.end < Date.now()) tokens.delete(k);
    tokens.set(token, { user: r.user.id, name: r.user.name, id: item.id, end: Date.now() + LIFE });
    url.searchParams.set("WOPISrc", `${attic}/apps/office/wopi/files/${item.id}`);
    url.searchParams.set("lang", "fr");
    return { url: url.href, token, ttl: Date.now() + LIFE };
  }
  if (r.path === "/config") {
    if (!r.user.admin) fail(403, "Only for the person who manages Attic.");
    if (r.method === "POST") {
      const n = r.json(), clean = (u) => { const { protocol, origin, pathname } = new URL(u); if (!/^https?:$/.test(protocol)) fail(400, "An address starts with https:// or http://."); return origin + pathname.replace(/\/$/, ""); };
      const next = { office: clean(n.office), attic: clean(n.attic) };
      await address(next.office, "test.docx");
      Object.assign(conf.data, next); conf.save();
    }
    return conf.data;
  }
});
