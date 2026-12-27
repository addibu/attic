// What a background task sees: the same methods as in a page, without a document or a window.
"use strict";
(() => {
  const host = globalThis.__host;
  delete globalThis.__host;
  const call = async (method, ...args) => {
    const r = JSON.parse(host(method, JSON.stringify(args)));
    if ("error" in r) throw new Error(r.error);
    return r.value;
  };
  const ABC = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const back = new Uint8Array(128);
  [...ABC].forEach((c, n) => { back[c.charCodeAt(0)] = n; });
  const bytes = (b64) => {
    const n = b64.length, out = new Uint8Array((n * 3) / 4 - (b64.endsWith("==") ? 2 : b64.endsWith("=") ? 1 : 0));
    for (let i = 0, o = 0; i < n; i += 4) {
      const v = (back[b64.charCodeAt(i)] << 18) | (back[b64.charCodeAt(i + 1)] << 12) | (back[b64.charCodeAt(i + 2) & 127] << 6) | back[b64.charCodeAt(i + 3) & 127];
      out[o++] = v >> 16; if (o < out.length) out[o++] = v >> 8; if (o < out.length) out[o++] = v;
    }
    return out;
  };
  const base64 = (data) => {
    if (typeof data === "string") return host("text.encode", JSON.stringify([data]));
    const b = data instanceof Uint8Array ? data : new Uint8Array(data), out = [];
    for (let i = 0; i < b.length; i += 3) {
      const v = (b[i] << 16) | ((b[i + 1] ?? 0) << 8) | (b[i + 2] ?? 0);
      out.push(ABC[v >> 18], ABC[(v >> 12) & 63], i + 1 < b.length ? ABC[(v >> 6) & 63] : "=", i + 2 < b.length ? ABC[v & 63] : "=");
    }
    return out.join("");
  };
  const text = (b64) => host("text.decode", JSON.stringify([b64]));
  // Same types as in web/src/store.ts.
  const kinds = [[/\.(jpe?g|png|gif|webp|avif|heic|bmp|svg|tiff?)$/i, "image"], [/\.(mp4|mkv|mov|webm|avi)$/i, "video"], [/\.(mp3|flac|ogg|wav|m4a|opus)$/i, "audio"],
    [/\.pdf$/i, "pdf"], [/\.(ods|xlsx?|csv)$/i, "spreadsheet"], [/\.(odp|pptx?)$/i, "presentation"], [/\.(zip|tar|gz|zst|7z|rar|tgz)$/i, "archive"]];
  const file = (i) => ({ id: i.id, parentId: i.parentId, name: i.name, kind: i.folder ? "folder" : kinds.find(([r]) => r.test(i.name))?.[1] ?? "document", size: i.size,
    modified: new Date(i.modified).toISOString(), starred: i.starred, owner: i.owner, editable: i.role !== "read", tags: i.tags });
  const group = (name, methods) => Object.fromEntries(methods.map((m) => [m, (...a) => call(`${name}.${m}`, ...a)]));
  let handler;
  globalThis.console = Object.fromEntries(["log", "info", "warn", "error", "debug"].map((k) => [k, (...a) => { host("log", JSON.stringify([a.map((x) => (typeof x === "string" ? x : x instanceof Error ? String(x) : JSON.stringify(x))).join(" ")])); }]));
  globalThis.attic = {
    background: (f) => { handler = f; },
    files: {
      list: async () => (await call("files.list")).map(file),
      readText: async (id) => text(await call("files.base64", id)),
      readBytes: async (id) => bytes(await call("files.base64", id)),
      create: async (name, content, parentId = null) => file(await call("files.create", name, base64(content), parentId)),
      write: async (id, content) => file(await call("files.write", id, base64(content))),
      createFolder: async (name, parentId = null) => file(await call("files.createFolder", name, parentId)),
      rename: async (id, name) => { await call("files.rename", id, name); },
      move: async (ids, parentId) => { await call("files.move", ids, parentId); },
      trash: async (ids) => { await call("files.trash", ids); },
      tag: async (ids, change) => { await call("files.tag", ids, change); },
    },
    storage: group("storage", ["get", "set", "remove", "list"]),
    spaces: group("spaces", ["create", "list", "rename", "delete", "leave", "get", "entries", "set", "remove"]),
    publicPages: group("publicPages", ["create", "list", "update", "remove", "answers", "removeAnswer"]),
    endpoints: group("endpoints", ["create", "list", "remove"]),
    connections: {
      ...group("connections", ["list", "remove"]),
      fetch: async (id, options = {}) => {
        const { body, ...rest } = options;
        const r = await call("connections.fetch", id, { ...rest, body: body == null ? null : base64(body) });
        return { status: r.status, ok: r.status >= 200 && r.status < 300, headers: r.headers, text: async () => text(r.body), json: async () => JSON.parse(text(r.body)), bytes: async () => bytes(r.body) };
      },
    },
    ui: { badge: (n) => call("ui.badge", n) },
  };
  globalThis.__ready = () => typeof handler === "function";
  globalThis.__run = async (event) => {
    const e = JSON.parse(event);
    if (e.files) e.files = e.files.map(file);
    if (e.type === "request") { const raw = e.body; e.text = async () => text(raw); e.json = async () => JSON.parse(text(raw)); e.bytes = async () => bytes(raw); delete e.body; }
    const out = await handler(e);
    if (e.type !== "request") return "null";
    if (out == null) return JSON.stringify({ status: 204, headers: {}, body: "" });
    return JSON.stringify({ status: out.status ?? 200, headers: out.headers ?? {}, body: out.body == null ? "" : base64(out.body) });
  };
})();
