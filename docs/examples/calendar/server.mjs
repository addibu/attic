// CalDAV (RFC 4791) and CardDAV (RFC 6352) for one calendar and one address book per person.
import { createHash, randomBytes, timingSafeEqual } from "node:crypto";
import { fail, json, serve, store } from "./attic.mjs";

// people[id] = { devices: [{ id, name, hash }], books: { calendar, contacts: { stamp, entries: { file: { etag, text, stamp } }, gone: { file: stamp } } } }
const db = store("data", { people: {} });
const KINDS = { calendar: { type: "text/calendar", root: "VCALENDAR" }, contacts: { type: "text/vcard", root: "VCARD" } };
const person = (id) => {
  if (!Object.hasOwn(db.data.people, id)) {
    const book = () => ({ stamp: 1, entries: {}, gone: {} });
    db.data.people[id] = { devices: [], books: { calendar: book(), contacts: book() } };
  }
  return db.data.people[id];
};
const sha = (s) => createHash("sha256").update(s).digest("hex");

function put(book, file, text) {
  book.entries[file] = { text, etag: `"${sha(text).slice(0, 32)}"`, stamp: ++book.stamp };
  delete book.gone[file];
  db.save();
  return book.entries[file].etag;
}
function remove(book, file) {
  delete book.entries[file];
  book.gone[file] = ++book.stamp;
  db.save();
}

// ---------- Who is calling ----------

/** Phones can't type a two-factor code: each one gets its own password, made here and removable here. */
function device(headers) {
  const [name, ...rest] = Buffer.from((headers.authorization ?? "").replace(/^Basic /i, ""), "base64").toString().split(":");
  // The password is 160 random bits, so a plain hash is enough and guessing is hopeless.
  const hash = Buffer.from(sha(rest.join(":").replaceAll(" ", "")), "hex");
  for (const [id, p] of Object.entries(db.data.people)) {
    if (p.devices.some((d) => d.user === name && timingSafeEqual(Buffer.from(d.hash, "hex"), hash))) return id;
  }
  return null;
}
/** A person removed from Attic must lose access here too. Asked at most once a minute. */
const known = { at: 0, ids: new Set() };
async function exists(id) {
  if (Date.now() - known.at > 60_000) Object.assign(known, { ids: new Set((await json(null, "GET", "/api/users")).map((u) => u.id)), at: Date.now() });
  return known.ids.has(id);
}

// ---------- A little XML ----------

const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const unesc = (s) => s.replace(/&(lt|gt|quot|apos|amp|#\d+|#x[\da-f]+);/gi, (_, e) => ({ lt: "<", gt: ">", quot: '"', apos: "'", amp: "&" })[e.toLowerCase()]
  ?? String.fromCodePoint(/^#x/i.test(e) ? parseInt(e.slice(2), 16) : Number(e.slice(1))));
/** Every tag with its namespace: enough to know what is asked, without a full parser. */
function tags(xml) {
  const spaces = {}, out = [];
  for (const [, p, uri] of xml.matchAll(/xmlns(?::([\w.-]+))?\s*=\s*["']([^"']+)["']/g)) spaces[p ?? ""] = uri;
  for (const m of xml.matchAll(/<(?:([\w.-]+):)?([\w.-]+)([^<>]*?)(\/?)>/g)) out.push({ ns: spaces[m[1] ?? ""] ?? "", name: m[2], attrs: m[3], end: m.index + m[0].length });
  return out;
}
const textOf = (xml, name) => [...xml.matchAll(new RegExp(`<(?:[\\w.-]+:)?${name}[^<>]*>([^<]*)</`, "g"))].map((m) => unesc(m[1].trim()));
const DAV = "DAV:", CAL = "urn:ietf:params:xml:ns:caldav", CARD = "urn:ietf:params:xml:ns:carddav", CS = "http://calendarserver.org/ns/";
const multi = (rows, extra = "") => ({ status: 207, headers: { "Content-Type": "application/xml; charset=utf-8", DAV: "1, 3, calendar-access, addressbook" },
  body: `<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:" xmlns:c="${CAL}" xmlns:a="${CARD}" xmlns:s="${CS}">${rows.join("")}${extra}</d:multistatus>` });
const short = { [DAV]: "d", [CAL]: "c", [CARD]: "a", [CS]: "s" };
/** One <response>: the asked properties we have, then those we don't. */
function row(href, props, asked) {
  const all = asked.length ? asked : Object.keys(props).map((k) => ({ key: k }));
  const have = all.filter((a) => a.key in props), none = all.filter((a) => !(a.key in props));
  const tag = (k, v) => (v === "" ? `<${k}/>` : `<${k}>${v}</${k}>`);
  return `<d:response><d:href>${esc(href)}</d:href>`
    + (have.length || !none.length ? `<d:propstat><d:prop>${have.map((a) => tag(a.key, props[a.key])).join("")}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>` : "")
    + (none.length ? `<d:propstat><d:prop>${none.map((a) => (short[a.ns] ? `<${a.key}/>` : `<${a.name} xmlns="${esc(a.ns)}"/>`)).join("")}</d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>` : "")
    + "</d:response>";
}
function wanted(xml) {
  const all = tags(xml), from = all.findIndex((t) => t.ns === DAV && t.name === "prop");
  if (from < 0) return [];
  const end = xml.slice(all[from].end).search(/<\/(?:[\w.-]+:)?prop>/) + all[from].end;
  // `comp`, inside calendar-data, only narrows what is asked: sending everything is allowed.
  return all.slice(from + 1).filter((t) => t.end <= end && !["comp", "prop", "allprop", "allcomp"].includes(t.name)).map((t) => ({ ...t, key: `${short[t.ns] ?? "?"}:${t.name}` }));
}

// ---------- CalDAV and CardDAV ----------

const href = (id, kind = "", file = "") => `/calendars/${id}/${kind && `${kind}/`}${encodeURIComponent(file)}`;
const token = (book) => `urn:attic:${book.stamp}`;
function collection(id, kind) {
  const book = person(id).books[kind], cal = kind === "calendar";
  return {
    "d:resourcetype": `<d:collection/>${cal ? "<c:calendar/>" : "<a:addressbook/>"}`,
    "d:displayname": cal ? "Calendar" : "Contacts",
    "d:current-user-principal": `<d:href>${href(id)}</d:href>`, "d:owner": `<d:href>${href(id)}</d:href>`,
    "d:current-user-privilege-set": ["read", "write", "write-content", "bind", "unbind"].map((p) => `<d:privilege><d:${p}/></d:privilege>`).join(""),
    "d:supported-report-set": [cal ? "c:calendar-query" : "a:addressbook-query", cal ? "c:calendar-multiget" : "a:addressbook-multiget", "d:sync-collection"].map((r) => `<d:supported-report><d:report><${r}/></d:report></d:supported-report>`).join(""),
    "d:sync-token": token(book), "s:getctag": token(book),
    ...(cal ? { "c:supported-calendar-component-set": '<c:comp name="VEVENT"/><c:comp name="VTODO"/>' } : { "a:supported-address-data": '<a:address-data-type content-type="text/vcard" version="3.0"/>' }),
  };
}
const entry = (kind, e) => ({ "d:getetag": e.etag, "d:getcontenttype": `${KINDS[kind].type}; charset=utf-8`, "d:getcontentlength": Buffer.byteLength(e.text), "d:resourcetype": "",
  [kind === "calendar" ? "c:calendar-data" : "a:address-data"]: esc(e.text) });

/** `20260131T090000Z`, `20260131`… as a time. Times without a zone are taken as UTC, with a day of margin when filtering. */
const when = (s) => { const m = /(\d{4})(\d\d)(\d\d)(?:T(\d\d)(\d\d)(\d\d))?/.exec(s ?? ""); return m ? Date.UTC(m[1], m[2] - 1, m[3], m[4] ?? 0, m[5] ?? 0, m[6] ?? 0) : NaN; };
function inRange(text, range) {
  if (!range || /^(RRULE|RDATE)/m.test(text)) return true; // Repeated events are always sent: the phone works out the dates.
  const line = (k) => new RegExp(`^${k}[^:\\r\\n]*:(.*)$`, "m").exec(text)?.[1];
  const start = when(line("DTSTART")), end = when(line("DTEND")) || start + 86_400_000;
  if (Number.isNaN(start)) return true;
  return !(end + 86_400_000 < range[0] || start - 86_400_000 > range[1]);
}

async function dav({ method, path, headers, body }) {
  const unauthorized = { status: 401, headers: { "WWW-Authenticate": 'Basic realm="Attic", charset="UTF-8"' } };
  if (method === "OPTIONS") return { status: 200, headers: { DAV: "1, 3, calendar-access, addressbook", Allow: "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, REPORT" } };
  const me = device(headers);
  if (!me || !(await exists(me))) return unauthorized;
  const [, , owner, kind, raw, more] = path.split("/"), xml = body.toString();
  if ((owner && owner !== me) || (kind && !Object.hasOwn(KINDS, kind)) || more !== undefined) return { status: 404 };
  const file = decodeURIComponent(raw ?? ""), books = person(me).books, book = books[kind], here = Object.hasOwn(book?.entries ?? {}, file) ? book.entries[file] : undefined;
  const send = (rows, extra) => multi(rows, extra);

  if (method === "PROPFIND") {
    const asked = wanted(xml), deep = headers.depth !== "0";
    if (file) return here ? send([row(path, entry(kind, here), asked)]) : { status: 404 };
    if (kind) return send([row(href(me, kind), collection(me, kind), asked), ...(deep ? Object.entries(book.entries).map(([f, e]) => { const { "c:calendar-data": a, "a:address-data": b, ...light } = entry(kind, e); return row(href(me, kind, f), light, asked); }) : [])]);
    const home = { "d:resourcetype": "<d:collection/><d:principal/>", "d:displayname": "Attic", "d:current-user-principal": `<d:href>${href(me)}</d:href>`, "d:principal-URL": `<d:href>${href(me)}</d:href>`,
      "c:calendar-home-set": `<d:href>${href(me)}</d:href>`, "a:addressbook-home-set": `<d:href>${href(me)}</d:href>` };
    return send([row(owner ? href(me) : "/calendars/", home, asked), ...(deep && owner ? Object.keys(KINDS).map((k) => row(href(me, k), collection(me, k), asked)) : [])]);
  }
  if (method === "REPORT" && kind && !file) {
    const asked = wanted(xml), what = tags(xml)[0]?.name ?? "";
    if (what.endsWith("-multiget")) {
      return send(textOf(xml, "href").map((h) => {
        const f = decodeURIComponent(h.split("/").pop());
        return Object.hasOwn(book.entries, f) ? row(href(me, kind, f), entry(kind, book.entries[f]), asked) : `<d:response><d:href>${esc(h)}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>`;
      }));
    }
    if (what === "sync-collection") {
      const given = textOf(xml, "sync-token")[0] ?? "", since = given ? Number(/^urn:attic:(\d+)$/.exec(given)?.[1] ?? NaN) : 0;
      if (Number.isNaN(since) || since > book.stamp) return { status: 403, headers: { "Content-Type": "application/xml" }, body: '<d:error xmlns:d="DAV:"><d:valid-sync-token/></d:error>' };
      return send([
        ...Object.entries(book.entries).filter(([, e]) => e.stamp > since).map(([f, e]) => row(href(me, kind, f), entry(kind, e), asked)),
        ...(since ? Object.entries(book.gone).filter(([, s]) => s > since).map(([f]) => `<d:response><d:href>${esc(href(me, kind, f))}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>`) : []),
      ], `<d:sync-token>${token(book)}</d:sync-token>`);
    }
    if (what.endsWith("-query")) {
      const t = tags(xml).find((t) => t.name === "time-range"), at = (k) => when(new RegExp(`${k}="([^"]+)"`).exec(t.attrs)?.[1]);
      const range = t && [at("start") || -Infinity, at("end") || Infinity];
      const parts = tags(xml).filter((t) => t.name === "comp-filter").map((t) => /name="([^"]+)"/.exec(t.attrs)?.[1]).filter((n) => n && n !== "VCALENDAR");
      return send(Object.entries(book.entries).filter(([, e]) => inRange(e.text, range) && parts.every((p) => e.text.includes(`BEGIN:${p}`))).map(([f, e]) => row(href(me, kind, f), entry(kind, e), asked)));
    }
    return { status: 403 };
  }
  if (!file) return method === "PROPPATCH" ? multi([row(path, {}, wanted(xml))]) : { status: 405 };
  // Two devices changing the same entry: the second one is told, and reads it again.
  const { "if-match": match, "if-none-match": none } = headers;
  const conflict = (match && match !== "*" && match !== here?.etag) || (match && !here) || (none === "*" && here);
  switch (method) {
    case "GET": case "HEAD": return here ? { status: 200, headers: { "Content-Type": `${KINDS[kind].type}; charset=utf-8`, ETag: here.etag }, body: method === "GET" ? here.text : undefined } : { status: 404 };
    case "PUT":
      if (conflict) return { status: 412 };
      if (!xml.trimStart().toUpperCase().startsWith(`BEGIN:${KINDS[kind].root}`) || xml.length > 1e6) return { status: 415 };
      return { status: here ? 204 : 201, headers: { ETag: put(book, file, xml) } };
    case "DELETE":
      if (conflict) return { status: 412 };
      if (!here) return { status: 404 };
      remove(book, file);
      return { status: 204 };
    default: return { status: 405 };
  }
}

// ---------- For the two pages ----------

const line = (text, key) => { const m = new RegExp(`^${key}(?:;[^:\\r\\n]*)?:(.*)$`, "m").exec(text.replace(/\r?\n[ \t]/g, "")); return (m?.[1] ?? "").trim().replace(/\\n/gi, "\n").replace(/\\([,;\\])/g, "$1"); };
const safe = (s) => String(s ?? "").replace(/[\\,;]/g, "\\$&").replace(/\r?\n/g, "\\n");
const lines = (all) => all.join("\r\n") + "\r\n";
const stampNow = () => new Date().toISOString().replace(/[-:]|\.\d+/g, "");

serve(async (r) => {
  const { method, path, user } = r;
  if (path.startsWith("/.well-known/")) return { status: 301, headers: { Location: "/calendars/" } };
  if (path === "/calendars" || path.startsWith("/calendars/")) return dav(r);
  if (!user) return { status: 401 };
  const p = person(user.id), { calendar, contacts } = p.books;
  switch (`${method} ${path}`) {
    case "GET /events": return { events: Object.entries(calendar.entries).filter(([, e]) => e.text.includes("BEGIN:VEVENT")).map(([file, e]) => {
      const event = e.text.slice(e.text.indexOf("BEGIN:VEVENT"));
      return { file, title: line(event, "SUMMARY"), place: line(event, "LOCATION"), start: line(event, "DTSTART"), end: line(event, "DTEND"), repeats: !!line(event, "RRULE") };
    }) };
    case "POST /events": {
      const { title, place, start, end } = r.json(), id = randomBytes(12).toString("hex");
      if (!String(title ?? "").trim() || ![start, end].every((d) => /^\d{8}T\d{6}Z$/.test(d)) || end < start) fail(400, "Check the title and the dates.");
      put(calendar, `${id}.ics`, lines(["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Attic//Calendar//EN", "BEGIN:VEVENT", `UID:${id}`, `DTSTAMP:${stampNow()}`, `DTSTART:${start}`, `DTEND:${end}`, `SUMMARY:${safe(title)}`, ...(place ? [`LOCATION:${safe(place)}`] : []), "END:VEVENT", "END:VCALENDAR"]));
      return {};
    }
    case "GET /contacts": return { contacts: Object.entries(contacts.entries).map(([file, e]) => ({ file, name: line(e.text, "FN"), phone: line(e.text, "(?:item\\d+\\.)?TEL"), email: line(e.text, "(?:item\\d+\\.)?EMAIL") })).sort((a, b) => a.name.localeCompare(b.name)) };
    case "POST /contacts": {
      const { name, phone, email } = r.json(), id = randomBytes(12).toString("hex");
      if (!String(name ?? "").trim()) fail(400, "Enter a name.");
      put(contacts, `${id}.vcf`, lines(["BEGIN:VCARD", "VERSION:3.0", `UID:${id}`, `FN:${safe(name)}`, `N:${safe(name)};;;;`, ...(phone ? [`TEL;TYPE=CELL:${safe(phone)}`] : []), ...(email ? [`EMAIL:${safe(email)}`] : []), "END:VCARD"]));
      return {};
    }
    case "POST /remove": {
      const { kind, file } = r.json();
      if (!Object.hasOwn(KINDS, kind) || !Object.hasOwn(p.books[kind].entries, file)) fail(404, "Already deleted.");
      remove(p.books[kind], file);
      return {};
    }
    case "GET /devices": return { user: user.name, devices: p.devices.map(({ id, name }) => ({ id, name })) };
    case "POST /devices": {
      // Letters that can't be confused, in groups of four.
      const password = Array.from(randomBytes(32), (b) => "abcdefghjkmnpqrstuvwxyz23456789"[b % 31]).join("").replace(/(.{4})(?=.)/g, "$1 ");
      p.devices.push({ id: randomBytes(6).toString("hex"), name: String(r.json().name || "Phone").slice(0, 60), user: user.name, hash: sha(password.replaceAll(" ", "")) });
      db.save();
      return { password };
    }
    case "POST /devices/remove": p.devices = p.devices.filter((d) => d.id !== r.json().id); db.save(); return {};
  }
});
