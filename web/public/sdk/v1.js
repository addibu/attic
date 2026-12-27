// SPDX-License-Identifier: MIT (text: extensions/LICENSE)
// Attic extension SDK, version 1. Exposes the global `attic` object.
// Documentation: docs/extensions.md. Types: /sdk/v1.d.ts
(() => {
  let port, next = 0;
  const waiting = new Map(), listeners = new Map();
  const paint = (theme) => {
    for (const [k, v] of Object.entries(theme.colors)) document.documentElement.style.setProperty(`--attic-${k}`, v);
    document.documentElement.style.colorScheme = theme.dark ? "dark" : "light";
  };
  const ready = new Promise((resolve) => {
    addEventListener("message", function start(e) {
      if (e.source !== parent || e.data?.type !== "attic:init") return;
      removeEventListener("message", start);
      port = e.ports[0];
      port.onmessage = ({ data }) => {
        if (data.event) {
          if (data.event === "theme") paint(data.value);
          (listeners.get(data.event) ?? []).forEach((f) => f(data.value));
          return;
        }
        const w = waiting.get(data.id);
        waiting.delete(data.id);
        if (data.error) w?.reject(new Error(data.error)); else w?.resolve(data.value);
      };
      port.postMessage({ method: "ready" });
      paint(e.data.context.theme);
      resolve(e.data.context);
    });
  });
  const call = async (method, ...args) => {
    await ready;
    return new Promise((resolve, reject) => {
      const id = next++;
      waiting.set(id, { resolve, reject });
      port.postMessage({ id, method, args });
    });
  };
  const api = (group, names) => Object.fromEntries(names.map((n) => [n, (...a) => call(`${group}.${n}`, ...a)]));
  // Many old files and old sites are not in UTF-8.
  const decode = (bytes) => { try { return new TextDecoder("utf-8", { fatal: true }).decode(bytes); } catch { return new TextDecoder("windows-1252").decode(bytes); } };
  const encode = (data) => new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(r.result.slice(r.result.indexOf(",") + 1));
    r.onerror = () => reject(r.error);
    r.readAsDataURL(new Blob([data]));
  });
  const readBytes = async (id) => new Uint8Array(await (await call("files.read", id)).arrayBuffer());
  // Escape closes the window, even when the cursor is inside the extension.
  addEventListener("keydown", async (e) => {
    if (e.key === "Escape" && !e.defaultPrevented && ["action", "viewer", "topbar", "setup"].includes((await ready).type)) call("ui.close");
  });
  window.attic = {
    context: () => ready,
    files: {
      ...api("files", ["list", "read", "create", "write", "createFolder", "rename", "move", "trash", "tag"]),
      readBytes,
      readText: async (id) => decode(await readBytes(id)),
    },
    storage: api("storage", ["get", "set", "remove", "list"]),
    spaces: api("spaces", ["create", "list", "invite", "rename", "delete", "leave", "get", "entries", "set", "remove"]),
    connections: {
      ...api("connections", ["list", "add", "remove"]),
      fetch: async (id, { body, ...options } = {}) => {
        const r = await call("connections.fetch", id, { ...options, body: body == null ? null : await encode(body) });
        const bytes = Uint8Array.from(atob(r.body), (c) => c.charCodeAt(0));
        return { status: r.status, ok: r.status >= 200 && r.status < 300, headers: r.headers, bytes: async () => bytes, text: async () => decode(bytes),
          json: async () => JSON.parse(decode(bytes)), blob: async () => new Blob([bytes], { type: r.headers["content-type"] ?? "" }) };
      },
    },
    publicPages: api("publicPages", ["create", "list", "update", "remove", "answers", "removeAnswer"]),
    endpoints: api("endpoints", ["create", "list", "remove"]),
    visitor: api("visitor", ["answer"]),
    setup: api("setup", ["done"]),
    ui: api("ui", ["toast", "badge", "openFolder", "showFile", "openLink", "close"]),
    on: (event, f) => { listeners.set(event, [...(listeners.get(event) ?? []), f]); },
  };
})();
