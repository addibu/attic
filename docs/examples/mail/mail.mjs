// Just enough IMAP (RFC 3501), SMTP (RFC 5321) and MIME (RFC 2045) to read and send mail.
import net from "node:net";
import tls from "node:tls";

const local = (h) => ["localhost", "127.0.0.1"].includes(h);
/** Encrypted from the first byte, except towards this very computer. */
function open(host, port) {
  const s = local(host) ? net.connect(port, host) : tls.connect({ host, port, servername: net.isIP(host) ? undefined : host });
  return s.setTimeout(20_000, () => s.destroy(new Error("The mail server is not responding.")));
}
/** Reads a socket line by line, or by a number of bytes. */
function reader(socket) {
  let buffer = Buffer.alloc(0), wake, gone;
  const stop = (e) => { gone ??= e; wake?.(); };
  socket.on("data", (d) => { buffer = Buffer.concat([buffer, d]); wake?.(); }).on("error", stop).on("close", () => stop(new Error("The mail server closed the connection.")));
  const need = async (f) => { for (;;) { const n = f(); if (n > 0) { const out = buffer.subarray(0, n); buffer = buffer.subarray(n); return out; } if (gone) throw gone; if (buffer.length > 60e6) throw new Error("This message is too large."); await new Promise((r) => { wake = r; }); } };
  return { line: async () => (await need(() => buffer.indexOf("\r\n") + 2 - (buffer.includes("\r\n") ? 0 : 1))).toString("latin1").slice(0, -2), bytes: (n) => (n ? need(() => (buffer.length >= n ? n : 0)) : Buffer.alloc(0)) };
}

export async function imap({ imapHost, imapPort, user, password }, work) {
  const socket = open(imapHost, imapPort), { line, bytes } = reader(socket);
  let n = 0;
  /** Sends a command; returns each answer as text, with its literals (raw bytes) apart. */
  const run = async (command, ...literals) => {
    const tag = `a${++n}`, answers = [];
    socket.write(`${tag} ${command}${literals.length ? ` {${literals[0].length}}` : ""}\r\n`);
    for (let at = 0; ;) {
      let text = await line(); const parts = [];
      if (text.startsWith("+") && at < literals.length) { socket.write(literals[at++]); socket.write(literals[at] ? ` {${literals[at].length}}\r\n` : "\r\n"); continue; }
      for (let m; (m = /\{(\d+)\}$/.exec(text)); text += await line()) { if (Number(m[1]) > 60e6) throw new Error("This message is too large."); parts.push(Buffer.from(await bytes(Number(m[1])))); text = text.slice(0, m.index) + "\0"; }
      if (!text.startsWith(`${tag} `)) { answers.push({ text, parts }); continue; }
      if (text.startsWith(`${tag} OK`)) return answers;
      throw new Error(`The mail server refused: ${text.slice(tag.length + 1)}`);
    }
  };
  try {
    await line();
    // As literals, so any character is allowed in the name and password.
    await run("LOGIN", Buffer.from(user), Buffer.from(password));
    const out = await work(run);
    socket.write("z LOGOUT\r\n");
    return out;
  } finally { socket.end(); }
}

const LINE = /[\r\n]/;
export async function smtp({ smtpHost, smtpPort, user, password }, from, to, message) {
  if ([from, ...to].some((a) => !/^[^\s<>]+@[^\s<>]+$/.test(a) || LINE.test(a))) throw new Error("An address is not valid.");
  const socket = open(smtpHost, smtpPort), { line } = reader(socket);
  const say = async (text, code) => { if (text !== null) socket.write(`${text}\r\n`); let l; do l = await line(); while (l[3] === "-"); if (!l.startsWith(code)) throw new Error(`The outgoing server refused: ${l}`); };
  try {
    await say(null, "220"); await say("EHLO attic", "250");
    await say(`AUTH PLAIN ${Buffer.from(`\0${user}\0${password}`).toString("base64")}`, "235");
    await say(`MAIL FROM:<${from}>`, "250");
    for (const a of to) await say(`RCPT TO:<${a}>`, "25");
    await say("DATA", "354"); await say(`${message.replace(/^\./gm, "..")}\r\n.`, "250");
    socket.write("QUIT\r\n");
  } finally { socket.end(); }
}

// ---------- MIME ----------

const decode = (bytes, charset = "utf-8") => { try { return new TextDecoder(charset).decode(bytes); } catch { return new TextDecoder("windows-1252").decode(bytes); } };
const quoted = (s) => Buffer.from(s.replace(/=\r?\n/g, "").replace(/=([\da-f]{2})/gi, (_, h) => String.fromCharCode(parseInt(h, 16))), "latin1");
/** `=?utf-8?Q?caf=C3=A9?=` as readable text. */
export const words = (s = "") => decode(Buffer.from(s, "latin1")).replace(/(\?=)\s+(=\?)/g, "$1$2").replace(/=\?([^?*]+)[^?]*\?([bq])\?([^?]*)\?=/gi, (_, c, e, t) => decode(/b/i.test(e) ? Buffer.from(t, "base64") : quoted(t.replaceAll("_", " ")), c));
export function headers(text) {
  const out = {};
  for (const l of text.replace(/\r?\n[ \t]+/g, " ").split(/\r?\n/)) { const i = l.indexOf(":"); if (i > 0) out[l.slice(0, i).toLowerCase()] ??= l.slice(i + 1).trim(); }
  return out;
}
const param = (h = "", name) => {
  const star = new RegExp(`;\\s*${name}\\*=([^']*)'[^']*'([^;]+)`, "i").exec(h);
  if (star) { try { return decodeURIComponent(star[2]); } catch { /* the plain form below */ } }
  const m = new RegExp(`;\\s*${name}=(?:"([^"]*)"|([^;\\s]+))`, "i").exec(h);
  return m ? words(m[1] ?? m[2]) : undefined;
};
/** A message as { text, html, files }. */
export function parse(bytes, out = { text: "", html: "", files: [] }, depth = 0) {
  const raw = bytes.toString("latin1"), cut = /\r?\n\r?\n/.exec(raw), h = headers(cut ? raw.slice(0, cut.index) : raw), body = cut ? raw.slice(cut.index + cut[0].length) : "";
  const kind = h["content-type"] ?? "text/plain", type = kind.split(";")[0].trim().toLowerCase(), boundary = param(kind, "boundary");
  if (type.startsWith("multipart/") && boundary && depth < 10) {
    for (const part of `\r\n${body}`.split(`\n--${boundary}`).slice(1)) if (!part.startsWith("--")) parse(Buffer.from(part.replace(/^[^\n]*\n/, "").replace(/\r$/, ""), "latin1"), out, depth + 1);
    return out;
  }
  const how = (h["content-transfer-encoding"] ?? "").toLowerCase(), data = how === "base64" ? Buffer.from(body, "base64") : how === "quoted-printable" ? quoted(body) : Buffer.from(body, "latin1");
  const name = param(h["content-disposition"], "filename") ?? param(kind, "name");
  if (name || /^attachment/i.test(h["content-disposition"] ?? "") || !type.startsWith("text/")) out.files.push({ name: name ?? "attachment", type, data });
  else if (type === "text/html") out.html ||= decode(data, param(kind, "charset"));
  else out.text ||= decode(data, param(kind, "charset"));
  return out;
}
const encode = (s) => (/^[\x20-\x7e]*$/.test(s) ? s : (s.match(/.{1,12}/gsu) ?? []).map((p) => `=?utf-8?B?${Buffer.from(p).toString("base64")}?=`).join("\r\n "));
export function compose({ from, to, subject, text, id, reply }) {
  if ([from, subject, reply ?? "", ...to].some((v) => LINE.test(v))) throw new Error("A field contains a line break.");
  return [`From: ${from}`, `To: ${to.join(", ")}`, `Subject: ${encode(subject)}`, `Date: ${new Date().toUTCString().replace("GMT", "+0000")}`, `Message-ID: <${id}@${from.split("@")[1]}>`, ...(reply ? [`In-Reply-To: ${reply}`, `References: ${reply}`] : []),
    "MIME-Version: 1.0", "Content-Type: text/plain; charset=utf-8", "Content-Transfer-Encoding: base64", "", ...(Buffer.from(text).toString("base64").match(/.{1,76}/g) ?? [""])].join("\r\n");
}
