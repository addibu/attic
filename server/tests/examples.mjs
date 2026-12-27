// Runs the full-access examples in a real Attic, against small stand-ins for the outside services.
// From `server`, after `cargo build --release`: node --test tests/examples.mjs
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { ber, children, element } from "../../docs/examples/ldap/ldap.mjs";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "attic-examples-")), stops = [];
let base, cookie, server;
const freePort = () => new Promise((ok) => { const s = net.createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => ok(port)); }); });
const listen = (s) => new Promise((ok) => s.listen(0, "127.0.0.1", () => { stops.push(() => { s.close(); s.closeAllConnections?.(); }); ok(s.address().port); }));
const req = (method, url, { body, headers, as = cookie } = {}) => fetch(base + url, { method, redirect: "manual", body: body && (typeof body === "string" || body instanceof Uint8Array ? body : JSON.stringify(body)),
  headers: { ...(as && { Cookie: as }), ...(body && !(typeof body === "string" || body instanceof Uint8Array) && { "Content-Type": "application/json" }), ...headers } });
const ok = async (...a) => { const r = await req(...a), t = await r.text(); assert.ok(r.ok, `${a[0]} ${a[1]}: ${r.status} ${t}`); return t ? JSON.parse(t) : null; };
const enable = (id) => ok("POST", `/api/extensions/${id}`, { body: { enabled: true, permissions: ["full"] } });
const until = async (what, f, ms = 15_000) => { for (const end = Date.now() + ms; ;) { const v = await f(); if (v) return v; if (Date.now() > end) assert.fail(`nothing after ${ms} ms: ${what}`); await new Promise((r) => setTimeout(r, 100)); } };
const setCookie = (r) => r.headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
const list = async () => (await ok("GET", "/api/items")).items;

before(async () => {
  const port = await freePort();
  base = `http://127.0.0.1:${port}`;
  server = spawn(path.resolve("target/release/attic"), { env: { ...process.env, ATTIC_DATA_DIR: dir, ATTIC_ADDRESS: `127.0.0.1:${port}`, ATTIC_EXTENSIONS: path.resolve("../docs/examples") }, stdio: ["ignore", "ignore", process.env.SHOW ? "inherit" : "ignore"] });
  await until("the server", () => fetch(base).then(() => true, () => false));
  const r = await req("POST", "/api/signup", { body: { name: "Lou", password: "a good secret" }, as: "" });
  assert.equal(r.status, 200);
  cookie = setCookie(r);
});
after(async () => {
  stops.forEach((s) => s());
  const gone = new Promise((r) => server.on("exit", r));
  server.kill("SIGTERM");
  await gone;
  fs.rmSync(dir, { recursive: true, force: true });
});

test("every example carries the same attic.mjs", () => {
  const all = fs.readdirSync("../docs/examples").map((d) => path.join("../docs/examples", d, "attic.mjs")).filter((f) => fs.existsSync(f)).map((f) => fs.readFileSync(f, "utf8"));
  assert.ok(all.length >= 3);
  assert.equal(new Set(all).size, 1);
});

test("calendar and contacts: a phone and the page see the same thing", async () => {
  await enable("calendar");
  const { password } = await ok("POST", "/apps/calendar/devices", { body: { name: "Trial" } });
  const auth = { Authorization: `Basic ${Buffer.from(`Lou:${password}`).toString("base64")}` };
  const dav = (method, url, { body, ...h } = {}) => req(method, url, { as: "", body, headers: { ...auth, "Content-Type": "application/xml", ...h } });
  const ask = (props) => `<?xml version="1.0"?><propfind xmlns="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:R="urn:ietf:params:xml:ns:carddav"><prop>${props}</prop></propfind>`;
  // The same path a phone follows: well-known address, principal, home, collections.
  assert.equal((await dav("PROPFIND", "/.well-known/caldav")).headers.get("location"), "/calendars/");
  assert.equal((await req("PROPFIND", "/calendars/", { as: "" })).status, 401);
  assert.equal((await req("PROPFIND", "/calendars/", { as: "", headers: { Authorization: `Basic ${btoa("Lou:wrong")}` } })).status, 401);
  let t = await (await dav("PROPFIND", "/calendars/", { body: ask("<current-user-principal/>"), Depth: "0" })).text();
  const home = /<d:current-user-principal><d:href>([^<]+)/.exec(t)[1];
  t = await (await dav("PROPFIND", home, { body: ask("<C:calendar-home-set/><R:addressbook-home-set/><nothing/>"), Depth: "0" })).text();
  assert.match(t, /calendar-home-set><d:href>/); assert.match(t, /<d:nothing\/><\/d:prop><d:status>HTTP\/1.1 404/);
  t = await (await dav("PROPFIND", home, { body: ask("<resourcetype/><displayname/>"), Depth: "1" })).text();
  assert.match(t, /<c:calendar\/>/); assert.match(t, /<a:addressbook\/>/);

  const report = (what, inside) => `<C:${what} xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:D="DAV:"><D:prop><D:getetag/><C:calendar-data/></D:prop>${inside}</C:${what}>`;
  const sync = async (token) => (await dav("REPORT", `${home}calendar/`, { body: `<D:sync-collection xmlns:D="DAV:"><D:sync-token>${token}</D:sync-token><D:prop><D:getetag/></D:prop></D:sync-collection>` })).text();
  const start = /<d:sync-token>([^<]+)/.exec(await sync(""))[1];
  const event = (title) => `BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:x1\r\nDTSTART:20260310T090000Z\r\nDTEND:20260310T100000Z\r\nSUMMARY:${title}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n`;
  const put = await dav("PUT", `${home}calendar/x1.ics`, { body: event("Dentist & <co>"), "If-None-Match": "*" });
  assert.equal(put.status, 201);
  assert.equal((await dav("PUT", `${home}calendar/x1.ics`, { body: event("Other"), "If-Match": '"old"' })).status, 412);
  assert.equal((await ok("GET", "/apps/calendar/events")).events[0].title, "Dentist & <co>");
  assert.match(await sync(start), /x1\.ics/);
  const range = (a, b) => report("calendar-query", `<C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VEVENT"><C:time-range start="${a}" end="${b}"/></C:comp-filter></C:comp-filter></C:filter>`);
  assert.match(await (await dav("REPORT", `${home}calendar/`, { body: range("20260301T000000Z", "20260401T000000Z") })).text(), /Dentist &amp; &lt;co&gt;/);
  assert.doesNotMatch(await (await dav("REPORT", `${home}calendar/`, { body: range("20270301T000000Z", "20270401T000000Z") })).text(), /Dentist/);
  // Made on the page, read on the phone.
  await ok("POST", "/apps/calendar/events", { body: { title: "Meeting, room 2", start: "20260311T090000Z", end: "20260311T100000Z" } });
  await ok("POST", "/apps/calendar/contacts", { body: { name: "Zoé Martin", phone: "+32 470 00 00 00" } });
  assert.match(await (await dav("REPORT", `${home}calendar/`, { body: report("calendar-query", "") })).text(), /Meeting\\, room 2/);
  assert.match(await (await dav("PROPFIND", `${home}contacts/`, { body: ask("<getetag/>"), Depth: "1" })).text(), /\.vcf/);
  assert.equal((await dav("DELETE", `${home}calendar/x1.ics`)).status, 204);
  assert.match(await sync(start), /x1\.ics<\/d:href><d:status>HTTP\/1.1 404/);
  // Someone else's calendar, and a removed device.
  assert.equal((await dav("PROPFIND", "/calendars/other/calendar/")).status, 404);
  const { devices } = await ok("GET", "/apps/calendar/devices");
  await ok("POST", "/apps/calendar/devices/remove", { body: { id: devices[0].id } });
  assert.equal((await dav("PROPFIND", "/calendars/")).status, 401);
});

test("SSO: the company's service opens the session, and forged answers don't", async () => {
  await enable("sso");
  const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 }), wrong = generateKeyPairSync("rsa", { modulusLength: 2048 }).privateKey;
  let asked, change = {}, key = privateKey, challenge;
  const idp = http.createServer(async (q, s) => {
    const json = (d) => s.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify(d)), issuer = `http://127.0.0.1:${idp.address().port}`;
    if (q.url.startsWith("/.well-known")) return json({ issuer, authorization_endpoint: `${issuer}/auth`, token_endpoint: `${issuer}/token`, jwks_uri: `${issuer}/keys` });
    if (q.url === "/keys") return json({ keys: [{ ...publicKey.export({ format: "jwk" }), kid: "k", use: "sig" }] });
    let b = ""; for await (const c of q) b += c;
    const form = new URLSearchParams(b);
    assert.equal(form.get("client_secret"), "secret");
    assert.equal(createHash("sha256").update(form.get("code_verifier")).digest("base64url"), challenge);
    const part = (o) => Buffer.from(JSON.stringify(o)).toString("base64url");
    const text = `${part({ alg: "RS256", kid: "k" })}.${part({ iss: issuer, aud: "attic", sub: "42", preferred_username: "ada", nonce: asked, exp: Date.now() / 1000 + 60, ...change })}`;
    json({ id_token: `${text}.${sign("sha256", Buffer.from(text), key).toString("base64url")}` });
  });
  const issuer = `http://127.0.0.1:${await listen(idp)}`;
  await ok("POST", "/apps/sso/config", { body: { issuer, clientId: "attic", clientSecret: "secret", origin: base } });
  assert.equal((await req("GET", "/apps/sso/config", { as: "" })).status, 403);
  const session = await ok("GET", "/api/session", { as: "" });
  assert.equal(session.signIn[0].url, "/apps/sso/login");
  const go = async (jar) => {
    const login = await req("GET", "/apps/sso/login", { as: "" }), to = new URL(login.headers.get("location"));
    asked = to.searchParams.get("nonce"); challenge = to.searchParams.get("code_challenge");
    return req("GET", `/apps/sso/callback?code=x&state=${to.searchParams.get("state")}`, { as: jar ?? setCookie(login) });
  };
  const enter = async () => { const r = await go(); assert.equal(r.status, 302, await r.text()); const s = await req("GET", r.headers.get("location"), { as: "" }); return [setCookie(s), r.headers.get("location")]; };
  const [ada, ticket] = await enter();
  const me = await ok("GET", "/api/session", { as: ada });
  assert.equal(me.name, "ada"); assert.equal(me.admin, false); assert.equal(me.outside, true);
  assert.equal(setCookie(await req("GET", ticket, { as: "" })), "", "a ticket only works once");
  assert.equal((await ok("GET", "/api/session", { as: (await enter())[0] })).name, "ada", "the same person finds their account again");
  assert.equal((await go("sso=other")).status, 400, "another browser is refused");
  for (const c of [{ nonce: "wrong" }, { aud: "other" }, { iss: "https://rogue.example" }, { exp: 1 }]) { change = c; assert.equal((await go()).status, 403, JSON.stringify(c)); }
  change = {}; key = wrong; assert.equal((await go()).status, 403, "signature forged"); key = privateKey;
  // A company account that happens to be called like a local one must not open it.
  change = { sub: "43", preferred_username: "Lou" }; assert.equal((await go()).status, 409);
});

test("LDAP: names and passwords from the directory", async () => {
  await enable("ldap");
  const people = { "uid=grace,ou=p": "navy", "cn=reader": "lis" };
  const dirServer = net.createServer((s) => {
    let b = Buffer.alloc(0);
    s.on("error", () => {}).on("data", (d) => {
      b = Buffer.concat([b, d]);
      for (let e; (e = element(b)); b = b.subarray(e.end)) {
        const [id, m] = children(e.value), num = ber(2, id.value), done = (type, code) => s.write(ber(0x30, num, ber(type, ber(10, [code]), ber(4, ""), ber(4, ""))));
        if (m.type === 0x60) { const [, dn, pw] = children(m.value); done(0x61, !pw.value.length || people[dn.value.toString()] === pw.value.toString() ? 0 : 49); }
        if (m.type === 0x63) {
          const f = children(m.value)[6], [, value] = children(f.value);
          if (value.value.toString().toLowerCase() === "grace") s.write(ber(0x30, num, ber(0x64, ber(4, "uid=grace,ou=p"), ber(0x30, ber(0x30, ber(4, "uid"), ber(0x31, ber(4, "grace")))))));
          done(0x65, 0);
        }
      }
    });
  });
  const url = `ldap://127.0.0.1:${await listen(dirServer)}`, conf = { url, base: "ou=p", attribute: "uid", user: "cn=reader", password: "lis" };
  assert.equal((await req("POST", "/apps/ldap/config", { body: { ...conf, password: "wrong" } })).status, 502);
  await ok("POST", "/apps/ldap/config", { body: conf });
  const login = (name, password) => req("POST", "/api/login", { body: { name, password }, as: "" });
  const r = await login("Grace", "navy");
  assert.equal(r.status, 200, await r.text());
  assert.equal((await ok("GET", "/api/session", { as: setCookie(r) })).name, "grace");
  for (const [n, p] of [["grace", "wrong"], ["grace", ""], ["*", "navy"], ["unknown", "navy"]]) assert.notEqual((await login(n, p)).status, 200, `${n}/${p}`);
  assert.equal((await login("Lou", "a good secret")).status, 200, "Attic accounts still work");
});

const send = (name, bytes, parentId, replace) => ok("PUT", `/api/files?${new URLSearchParams({ name, modified: "1700000000000", ...(parentId && { parentId }), ...(replace && { replace }) })}`, { body: bytes });
const read = async (id) => { const r = await req("GET", `/api/files/${id}`); assert.equal(r.status, 200, await r.clone().text()); return r.text(); };
const body = async (q) => { const c = []; for await (const d of q) c.push(d); return Buffer.concat(c); };

test("office: an office server reads, locks and saves a document", async () => {
  await enable("office");
  const doc = await send("letter.docx", "before");
  const office = http.createServer((q, s) => s.end(`<wopi-discovery><net-zone><app><action name="view" ext="docx" urlsrc="http://x/view?"/><action name="edit" ext="docx" urlsrc="http://127.0.0.1/edit?&lt;ui=UI_LLCC&amp;&gt;a=1&amp;"/></app></net-zone></wopi-discovery>`));
  await ok("POST", "/apps/office/config", { body: { office: `http://127.0.0.1:${await listen(office)}`, attic: base } });
  const { url, token } = await ok("GET", `/apps/office/open?id=${doc.id}`), at = new URL(url), wopi = new URL(at.searchParams.get("WOPISrc"));
  assert.equal(at.pathname, "/edit"); assert.equal(at.searchParams.get("a"), "1"); assert.ok(!url.includes(token) && !url.includes("UI_LLCC"));
  const w = (method, sub, headers, b) => req(method, `${wopi.pathname}${sub}?access_token=${token}`, { as: "", headers, body: b });
  const info = await (await w("GET", "")).json();
  assert.equal(info.BaseFileName, "letter.docx"); assert.equal(info.UserCanWrite, true);
  assert.equal(await (await w("GET", "/contents")).text(), "before");
  assert.equal((await w("POST", "", { "X-WOPI-Override": "LOCK", "X-WOPI-Lock": "hi" })).status, 200);
  const other = await w("POST", "", { "X-WOPI-Override": "LOCK", "X-WOPI-Lock": "four" });
  assert.equal(other.status, 409); assert.equal(other.headers.get("x-wopi-lock"), "hi");
  assert.equal((await w("POST", "/contents", { "X-WOPI-Override": "PUT", "X-WOPI-Lock": "four" }, "rogue")).status, 409);
  assert.equal((await w("POST", "/contents", { "X-WOPI-Override": "PUT", "X-WOPI-Lock": "hi" }, "later")).status, 200);
  assert.equal(await read(doc.id), "later");
  assert.equal((await w("POST", "/contents", { "X-WOPI-Lock": "hi", "X-COOL-WOPI-Timestamp": info.LastModifiedTime }, "old")).status, 409, "changed in the meantime");
  assert.equal((await list()).find((i) => i.id === doc.id).versions, 1, "the old version is kept");
  assert.equal((await req("GET", `${wopi.pathname}?access_token=wrong`, { as: "" })).status, 401);
  const second = await send("other.docx", "x");
  assert.equal((await req("GET", `/apps/office/wopi/files/${second.id}?access_token=${token}`, { as: "" })).status, 401, "a token only opens one file");
});

test("mail: read, keep an attachment, send", async () => {
  await enable("mail");
  const mail = ["From: =?utf-8?Q?Zo=C3=A9?= <zoe@example.org>", "To: lou@example.org", "Subject: =?utf-8?B?" + Buffer.from("Café by the sea").toString("base64") + "?=", "Date: Tue, 10 Mar 2026 09:00:00 +0000", "Message-ID: <m1@example.org>", 'Content-Type: multipart/mixed; boundary="B"', "",
    "--B", "Content-Type: text/plain; charset=iso-8859-1", "Content-Transfer-Encoding: quoted-printable", "", "Here is the caf=E9.", "--B", "Content-Type: image/png", "Content-Disposition: attachment; filename*=utf-8''Zoe%27s%20caf%C3%A9.png", "Content-Transfer-Encoding: base64", "", Buffer.from("PNG!").toString("base64"), "--B--", ""].join("\r\n");
  const lit = (t) => `{${Buffer.byteLength(t)}}\r\n${t}`;
  const imap = net.createServer((s) => {
    s.write("* OK ready\r\n"); let b = "", login = [], want = 0, tag;
    s.on("error", () => {}).on("data", (d) => {
      b += d.toString();
      for (;;) {
        if (want) { if (b.length < want) return; login.push(b.slice(0, want)); b = b.slice(want); want = 0; }
        const i = b.indexOf("\r\n"); if (i < 0) return;
        const l = b.slice(0, i); b = b.slice(i + 2);
        const m = /\{(\d+)\}$/.exec(l);
        if (/ LOGIN /.test(l)) { tag = l.split(" ")[0]; login = []; }
        if (m) { want = Number(m[1]); s.write("+ \r\n"); continue; }
        if (l === "" && login.length === 2) { s.write(login.join("|") === 'lou@example.org|blue "big" whale' ? `${tag} OK\r\n` : `${tag} NO refused\r\n`); continue; }
        const [t, ...c] = l.split(" "), cmd = c.join(" ");
        if (cmd.startsWith("SELECT")) s.write("* 1 EXISTS\r\n");
        if (cmd.startsWith("FETCH")) s.write(`* 1 FETCH (UID 7 FLAGS () BODY[HEADER.FIELDS (FROM SUBJECT DATE)] ${lit(mail.split("\r\n\r\n")[0] + "\r\n\r\n")})\r\n`);
        if (cmd.startsWith("UID FETCH")) s.write(`* 1 FETCH (UID 7 BODY[] ${lit(mail)})\r\n`);
        s.write(`${t} OK\r\n`);
      }
    });
  });
  let sent = "", rcpt = [];
  const smtp = net.createServer((s) => {
    s.write("220 ok\r\n"); let data = false, b = "";
    s.on("error", () => {}).on("data", (d) => { b += d; for (let i; (i = b.indexOf("\r\n")) >= 0;) { const l = b.slice(0, i); b = b.slice(i + 2);
      if (data) { if (l === ".") { data = false; s.write("250 ok\r\n"); } else sent += `${l}\r\n`; continue; }
      if (l === "DATA") { data = true; s.write("354 go\r\n"); } else if (l.startsWith("EHLO")) s.write("250-me\r\n250 AUTH PLAIN\r\n"); else if (l.startsWith("AUTH")) s.write("235 ok\r\n"); else { if (l.startsWith("RCPT")) rcpt.push(l); s.write("250 ok\r\n"); } } });
  });
  const account = { address: "lou@example.org", imapHost: "127.0.0.1", imapPort: await listen(imap), smtpHost: "127.0.0.1", smtpPort: await listen(smtp) };
  assert.equal((await req("POST", "/apps/mail/account", { body: { ...account, password: "wrong" } })).status, 502);
  await ok("POST", "/apps/mail/account", { body: { ...account, password: 'blue "big" whale' } });
  assert.doesNotMatch(JSON.stringify(await ok("GET", "/apps/mail/account")), /whale/);
  const { messages: [m] } = await ok("GET", "/apps/mail/list");
  assert.deepEqual([m.from, m.subject, m.uid, m.seen], ["Zoé <zoe@example.org>", "Café by the sea", "7", false]);
  const full = await ok("GET", "/apps/mail/read?uid=7");
  assert.equal(full.text.trim(), "Here is the café."); assert.equal(full.files[0].name, "Zoe's café.png");
  await ok("POST", "/apps/mail/keep", { body: { uid: "7", file: 0 } });
  assert.equal(await read((await list()).find((i) => i.name === "Zoe's café.png").id), "PNG!");
  await ok("POST", "/apps/mail/send", { body: { to: "zoe@example.org; max@example.org", subject: "Thanks for the café", text: "Déjà vu\n.", reply: full.reply } });
  assert.equal(rcpt.length, 2); assert.match(sent, /In-Reply-To: <m1@example.org>/);
  assert.equal(Buffer.from(sent.split("\r\n\r\n")[1], "base64").toString(), "Déjà vu\n.");
  assert.equal((await req("POST", "/apps/mail/send", { body: { to: "a@b.c>\r\nRCPT TO:<x@y.z", subject: "", text: "" } })).status, 502, "no command slipped into an address");
});

const inside = (all, i, folder) => { for (; i; i = all.find((x) => x.id === i.parentId)) if (i.id === folder) return true; return false; };
/** The whole story of a storage: `bucket` is what is really kept outside. */
async function story(id, bucket, gets) {
  const files = async () => { const all = await list(), { places } = await ok("GET", "/apps/remote-storage/places"), { folder } = places.find((p) => p.id === id); return { folder, all, of: (n) => all.find((i) => i.name === n && !i.trashedAt && inside(all, i, folder)) }; };
  const sync = async () => assert.equal((await ok("POST", "/apps/remote-storage/sync", { body: { id } })).error, null);
  let f = await files();
  assert.equal(f.of("café & sea.txt").remote, "remote-storage"); assert.equal(f.of("café & sea.txt").parentId, f.of("Holidays").id);
  assert.equal(gets(), 0, "nothing is downloaded in advance");
  assert.equal(await read(f.of("café & sea.txt").id), "beach"); await read(f.of("café & sea.txt").id);
  assert.equal(gets(), 1, "downloaded only once");
  // From here to there.
  await send("quote.txt", "100 €", f.folder); await sync();
  assert.equal(bucket.get("quote.txt").toString(), "100 €");
  f = await files(); await send("quote.txt", "120 €", f.folder, f.of("quote.txt").id); await sync();
  assert.equal(bucket.get("quote.txt").toString(), "120 €");
  await ok("POST", "/api/items", { body: { action: "rename", id: f.of("quote.txt").id, name: "invoice.txt" } }); await sync();
  assert.ok(!bucket.has("quote.txt")); assert.equal(bucket.get("invoice.txt").toString(), "120 €");
  // From there to here.
  bucket.set("invoice.txt", Buffer.from("130 €, corrected")); await sync();
  assert.equal(await read(f.of("quote.txt").id), "130 €, corrected");
  // Changed on both sides: the outside one is shown, ours stays in the history.
  bucket.set("invoice.txt", Buffer.from("outside")); await send("invoice.txt", "inside", f.folder, f.of("quote.txt").id); await sync();
  assert.equal(await read(f.of("quote.txt").id), "outside");
  const versions = await ok("GET", `/api/files/${f.of("quote.txt").id}/versions`);
  assert.ok(JSON.stringify(versions).includes('"size":6'), JSON.stringify(versions));
  // The trash keeps the outside copy; emptying it removes it.
  const sea = f.of("café & sea.txt").id;
  await ok("POST", "/api/items", { body: { action: "trash", ids: [sea] } }); await sync();
  assert.ok(bucket.has("Holidays/café & sea.txt"));
  await ok("POST", "/api/items", { body: { action: "destroy", ids: [sea] } }); await sync();
  assert.ok(!bucket.has("Holidays/café & sea.txt"));
  bucket.delete("invoice.txt"); await sync();
  assert.equal((await files()).of("invoice.txt"), undefined);
  // The folder thrown away in Attic must not empty the storage.
  bucket.set("kept.txt", Buffer.from("me")); await sync();
  const { folder } = await files();
  await ok("POST", "/api/items", { body: { action: "trash", ids: [folder] } });
  assert.match((await ok("POST", "/apps/remote-storage/sync", { body: { id } })).error, /folder/);
  await ok("POST", "/api/items", { body: { action: "destroy", ids: [folder] } });
  await ok("POST", "/apps/remote-storage/sync", { body: { id } });
  assert.ok(bucket.has("kept.txt"));
}
const etag = (b) => createHash("md5").update(b).digest("hex");

test("S3 shown as a folder", async () => {
  await enable("remote-storage");
  const bucket = new Map([["Holidays/café & sea.txt", Buffer.from("beach")], ["../trap", Buffer.from("x")]]); let gets = 0; const seen = [];
  const s3 = http.createServer(async (q, s) => {
    const url = new URL(q.url, "http://x"), key = decodeURIComponent(url.pathname.slice("/my-bucket/".length)), b = await body(q);
    seen.push({ method: q.method, url: q.url, headers: q.headers, body: b.toString() });
    if (q.method === "GET" && !key) return s.end(`<ListBucketResult><IsTruncated>false</IsTruncated>${[...bucket].map(([k, v]) => `<Contents><Key>${encodeURIComponent(k).replaceAll("%2F", "/")}</Key><LastModified>2026-03-10T09:00:00.000Z</LastModified><ETag>&quot;${etag(v)}&quot;</ETag><Size>${v.length}</Size></Contents>`).join("")}</ListBucketResult>`);
    if (q.method === "PUT") { bucket.set(key, b); return s.writeHead(200, { ETag: `"${etag(b)}"` }).end(); }
    if (q.method === "DELETE") { bucket.delete(key); return s.writeHead(204).end(); }
    gets++; bucket.has(key) ? s.end(bucket.get(key)) : s.writeHead(404).end();
  });
  const endpoint = `http://127.0.0.1:${await listen(s3)}`;
  const { id } = await ok("POST", "/apps/remote-storage/places", { body: { name: "My S3", endpoint, bucket: "my-bucket", key: "KEY", secret: "SECRET" } });
  await story(id, bucket, () => gets);
  // curl signs on its own: same request, same signature.
  const names = new Set();
  for (const r of [seen[0], seen.find((r) => r.method === "PUT"), seen.find((r) => r.method === "GET" && r.url.includes("%"))]) {
    const n = seen.length;
    await new Promise((done) => spawn("curl", ["-s", "-o", "/dev/null", "-X", r.method, "--aws-sigv4", "aws:amz:us-east-1:s3", "-u", "KEY:SECRET", "-H", `x-amz-date: ${r.headers["x-amz-date"]}`, "-H", `x-amz-content-sha256: ${r.headers["x-amz-content-sha256"]}`, ...(r.body ? ["--data-binary", r.body, "-H", "Content-Type:"] : []), endpoint + r.url]).on("exit", done));
    const mine = /Signature=(\w+)/.exec(r.headers.authorization)[1], theirs = /SignedHeaders=([^,]+), ?Signature=(\w+)/.exec(seen[n].headers.authorization);
    assert.equal(theirs[1], "host;x-amz-content-sha256;x-amz-date"); assert.equal(mine, theirs[2], r.url); names.add(r.url);
  }
  assert.equal(names.size, 3);
});

test("the encrypted vault keeps names and contents to itself", async () => {
  const { createRequire } = await import("node:module"), Vault = createRequire(import.meta.url)("../../docs/examples/vault/vault.js");
  const { box, key } = await Vault.create("a long sentence"), file = await Vault.lockFile(key, "résumé 2026.pdf", Buffer.from("tax secret"));
  assert.ok(!file.name.includes("imp") && !Buffer.from(file.bytes).includes("fiscal"));
  const next = await Vault.change(box, "a long sentence", "another sentence"), again = await Vault.open(next, "another sentence");
  assert.equal(await Vault.nameOf(again, file.name), "résumé 2026.pdf");
  assert.equal(Buffer.from(await Vault.openFile(again, file.name, file.bytes)).toString(), "tax secret");
  await assert.rejects(Vault.open(next, "a long sentence"), /right password/);
  const bad = file.bytes.slice(); bad[20] ^= 1; await assert.rejects(Vault.openFile(again, file.name, bad));
  const other = await Vault.lockFile(key, "other.pdf", Buffer.from("x")); await assert.rejects(Vault.openFile(key, other.name, file.bytes), "two swapped files are noticed");
  assert.ok((await Vault.lockFile(key, `${"é".repeat(127)}.pdf`, Buffer.from(""))).name.length <= 255);
});
