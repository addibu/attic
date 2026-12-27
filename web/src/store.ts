// The only file that talks to the Rust server. Keeps a local copy of the file list.
// Computations on this list are in listing.ts.
import { language, t } from "./i18n";
import { useSyncExternalStore } from "react";
import { byId, SHARED } from "./listing";
import type { Item, Kind } from "./types";

/** A sign-in button added by an extension. */
export interface Door { title: string; url: string }
interface Snapshot {
  phase: "loading" | "signup" | "login" | "open" | "unreachable";
  user: string;
  /** Manages this Attic's accounts. */
  admin: boolean;
  machine: string;
  disk: { total: number; free: number };
  /** Bytes used by previous versions. */
  versions: number;
  items: Item[];
  /** Bytes allowed for this account; `null` without a limit. */
  quota: number | null;
  /** Notifications not read yet. */
  unread: number;
  /** Number each extension displays on its button. */
  badges: Record<string, number>;
  /** A phone code is required to sign in. */
  twoFactor: boolean;
  /** Account opened by an extension (SSO, LDAP): its password is not in Attic. */
  outside: boolean;
  doors: Door[];
  /** False when the server has stopped answering. */
  online: boolean;
  /** True when the session closed without being asked to. */
  expired: boolean;
}
let snap: Snapshot = { phase: "loading", user: "", admin: false, machine: "", disk: { total: 0, free: 0 }, versions: 0, items: [], quota: null, unread: 0, badges: {}, twoFactor: false, outside: false, doors: [], online: true, expired: false };
const listeners = new Set<() => void>();
const set = (p: Partial<Snapshot>) => { snap = { ...snap, ...p }; listeners.forEach((l) => l()); };
const subscribe = (l: () => void) => { listeners.add(l); return () => { listeners.delete(l); }; };
export const useAttic = () => useSyncExternalStore(subscribe, () => snap);
export const currentItems = () => snap.items;
export const useItems = () => useSyncExternalStore(subscribe, () => snap.items);

// ---------- Server ----------
const unreachable = t("The server is not responding.");
/** The server did not answer: trying again later makes sense. */
class Unreachable extends Error { constructor() { super(unreachable); } }
/** The server said no. */
class Refused extends Error { constructor(readonly status: number, text: string) { super(text); } }
export const answered = (e: unknown) => e instanceof Refused;
const signedOut = (expired = true) => { tag = ""; set({ phase: "login", items: [], expired }); };

export async function call<T>(method: string, url: string, body?: unknown): Promise<T> {
  const res = await request(method, url, body ? { "Content-Type": "application/json" } : {}, body ? JSON.stringify(body) : undefined);
  return res.status === 204 ? (undefined as T) : res.json();
}
/** Returns the response, or throws an error with a sentence that can be displayed. */
async function request(method: string, url: string, headers: Record<string, string> = {}, body?: string): Promise<Response> {
  let res: Response;
  try { res = await fetch(url, { method, headers: { "Accept-Language": language, ...headers }, body }); } catch { set({ online: false }); throw new Unreachable(); }
  if (!snap.online) set({ online: true });
  if (res.ok || res.status === 304) return res;
  const data = await res.json().catch(() => null);
  if (res.status === 401 && snap.phase === "open") signedOut();
  if (res.status >= 502 && res.status <= 504) throw new Unreachable();
  throw new Refused(res.status, data?.error ?? t`The server refused this request (${res.status}).`);
}

interface Wire extends Omit<Item, "kind" | "modified" | "added" | "trashedAt" | "url"> { folder: boolean; modified: number; added: number; trashedAt: number | null }
const iso = (ms: number) => new Date(ms).toISOString();
const read = ({ folder, ...w }: Wire): Item => ({
  ...w, kind: folder ? "folder" : kindOf(w.name), modified: iso(w.modified), added: iso(w.added), trashedAt: w.trashedAt === null ? null : iso(w.trashedAt),
  parentId: w.owner && !w.parentId ? SHARED : w.parentId, url: `/api/files/${w.id}`,
});
/** Version of the list we have, given by the server. */
let tag = "";
/** Counts our writes, so as not to cover them with a list requested just before. */
let writes = 0;
const merge = (list: Wire[]) => {
  writes++;
  const fresh = new Map(list.map((w) => [w.id, read(w)]));
  const items = snap.items.map((i) => { const f = fresh.get(i.id); fresh.delete(i.id); return f ?? i; });
  set({ items: [...items, ...fresh.values()] });
};

export async function refresh(): Promise<void> {
  const before = writes;
  const res = await request("GET", "/api/items", tag ? { "If-None-Match": tag } : {});
  if (res.status === 304) return;
  const d: { items: Wire[]; host: string; versions: number; quota: number | null; unread: number; badges: Record<string, number>; disk: { total: number; free: number } } = await res.json();
  if (before !== writes) return refresh();
  tag = res.headers.get("ETag") ?? "";
  set({ phase: "open", items: d.items.map(read), machine: d.host, versions: d.versions, quota: d.quota, unread: d.unread, badges: d.badges, disk: d.disk });
}
export async function connect() {
  try {
    const s = await call<{ name: string | null; admin: boolean; twoFactor: boolean; outside: boolean; signIn: Door[]; signup: boolean }>("GET", "/api/session");
    set({ doors: s.signIn });
    if (!s.name) return set({ phase: s.signup ? "signup" : "login" });
    set({ user: s.name, admin: s.admin, twoFactor: s.twoFactor, outside: s.outside });
    await refresh();
  } catch { set({ phase: "unreachable" }); }
}
/** Returns false when the two-factor code is needed too. */
export async function signIn(create: boolean, name: string, password: string, invite?: string, code?: string): Promise<boolean> {
  let s: { name: string; admin: boolean };
  try { s = await call("POST", create ? "/api/signup" : "/api/login", { name, password, invite, code }); }
  catch (e) { if (e instanceof Refused && e.status === 428) return false; throw e; }
  tag = "";
  set({ user: s.name, admin: s.admin, items: [] });
  await connect();
  return true;
}
export async function signOut() { await call("POST", "/api/logout"); signedOut(false); }

export const changePassword = (current: string, next: string) => call<void>("POST", "/api/password", { current, new: next });

// ---------- Two-factor authentication ----------
export interface TwoFactorSetup { secret: string; uri: string; width: number; path: string }
export const startTwoFactor = (password: string) => call<TwoFactorSetup>("POST", "/api/2fa/start", { password });
export const enableTwoFactor = async (password: string, secret: string, code: string) => (await call<{ recovery: string[] }>("POST", "/api/2fa/enable", { password, secret, code })).recovery;
export const disableTwoFactor = (password: string, code: string) => call<void>("POST", "/api/2fa/disable", { password, code });
export const markTwoFactor = (twoFactor: boolean) => set({ twoFactor });

const act = async (body: object) => { const list = await call<Wire[]>("POST", "/api/items", body); merge(list); return list.map(read); };
export const rename = (id: string, name: string) => act({ action: "rename", id, name });
export const star = (ids: string[], starred: boolean) => act({ action: "star", ids, starred });
export const retag = (ids: string[], add: string[], remove: string[]) => act({ action: "tag", ids, add, remove });
export const trash = (ids: string[]) => act({ action: "trash", ids });
export const restore = (ids: string[]) => act({ action: "restore", ids });
export const move = (ids: string[], parentId: string | null, replace: string[] = []) => act({ action: "move", ids, parentId, replace });
/** Undoes a move: the old folder, the replaced files, and the old name if "(2)" had to be added. */
export async function putBack(before: Item[], replaced: string[]) {
  for (const old of before) {
    await move([old.id], old.parentId);
    if (snap.items.find((i) => i.id === old.id)?.name !== old.name) await rename(old.id, old.name);
  }
  if (replaced.length) await restore(replaced);
}
/** Copies items and returns the copies, without what they contain. */
export async function copy(ids: string[], parentId: string | null) {
  const list = await call<Wire[]>("POST", "/api/copies", { ids, parentId });
  merge(list);
  return list.map(read).filter((i) => i.parentId === parentId);
}
export async function destroy(ids: string[]) { await act({ action: "destroy", ids }); await refresh(); }
export async function createFolder(name: string, parentId: string | null) {
  const w = await call<Wire>("POST", "/api/folders", { name: name.normalize("NFC"), parentId });
  merge([w]);
  return read(w);
}

// ---------- Versions ----------
export interface Version { id: string; size: number; modified: number; added: number; author: string | null }
export const history = (i: Item) => call<{ author: string | null; kept: number; versions: Version[] }>("GET", `/api/files/${i.id}/versions`);
export const versionUrl = (i: Item, v: Version) => `/api/files/${i.id}/versions/${v.id}?download=true`;
export const restoreVersion = async (i: Item, v: Version) => merge([await call<Wire>("POST", `/api/files/${i.id}/versions/${v.id}`)]);
export const removeVersion = async (i: Item, v: Version) => { await call("DELETE", `/api/files/${i.id}/versions/${v.id}`); await refresh(); };

// ---------- Accounts and sharing ----------
export interface Person { id: string; name: string; admin: boolean; me: boolean; used?: number; quota?: number | null }
export interface Group { id: string; name: string; members: string[] }
export interface Invite { id: string; expires: number; token?: string }
export interface PublicLink { token: string; created: number; expires: number; locked: boolean }
export interface Sharing { people: { id: string; name: string; edit: boolean }[]; groups: { id: string; name: string; edit: boolean }[]; links: PublicLink[] }
export const people = () => call<Person[]>("GET", "/api/users");
export const removePerson = (id: string) => call<void>("DELETE", `/api/users/${id}`).then(refresh);
export const setQuota = (id: string, quota: number | null) => call<void>("PUT", `/api/users/${id}/quota`, { quota });
export const groups = () => call<Group[]>("GET", "/api/groups");
export const saveGroup = (g: { id?: string; name: string; members: string[] }) =>
  call<unknown>(g.id ? "PUT" : "POST", g.id ? `/api/groups/${g.id}` : "/api/groups", { name: g.name, members: g.members }).then(refresh);
export const removeGroup = (g: Group) => call<void>("DELETE", `/api/groups/${g.id}`).then(refresh);
export const invites = () => call<Invite[]>("GET", "/api/invites");
export const invite = () => call<Invite>("POST", "/api/invites");
export const cancelInvite = (id: string) => call<void>("DELETE", `/api/invites/${id}`);
export const checkInvite = (token: string) => call<void>("POST", "/api/invites/check", { token });
export const sharing = (i: Item) => call<Sharing>("GET", `/api/items/${i.id}/sharing`);
export interface AllShared { people: { item: string; name: string; edit: boolean }[]; links: (PublicLink & { item: string })[] }
export const allShared = () => call<AllShared>("GET", "/api/sharing");
export interface About { version: string; data: string | null }
export const about = () => call<About>("GET", "/api/about");
export interface Device { id: string; device: string | null; seen: number; current: boolean }
export const devices = () => call<Device[]>("GET", "/api/sessions");
export const disconnect = (d: Device) => call<void>("DELETE", `/api/sessions/${d.id}`);
/** `null` removes access. */
export const share = (i: Item, person: string, edit: boolean | null) =>
  (edit === null ? call<void>("DELETE", `/api/items/${i.id}/sharing/${person}`) : call<void>("PUT", `/api/items/${i.id}/sharing/${person}`, { edit })).then(refresh);
export const shareGroup = (i: Item, group: string, edit: boolean | null) =>
  (edit === null ? call<void>("DELETE", `/api/items/${i.id}/groups/${group}`) : call<void>("PUT", `/api/items/${i.id}/groups/${group}`, { edit })).then(refresh);
export const leave = (i: Item) => share(i, "me", null);
export const addLink = async (i: Item, expires: number, password: string) => {
  const link = await call<PublicLink>("POST", `/api/items/${i.id}/links`, { expires, password: password || null });
  await refresh();
  return link;
};
export const removeLink = (l: PublicLink) => call<void>("DELETE", `/api/links/${l.token}`).then(refresh);

// ---------- App passwords ----------
export interface AppPassword { id: string; name: string; created: number; seen: number | null; password?: string }
export const appPasswords = () => call<AppPassword[]>("GET", "/api/passwords");
export const addAppPassword = (name: string) => call<AppPassword>("POST", "/api/passwords", { name });
export const removeAppPassword = (p: AppPassword) => call<void>("DELETE", `/api/passwords/${p.id}`);

// ---------- Activity, comments, notifications ----------
export interface Event { id: number; at: number; actor: string | null; me: boolean; kind: string; itemId: string; name: string; detail: string | null }
export const activity = (item?: string, before?: number) => {
  const q = new URLSearchParams({ ...(item && { item }), ...(before && { before: String(before) }) });
  return call<{ events: Event[]; more: boolean }>("GET", `/api/activity?${q}`);
};
export interface Comment { id: string; author: string; text: string; created: number; removable: boolean }
export const comments = (i: Item) => call<Comment[]>("GET", `/api/items/${i.id}/comments`);
export const addComment = (i: Item, text: string) => call<unknown>("POST", `/api/items/${i.id}/comments`, { text }).then(refresh);
export const removeComment = (c: Comment) => call<void>("DELETE", `/api/comments/${c.id}`).then(refresh);
export interface Notice { id: number; at: number; kind: string; actor: string; itemId: string | null; name: string; detail: string | null; link: string | null; read: boolean }
export const notices = () => call<Notice[]>("GET", "/api/notifications");
export const readNotices = (upto: number) => call<void>("POST", "/api/notifications/read", { upto }).then(refresh);
export const removeNotice = (n: Notice) => call<void>("DELETE", `/api/notifications/${n.id}`).then(refresh);

// ---------- Writing together ----------
export interface Desk { session: string; seat: string; rev: number; text: string }
export const openText = (id: string) => call<Desk>("POST", `/api/files/${id}/edit`);
/** Throws an error; `again` says whether trying the same upload again makes sense. */
export async function sendText(id: string, body: object): Promise<"ok" | "again" | "reopen"> {
  try { await call<void>("PUT", `/api/files/${id}/edit`, body); return "ok"; }
  catch (e) { if (e instanceof Unreachable) return "again"; if (e instanceof Refused && (e.status === 409 || e.status === 400)) return "reopen"; throw e; }
}
export const listenText = (id: string, d: Desk, rev: number) => new EventSource(`/api/files/${id}/edit?${new URLSearchParams({ session: d.session, seat: d.seat, rev: String(rev) })}`);

// ---------- Shares from other Attics ----------
export interface Neighbor { id: string; name: string; folder: boolean; owner: string; host: string; expires: number }
export const neighbors = () => call<Neighbor[]>("GET", "/api/neighbors");
/** Returns `null` when the link asks for a password. */
export async function addNeighbor(link: string, password: string): Promise<string | null> {
  try { return (await call<{ id: string }>("POST", "/api/neighbors", { link, password })).id; }
  catch (e) { if (e instanceof Refused && e.status === 428) return null; throw e; }
}
export const removeNeighbor = (id: string) => call<void>("DELETE", `/api/neighbors/${id}`);
export const unlockNeighbor = (id: string, password: string) => call<void>("POST", `/api/neighbors/${id}`, { password });
export const keepFromNeighbor = async (id: string, item: string) => { const made = await call<{ id: string }>("POST", `/api/neighbors/${id}/keep`, { id: item, parentId: null }); await refresh(); return made.id; };
export const sendElsewhere = (i: Item, to: string) => call<unknown>("POST", `/api/items/${i.id}/send`, { to, here: location.origin + location.pathname }).then(refresh);

export interface Opened { root: Item; owner: string; expires: number; items: Item[] }
/** What a public link, or a share from another Attic, shows. `null`: the password must be given first. */
export const openLink = (token: string) => openAt(`/api/public/${token}`, 401);
export const openNeighbor = (id: string) => openAt(`/api/neighbors/${id}`, 428);
async function openAt(base: string, locked: number): Promise<Opened | null> {
  try {
    const d = await call<{ root: string; owner: string; expires: number; items: Wire[] }>("GET", base);
    const items = d.items.map((w): Item => ({
      ...read({ ...w, added: w.modified, trashedAt: null, starred: false, role: "read", movable: false, owner: null, shared: false, versions: 0, comments: 0, tags: [] }), url: `${base}/files/${w.id}`, query: `name=${encodeURIComponent(w.name)}&`,
    }));
    return { ...d, items, root: byId(items, d.root)! };
  } catch (e) { if (e instanceof Refused && e.status === locked) return null; throw e; }
}
export const unlockLink = (token: string, password: string) => call<void>("POST", `/api/public/${token}`, { password });

// ---------- Uploads ----------
/** Beyond this, the upload uses the tus protocol: it resumes where it was after an interruption. */
const SMALL = 5e6;
/** Small enough to get through HTTPS proxies that limit the size of a request. */
const CHUNK = 50e6;
const TUS = { "Tus-Resumable": "1.0.0" };
export interface Pending { id: string; name: string; parentId: string | null; modified: number; size: number; received: number; active: boolean }
export const pendingUploads = () => call<Pending[]>("GET", "/api/uploads");
export const dropUpload = (url: string) => request("DELETE", url, TUS);
export const uploadUrl = (p: Pending) => `/api/uploads/${p.id}`;
export const samePending = (p: Pending, file: File, parentId: string | null) =>
  p.name === file.name.normalize("NFC") && p.size === file.size && p.modified === file.lastModified && p.parentId === parentId;

/** fetch does not report an upload's progress; XMLHttpRequest does. */
const push = (method: string, url: string, headers: Record<string, string>, body: Blob, progress: (bytes: number) => void, signal?: AbortSignal) => new Promise<XMLHttpRequest>((ok, fail) => {
  const x = new XMLHttpRequest();
  // After the device sleeps, a connection may stay open with nothing going through.
  let quiet = 0;
  const watch = () => { clearTimeout(quiet); quiet = window.setTimeout(() => x.abort(), 60_000); };
  x.open(method, url);
  Object.entries({ "Accept-Language": language, ...headers }).forEach(([k, v]) => x.setRequestHeader(k, v));
  x.upload.onprogress = (e) => { watch(); progress(e.loaded); };
  signal?.addEventListener("abort", () => x.abort());
  x.onabort = x.onerror = () => fail(new Unreachable());
  x.onloadend = () => clearTimeout(quiet);
  x.onload = () => {
    if (x.status < 300) return ok(x);
    if (x.status === 401) signedOut();
    let text: string | undefined;
    try { text = JSON.parse(x.responseText).error; } catch { /* a response from a proxy, not from Attic */ }
    fail(x.status >= 502 && x.status <= 504 ? new Unreachable() : new Refused(x.status, text ?? unreachable));
  };
  watch();
  x.send(body);
});
/** Waits before trying again, for less time if the network comes back. */
const pause = (tries: number, signal?: AbortSignal) => new Promise<void>((ok) => {
  const done = () => { clearTimeout(t); removeEventListener("online", done); ok(); };
  const t = setTimeout(done, Math.min(15_000, 1000 * 2 ** tries));
  addEventListener("online", done);
  signal?.addEventListener("abort", done);
});

export interface UploadOptions {
  progress?: (pct: number) => void;
  /** True while waiting for the server to come back. */
  waiting?: (on: boolean) => void;
  signal?: AbortSignal;
  /** File this is the new version of. */
  replace?: string;
  /** Address of an upload started earlier. */
  resume?: string;
  started?: (url: string) => void;
}
/** Uploads a file. An interruption does not stop it: it waits, then resumes. */
export async function upload(file: File, parentId: string | null, o: UploadOptions = {}): Promise<Item> {
  // Checked here too: the server cuts an upload that is too large, and the browser then loses its explanation.
  if (!o.resume && file.size + 100e6 > snap.disk.free) throw new Error(t("There is not enough space left on the disk."));
  const attempt = file.size > SMALL || o.resume ? inPieces(file, parentId, o) : atOnce(file, parentId, o);
  for (let tries = 0; ; tries++) {
    try {
      const item = await attempt(() => { tries = 0; o.waiting?.(false); });
      return item;
    } catch (e) {
      if (o.signal?.aborted) throw new Error(t("Upload cancelled."));
      if (!(e instanceof Unreachable)) throw e;
      o.waiting?.(true);
      await pause(tries, o.signal);
      if (o.signal?.aborted) throw new Error(t("Upload cancelled."));
    }
  }
}
type Attempt = (alive: () => void) => Promise<Item>;

function atOnce(file: File, parentId: string | null, { progress, signal, replace }: UploadOptions): Attempt {
  const before = new Map(snap.items.map((i) => [i.id, i.content]));
  let again = false;
  const q = new URLSearchParams({ name: file.name.normalize("NFC"), modified: String(file.lastModified) });
  if (parentId) q.set("parentId", parentId);
  if (replace) q.set("replace", replace);
  return async (alive) => {
    if (again) {
      // The file may have arrived and only the response been lost: don't create a second one.
      await refresh();
      const there = snap.items.find((i) => i.size === file.size && Date.parse(i.modified) === file.lastModified && i.kind !== "folder"
        && (i.id === replace || i.parentId === parentId) && before.get(i.id) !== i.content);
      if (there) return there;
    }
    again = true;
    const x = await push("PUT", `/api/files?${q}`, {}, file, (n) => { alive(); progress?.(file.size ? (n / file.size) * 100 : 0); }, signal);
    const w: Wire = JSON.parse(x.responseText);
    merge([w]);
    return read(w);
  };
}

const b64 = (t: string) => btoa(String.fromCharCode(...new TextEncoder().encode(t)));
function inPieces(file: File, parentId: string | null, { progress, signal, replace, resume, started }: UploadOptions): Attempt {
  let url = resume;
  let first = true;
  const arrived = async (id: string) => {
    await refresh();
    const item = byId(snap.items, id);
    if (!item) throw new Error(t("This file arrived, but it has already been moved or deleted."));
    return item;
  };
  return async (alive) => {
    // The announcement may have arrived without the response reaching us.
    if (!url && !first) url = (await pendingUploads()).filter((p) => !p.active && samePending(p, file, parentId)).map(uploadUrl)[0];
    first = false;
    let at = 0;
    if (url) {
      const res = await request("HEAD", url, TUS).catch((e: Error) => { if (e instanceof Refused && e.status === 404) return null; throw e; });
      if (!res) url = undefined;
      else {
        const item = res.headers.get("Attic-Item");
        if (item) return arrived(item);
        at = Number(res.headers.get("Upload-Offset"));
      }
    }
    if (!url) {
      const meta = { filename: file.name.normalize("NFC"), modified: String(file.lastModified), ...(parentId && { parentId }), ...(replace && { replace }) };
      const res = await request("POST", "/api/uploads", { ...TUS, "Upload-Length": String(file.size), "Upload-Metadata": Object.entries(meta).map(([k, v]) => `${k} ${b64(v)}`).join() });
      url = res.headers.get("Location")!;
    }
    started?.(url);
    for (;;) {
      alive();
      progress?.((at / file.size) * 100);
      const x = await push("PATCH", url, { ...TUS, "Upload-Offset": String(at), "Content-Type": "application/offset+octet-stream" },
        file.slice(at, at + CHUNK), (n) => { alive(); progress?.(((at + n) / file.size) * 100); }, signal);
      const item = x.getResponseHeader("Attic-Item");
      if (item) return arrived(item);
      at = Number(x.getResponseHeader("Upload-Offset"));
    }
  };
}

// The address changes with the content: a new version shows right away.
export const fileUrl = (i: Item) => `${i.url}?${i.query ?? ""}v=${i.content}`;
export const thumbUrl = (i: Item) => `${i.url}/thumbnail?v=${i.content}`;
export function save(url: string) {
  const a = document.createElement("a");
  a.href = url;
  a.download = "";
  a.click();
}
export function download(list: Item[], failed: (text: string) => void, archive = "/api/archive") {
  if (list.length === 1 && list[0].kind !== "folder") return save(`${list[0].url}?${list[0].query ?? ""}download=true`);
  // A form rather than an address: thousands of ids would not fit in one.
  document.getElementById("archive")?.remove();
  const box = document.body.appendChild(Object.assign(document.createElement("div"), { id: "archive", hidden: true }));
  const frame = box.appendChild(Object.assign(document.createElement("iframe"), { name: "archive" }));
  const form = box.appendChild(Object.assign(document.createElement("form"), { method: "POST", action: archive, target: "archive" }));
  form.append(Object.assign(document.createElement("input"), { name: "ids", value: list.map((i) => i.id).join() }));
  // A successful download loads nothing into the frame; an error does.
  frame.onload = () => { if (frame.contentDocument?.URL !== "about:blank") failed(t("The download failed. Try again.")); };
  form.submit();
}

const EXT: [RegExp, Kind][] = [
  [/\.(jpe?g|png|gif|webp|avif|heic|bmp|svg|tiff?)$/i, "image"],
  [/\.(mp4|mkv|mov|webm|avi)$/i, "video"],
  [/\.(mp3|flac|ogg|wav|m4a|opus)$/i, "audio"],
  [/\.pdf$/i, "pdf"],
  [/\.(ods|xlsx?|csv)$/i, "spreadsheet"],
  [/\.(odp|pptx?)$/i, "presentation"],
  [/\.(zip|tar|gz|zst|7z|rar|tgz)$/i, "archive"],
];
const kindOf = (name: string): Kind => EXT.find(([r]) => r.test(name))?.[1] ?? "document";
