// What full access allows, and what it must never open to anyone else.
// From `server`, after `cargo build --release`: node --test tests/full.mjs
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "attic-full-")), exts = path.join(dir, "ext"), mine = path.join(exts, "trial");
let base, port, admin, guest, server;
const req = (method, url, { body, headers, as } = {}) => fetch(base + url, { method, redirect: "manual", body: body && JSON.stringify(body), headers: { ...(as && { Cookie: as }), ...(body && { "Content-Type": "application/json" }), ...headers } });
const until = async (what, f) => { for (const end = Date.now() + 10_000; ;) { const v = await f().catch(() => null); if (v) return v; if (Date.now() > end) assert.fail(what); await new Promise((r) => setTimeout(r, 100)); } };
const jar = (r) => r.headers.getSetCookie()[0].split(";")[0];
const start = async () => {
  server = spawn(path.resolve("target/release/attic"), { env: { ...process.env, ATTIC_DATA_DIR: path.join(dir, "d"), ATTIC_ADDRESS: `127.0.0.1:${port}`, ATTIC_EXTENSIONS: exts }, stdio: "ignore" });
  await until("server", () => fetch(base));
};
const stop = async (signal) => { const gone = new Promise((r) => server.on("exit", r)); server.kill(signal); await gone; };
const enable = (enabled, as = admin) => req("POST", "/api/extensions/trial", { as, body: { enabled, permissions: ["full"] } });
const echo = async (options) => (await req("GET", "/apps/trial/echo", options)).json();
/** Sent as is: `fetch` would tidy the path first. */
const raw = (target) => new Promise((ok, no) => http.get({ host: "127.0.0.1", port, path: target, headers: { Cookie: admin } }, (r) => { r.resume(); ok(r.statusCode); }).on("error", no));

before(async () => {
  fs.mkdirSync(mine, { recursive: true });
  fs.writeFileSync(path.join(mine, "extension.json"), JSON.stringify({ api: 1, name: "Trial", version: "1", description: "d", author: "a", permissions: ["full"], server: { command: ["node", "s.mjs"], paths: ["/trial-root"] }, script: "in-the-page.js" }));
  fs.writeFileSync(path.join(mine, "in-the-page.js"), "globalThis.trial = 1;");
  fs.writeFileSync(path.join(mine, "s.mjs"), `
    import http from "node:http"; import { createHash } from "node:crypto";
    process.stdin.on("end", () => process.exit()).resume();
    http.createServer((q, s) => {
      if (q.url === "/stop") process.exit(3);
      s.setHeader("Content-Type", "application/json");
      s.end(JSON.stringify({ url: q.url, method: q.method, headers: q.headers, pid: process.pid, token: process.env.ATTIC_TOKEN, data: process.env.ATTIC_DATA }));
    }).on("upgrade", (q, sock) => {
      sock.write("HTTP/1.1 101 Switching Protocols\\r\\nUpgrade: websocket\\r\\nConnection: Upgrade\\r\\n\\r\\n");
      sock.on("error", () => {}).on("data", (d) => sock.write("echo:" + d));
    }).listen(process.env.PORT, "127.0.0.1");`);
  port = await new Promise((ok) => { const s = net.createServer().listen(0, "127.0.0.1", () => { const p = s.address().port; s.close(() => ok(p)); }); });
  base = `http://127.0.0.1:${port}`;
  await start();
  admin = jar(await req("POST", "/api/signup", { body: { name: "Lou", password: "a good secret" } }));
  const { token } = await (await req("POST", "/api/invites", { as: admin, body: {} })).json();
  guest = jar(await req("POST", "/api/signup", { body: { name: "Max", password: "one more secret", invite: token } }));
});
after(async () => { await stop("SIGTERM"); fs.rmSync(dir, { recursive: true, force: true }); });

test("only whoever manages Attic can turn it on, and off", async () => {
  assert.equal((await req("GET", "/apps/trial/echo", { as: admin })).status, 502, "nothing runs before it is turned on");
  assert.equal((await enable(true, guest)).status, 403);
  assert.equal((await enable(true)).status, 200);
  assert.equal((await enable(false, guest)).status, 403);
  const seen = (await (await req("GET", "/api/extensions", { as: guest })).json()).find((e) => e.id === "trial");
  assert.equal(seen.enabled, true, "on for everyone");
});

test("the program knows who is asking, and nobody can pretend", async () => {
  const a = await echo({ as: admin }), g = await echo({ as: guest }), forged = { "Attic-User": a.headers["attic-user"], "Attic-Admin": "1", "Attic-Name": "Lou", "Attic-Token": "x" };
  assert.equal(a.headers["attic-name"], "Lou"); assert.equal(a.headers["attic-admin"], "1");
  assert.equal(g.headers["attic-name"], "Max"); assert.equal(g.headers["attic-admin"], undefined);
  assert.equal(a.headers.cookie, undefined, "the session does not leave Attic");
  const f = await echo({ headers: forged });
  assert.deepEqual([f.headers["attic-user"], f.headers["attic-admin"], f.headers["attic-name"]], [undefined, undefined, undefined]);
  assert.equal(f.headers["attic-token"], a.token);
  assert.equal((await echo({ as: guest, headers: forged })).headers["attic-user"], g.headers["attic-user"]);
  // On Attic itself these headers mean nothing without the program's token.
  assert.equal((await req("GET", "/api/items", { headers: forged })).status, 401);
  assert.equal((await req("GET", "/api/items", { headers: { ...forged, Authorization: "Bearer wrong" } })).status, 401);
  for (const url of ["/api/full/enter", "/api/full/remote"]) assert.equal((await req("POST", url, { as: admin, body: { user: "x", size: 1, modified: 1, key: "k" } })).status, 403);
  const name = await (await req("GET", "/api/session", { headers: { Authorization: `Bearer ${a.token}`, "Attic-User": g.headers["attic-user"] } })).json();
  assert.equal(name.name, "Max");
});

test("the addresses reserved for Attic can't be reached from outside", async () => {
  for (const p of ["/apps/trial/attic/file", "/apps/trial//attic/file", "/apps/trial/x/../attic/file", "/apps/trial/%61ttic/file", "/apps/trial/x%2f..%2fattic/file", "/trial-root/../attic/file"]) assert.notEqual(await raw(p), 200, p);
  assert.equal(await raw("/apps/trial/other"), 200);
  assert.equal((await (await req("PROPFIND", "/trial-root/a%20b?c=d")).json()).url, "/trial-root/a%20b?c=d");
  assert.equal((await req("GET", "/trial-roots")).status, 404, "a similar address stays Attic's");
});

test("a live connection goes both ways", async () => {
  const got = await new Promise((ok, no) => {
    const s = net.connect(port, "127.0.0.1", () => s.write("GET /apps/trial/live HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n")); let t = "";
    s.setTimeout(5000, () => no(new Error(`timed out: ${t}`))).on("error", no).on("data", (d) => { t += d; if (t.endsWith("\r\n\r\n")) s.write("hello!"); if (t.includes("echo:")) { s.destroy(); ok(t); } });
  });
  assert.match(got, /101[\s\S]*echo:hello!/);
});

test("it is restarted after a crash or a restart, and never outlives Attic", async () => {
  const one = await echo({ as: admin });
  assert.equal(fs.statSync(one.data).mode & 0o077, 0, "its data can only be read from here");
  await req("GET", "/apps/trial/stop", { as: admin });
  const two = await until("restarted", async () => { const e = await echo({ as: admin }); return e.pid && e.pid !== one.pid && e; });
  const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };
  await stop("SIGKILL"); // As brutal as a power cut.
  await until("program left alone", async () => !alive(two.pid));
  await start();
  const three = await until("restarted", async () => { const e = await echo({ as: admin }); return e.pid && e; });
  assert.notEqual(three.token, two.token);
  assert.equal((await req("GET", "/api/items", { headers: { Authorization: `Bearer ${two.token}` } })).status, 401);
  assert.equal((await enable(false)).status, 200);
  await until("stopped", async () => !alive(three.pid));
  assert.equal((await req("GET", "/api/items", { headers: { Authorization: `Bearer ${three.token}` } })).status, 401);
  assert.match((await req("GET", "/extensions/trial/in-the-page.js", { as: admin })).headers.get("content-security-policy") ?? "", /sandbox/, "turned off, it is isolated again");
});
