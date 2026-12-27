// Talks to Attic from a program. No dependency: copy this file into your extension.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";

const { PORT, ATTIC_URL, ATTIC_TOKEN, ATTIC_DATA } = process.env;
// Attic keeps this pipe open for as long as it runs: never outlive it.
process.stdin.on("end", () => process.exit()).on("error", () => process.exit()).resume();

/** Calls Attic's API as this person (`null`: whoever manages Attic). Throws with a readable sentence. */
export async function call(user, method, url, body, headers = {}) {
  const raw = body === undefined || typeof body === "string" || body instanceof Uint8Array;
  const res = await fetch(ATTIC_URL + url, {
    method, redirect: "manual", body: raw ? body : JSON.stringify(body),
    headers: { Authorization: `Bearer ${ATTIC_TOKEN}`, ...(user && { "Attic-User": user }), ...(!raw && { "Content-Type": "application/json" }), ...headers },
  });
  if (!res.ok) throw Object.assign(new Error((await res.json().catch(() => ({}))).error ?? `Attic answered ${res.status}.`), { status: res.status });
  return res;
}
export const json = async (...a) => { const r = await call(...a); return r.status === 204 ? null : r.json(); };
export const items = async (user) => (await json(user, "GET", "/api/items")).items;
export const download = async (user, item) => Buffer.from(await (await call(user, "GET", `/api/files/${item.id}?v=${item.content}`)).arrayBuffer());
/** Adds a file, or a new version of `replace`. */
export const upload = (user, { name, parentId, replace, modified = Date.now() }, bytes) => {
  const q = new URLSearchParams({ name, modified: String(modified), ...(parentId && { parentId }), ...(replace && { replace }) });
  return json(user, "PUT", `/api/files?${q}`, bytes);
};

/** A JSON file in this extension's own folder, readable by nobody else on the computer. */
export function store(name, start = {}) {
  const file = path.join(ATTIC_DATA, `${name}.json`);
  let data = start;
  try { data = JSON.parse(fs.readFileSync(file, "utf8")); } catch (e) { if (e.code !== "ENOENT") throw e; }
  return { data, save() {
    fs.writeFileSync(`${file}.tmp`, JSON.stringify(data), { mode: 0o600 });
    fs.renameSync(`${file}.tmp`, file); // Never a half-written file.
  } };
}

const MAX_BODY = 100e6;
/**
 * Answers Attic. `handle` receives { method, path, query, headers, user, body, json } and returns
 * { status, headers, body }, any other object (sent as JSON), or nothing (404).
 * `user` is the signed-in person ({ id, name, admin }) or null. Paths under /attic/ only ever come from Attic.
 */
export function serve(handle) {
  http.createServer(async (req, res) => {
    // Other software on this computer can reach this port too: only Attic knows the token.
    if (req.headers["attic-token"] !== ATTIC_TOKEN) return res.writeHead(403).end();
    try {
      const chunks = []; let size = 0;
      for await (const c of req) { if ((size += c.length) > MAX_BODY) return res.writeHead(413).end(); chunks.push(c); }
      const body = Buffer.concat(chunks), h = req.headers, url = new URL(req.url, "http://localhost");
      const user = h["attic-user"] ? { id: h["attic-user"], name: decodeURIComponent(h["attic-name"] ?? ""), admin: h["attic-admin"] === "1" } : null;
      let out = await handle({ method: req.method, path: url.pathname, query: url.searchParams, headers: h, user, body, json: () => JSON.parse(body.toString() || "{}") });
      out ??= { status: 404 };
      if (!("status" in out)) out = { status: 200, headers: { "Content-Type": "application/json" }, body: JSON.stringify(out) };
      res.writeHead(out.status, out.headers ?? {});
      if (out.body instanceof ReadableStream) await pipeline(Readable.fromWeb(out.body), res); else res.end(out.body);
    } catch (e) {
      if (!e.status) console.error(e);
      if (res.headersSent) return res.destroy();
      res.writeHead(e.status ?? 500, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ error: e.message }));
    }
  }).listen(Number(PORT), "127.0.0.1");
}
export const fail = (status, message) => { throw Object.assign(new Error(message), { status }); };
export const redirect = (url, headers = {}) => ({ status: 302, headers: { Location: url, ...headers } });
