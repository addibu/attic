import { randomBytes } from "node:crypto";
import { fail, serve, store, upload } from "./attic.mjs";
import { compose, headers, imap, parse, smtp, words } from "./mail.mjs";

// Passwords must be readable to sign in to the mail server: this file is only protected by the computer's own accounts.
const accounts = store("accounts");
const uid = (v) => (/^\d+$/.test(v ?? "") ? v : fail(400, "Message inconnu."));
const message = async (run, id) => {
  await run("SELECT INBOX");
  const got = (await run(`UID FETCH ${uid(id)} (BODY.PEEK[])`)).find((a) => a.parts.length);
  return got ? got.parts[0] : fail(404, "This message no longer exists.");
};

serve(async ({ method, path, query, user, json }) => {
  if (!user) return { status: 401 };
  const account = accounts.data[user.id];
  if (path === "/account" && method === "GET") return { address: account?.address ?? null };
  if (path === "/account" && method === "POST") {
    const n = json();
    const next = { address: String(n.address), user: String(n.user || n.address), password: String(n.password), imapHost: String(n.imapHost), imapPort: Number(n.imapPort) || 993, smtpHost: String(n.smtpHost), smtpPort: Number(n.smtpPort) || 465 };
    await imap(next, (run) => run("SELECT INBOX")).catch((e) => fail(502, e.message));
    accounts.data[user.id] = next; accounts.save();
    return {};
  }
  if (path === "/account" && method === "DELETE") { delete accounts.data[user.id]; accounts.save(); return {}; }
  if (!account) fail(409, "Add your email address first.");
  try {
    if (path === "/list") return await imap(account, async (run) => {
      const total = Number((await run("SELECT INBOX")).map((a) => /^\* (\d+) EXISTS/.exec(a.text)?.[1]).find(Boolean) ?? 0);
      if (!total) return { messages: [] };
      const got = await run(`FETCH ${Math.max(1, total - 49)}:${total} (UID FLAGS BODY.PEEK[HEADER.FIELDS (FROM SUBJECT DATE)])`);
      return { messages: got.filter((a) => a.parts.length).map((a) => { const h = headers(a.parts[0].toString("latin1")); return { uid: /UID (\d+)/.exec(a.text)?.[1], seen: /\\Seen/i.test(a.text), from: words(h.from), subject: words(h.subject), date: Date.parse(h.date) || 0 }; }).reverse() };
    });
    if (path === "/read") return await imap(account, async (run) => {
      const bytes = await message(run, query.get("uid")), h = headers(bytes.toString("latin1").split(/\r?\n\r?\n/)[0]), m = parse(bytes);
      await run(`UID STORE ${uid(query.get("uid"))} +FLAGS.SILENT (\\Seen)`);
      return { from: words(h.from), to: words(h.to), subject: words(h.subject), reply: h["message-id"], text: m.text, html: m.html, files: m.files.map((f) => ({ name: f.name, size: f.data.length })) };
    });
    if (path === "/keep" && method === "POST") {
      const { uid: id, file } = json(), f = parse(await imap(account, (run) => message(run, String(id)))).files[file] ?? fail(404, "This attachment no longer exists.");
      const kept = await upload(user.id, { name: f.name.replace(/[/\\\p{Cc}]/gu, "-").slice(0, 80) || "attachment" }, f.data);
      return { name: kept.name };
    }
    if (path === "/send" && method === "POST") {
      const n = json(), to = String(n.to).split(/[,;]/).map((a) => a.trim()).filter(Boolean);
      if (!to.length) fail(400, "Say who to write to.");
      await smtp(account, account.address, to, compose({ from: account.address, to, subject: String(n.subject), text: String(n.text), id: randomBytes(16).toString("hex"), reply: n.reply }));
      return {};
    }
  } catch (e) { fail(e.status ?? 502, e.message); }
});
