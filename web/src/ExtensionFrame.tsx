import { language, t } from "./i18n";
import { useEffect, useRef, useState, type RefObject } from "react";
import { isFull, rpc, setReady, type Connection, type ConnectionKind, type Contribution, type Mounted, type Space } from "./extensions";
import { ConnectDialog, LinkDialog, MembersDialog } from "./ExtensionDialogs";
import { doorUrl, go, showItem } from "./route";
import * as store from "./store";
import { SHARED, byId, isTrashed } from "./listing";
import type { Item } from "./types";

const colors = { text: "--text", muted: "--muted", border: "--line", background: "--sheet", surface: "--background", accent: "--accent", "on-accent": "--on-accent" };
/** The colours the person chose, as the browser computes them. */
function theme() {
  const probe = document.body.appendChild(document.createElement("i"));
  const read = (v: string) => { probe.style.color = `var(${v})`; return getComputedStyle(probe).color; };
  const out = { dark: getComputedStyle(document.documentElement).colorScheme === "dark" || (document.documentElement.dataset.theme !== "light" && matchMedia("(prefers-color-scheme: dark)").matches),
    colors: Object.fromEntries(Object.entries(colors).map(([k, v]) => [k, read(v)])) };
  probe.remove();
  return out;
}
const text = (v: unknown): string => { if (typeof v !== "string") throw new Error(t("A text is expected.")); return v; };
const texts = (v: unknown): string[] => { if (!Array.isArray(v)) throw new Error(t("A list is expected.")); return v.map(text); };
const textOrNull = (v: unknown) => (v == null ? null : text(v));
const content = (v: unknown): BlobPart => { if (v instanceof Blob || typeof v === "string" || v instanceof ArrayBuffer || ArrayBuffer.isView(v)) return v as BlobPart; throw new Error(t("The content must be a string, a Blob or bytes.")); };

/** What an extension sees of a file: the fields promised by the SDK, nothing more. */
const shown = ({ id, parentId, name, kind, size, modified, starred, owner, role, tags }: Item) =>
  ({ id, parentId: parentId === SHARED ? null : parentId, name, kind, size, modified, starred, owner, editable: role !== "read", tags });

type Post = (m: { event: string; value?: unknown }) => void;
/**
 * Isolated frame where an extension page runs. It has neither the session nor the page:
 * everything goes through `answer`, which checks the permissions on every request.
 */
export function Sandbox({ id, name, c, free, context, answer, post }: {
  /** Full access: the page is no longer isolated. */
  free?: boolean;
  id: string; name: string; c: Contribution; context: object; answer: (method: unknown, args: unknown[]) => Promise<unknown>; post?: RefObject<Post>;
}) {
  const [state, setState] = useState<"waiting" | "ok" | "silent">("waiting");
  const frame = useRef<HTMLIFrameElement>(null);
  const port = useRef<MessagePort | null>(null);
  const latest = useRef(answer);
  latest.current = answer;
  if (post) post.current = (m) => port.current?.postMessage(m);

  const start = () => {
    port.current?.close();
    const ch = new MessageChannel();
    port.current = ch.port1;
    ch.port1.onmessage = async ({ data }) => {
      if (data?.method === "ready") return setState("ok");
      let reply: object;
      try { reply = { id: data?.id, value: await latest.current(data?.method, Array.isArray(data?.args) ? data.args : []) }; }
      catch (e) { reply = { id: data?.id, error: (e as Error).message }; }
      ch.port1.postMessage(reply);
    };
    // Isolated frame: its origin is empty, "*" is the only possible target. Only this frame receives the message.
    frame.current?.contentWindow?.postMessage({ type: "attic:init", context: { language, contribution: c.id, files: [], ...context, theme: theme() } }, "*", [ch.port2]);
  };
  useEffect(() => {
    const t = setTimeout(() => setState((s) => (s === "waiting" ? "silent" : s)), 5000);
    return () => { clearTimeout(t); port.current?.close(); };
  }, []);
  useEffect(() => {
    // The appearance is written on <html>: we tell the extension when it changes.
    const o = new MutationObserver(() => port.current?.postMessage({ event: "theme", value: theme() }));
    o.observe(document.documentElement, { attributes: true, attributeFilter: ["data-color", "data-theme"] });
    const dark = matchMedia("(prefers-color-scheme: dark)"), tell = () => port.current?.postMessage({ event: "theme", value: theme() });
    dark.addEventListener("change", tell);
    return () => { o.disconnect(); dark.removeEventListener("change", tell); };
  }, []);

  if (state === "silent") return <p className="page">{t`“${name}” didn’t start. Try another browser; if it keeps happening, tell the extension’s author.`}</p>;
  return <iframe ref={frame} className="extension" title={t`${name}: ${c.title}`} sandbox={free ? undefined : "allow-scripts allow-forms"} src={`/extensions/${id}/${c.entry}`} onLoad={start} />;
}

/** A question put to the person, in an Attic window that the extension does not control. */
type Ask =
  | { t: "connect"; kind: ConnectionKind; done: (c: Connection | null) => void }
  | { t: "members"; space: Space; done: (v: null) => void }
  | { t: "link"; url: string; done: (v: null) => void };

export function ExtensionFrame({ ext, c, type, files, say, onClose }: Mounted & {
  type: "action" | "viewer" | "page" | "topbar" | "widget" | "setup"; files: Item[]; say: (t: string) => void; onClose: () => void;
}) {
  const all = store.useItems();
  const post = useRef<Post>(() => {});
  const [ask, setAsk] = useState<Ask | null>(null);
  const send = async (file: File, parentId: string | null, replace?: string) => {
    const item = await store.upload(file, parentId, { replace });
    await store.refresh();
    return shown(item);
  };
  const may = (p: string) => isFull(ext) || ext.permissions!.includes(p);

  const answer = async (method: unknown, a: unknown[]): Promise<unknown> => {
    // Always the current list: an extension often reads back what it has just written.
    const all = store.currentItems();
    const need = (p: string) => { if (!may(p)) throw new Error(t`Permission “${p}” is missing from the manifest.`); };
    const wait = <T,>(make: (done: (v: T) => void) => Ask) => new Promise<T>((ok, no) => {
      if (ask) return no(new Error(t("A dialog is already open.")));
      setAsk(make((v) => { setAsk(null); ok(v); }));
    });
    switch (method) {
      case "files.list": need("files:read"); return all.filter((i) => !isTrashed(all, i)).map(shown);
      case "files.read": {
        const id = text(a[0]);
        if (!files.some((f) => f.id === id)) need("files:read");
        const item = byId(all, id);
        if (!item || item.kind === "folder" || isTrashed(all, item)) throw new Error(t("This file no longer exists."));
        const r = await fetch(store.fileUrl(item));
        if (!r.ok) throw new Error(t("This file could not be read."));
        return r.blob();
      }
      case "files.create": need("files:write"); return send(new File([content(a[1])], text(a[0])), textOrNull(a[2]));
      case "files.write": {
        need("files:write");
        const old = byId(all, text(a[0]));
        if (!old || old.kind === "folder" || isTrashed(all, old)) throw new Error(t("This file no longer exists."));
        if (old.role === "read") throw new Error(t("This file is shared as read-only."));
        return send(new File([content(a[1])], old.name), old.parentId === SHARED ? null : old.parentId, old.id);
      }
      case "files.createFolder": need("files:write"); return shown(await store.createFolder(text(a[0]), textOrNull(a[1])));
      case "files.rename": need("files:write"); return void await store.rename(text(a[0]), text(a[1]));
      case "files.move": need("files:write"); return void await store.move(texts(a[0]), textOrNull(a[1]));
      case "files.trash": need("files:write"); return void await store.trash(texts(a[0]));
      case "files.tag": {
        need("files:write");
        const { add, remove } = (a[1] ?? {}) as { add?: unknown; remove?: unknown };
        return void await store.retag(texts(a[0]), texts(add ?? []), texts(remove ?? []));
      }
      case "ui.toast": return say(`${ext.name} : ${text(a[0]).slice(0, 200)}`);
      case "ui.badge": await rpc(ext.id, "ui.badge", a); return store.refresh();
      case "ui.openFolder": onClose(); return go("files", textOrNull(a[0]));
      case "ui.showFile": {
        const item = byId(all, text(a[0]));
        if (!item || isTrashed(all, item)) throw new Error(t("This file no longer exists."));
        if (type !== "page") onClose();
        return showItem(item);
      }
      case "ui.openLink": {
        const url = new URL(text(a[0]));
        if (url.protocol !== "https:" && url.protocol !== "http:") throw new Error(t("Only http and https addresses can be opened."));
        return wait<null>((done) => ({ t: "link", url: url.href, done }));
      }
      case "setup.done":
        if (type !== "setup") throw new Error(t("setup.done() can only be called from the setup page."));
        await setReady(ext); say(t`“${ext.name}” is ready.`);
        return onClose();
      case "ui.close": return type === "widget" ? undefined : onClose();
      case "connections.add": {
        need("connections");
        const kind = ext.connections?.find((k) => k.id === a[0]);
        if (!kind) throw new Error(t`“${String(a[0])}” is not in connections.`);
        return wait<Connection | null>((done) => ({ t: "connect", kind, done }));
      }
      case "spaces.invite": {
        need("spaces");
        const space = (await rpc<Space[]>(ext.id, "spaces.list", [])).find((s) => s.id === a[0]);
        if (!space?.mine) throw new Error(t("Only the person who created this space can choose its members."));
        return wait<null>((done) => ({ t: "members", space, done }));
      }
      case "publicPages.create": case "publicPages.list": {
        const got = await rpc<{ token: string }[] | { token: string }>(ext.id, method, a);
        const full = <T extends { token: string }>(p: T) => ({ ...p, url: doorUrl("page", p.token) });
        return Array.isArray(got) ? got.map(full) : full(got);
      }
      case "endpoints.create": case "endpoints.list": {
        const got = await rpc<{ path: string }[] | { path: string }>(ext.id, method, a);
        const full = <T extends { path: string }>(p: T) => ({ ...p, url: location.origin + p.path });
        return Array.isArray(got) ? got.map(full) : full(got);
      }
      default:
        // The rest happens entirely on the server, which checks the permissions too.
        if (typeof method === "string" && /^(storage|spaces|connections|publicPages|endpoints)\.\w+$/.test(method)) return rpc(ext.id, method, a);
        throw new Error(t`Unknown method: ${String(method)}`);
    }
  };

  useEffect(() => { if (may("files:read")) post.current({ event: "files" }); }, [all]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!may("spaces")) return;
    // What others write appears within seconds. The starting state is noted right away:
    // a change made while opening must not go unnoticed.
    let last: string | undefined;
    const look = async () => {
      if (document.hidden) return;
      const now = await rpc<string>(ext.id, "spaces.stamp", []).catch(() => last);
      if (last !== undefined && now !== last) post.current({ event: "spaces" });
      last = now;
    };
    look();
    const t = setInterval(look, 3000);
    return () => clearInterval(t);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <>
      <Sandbox free={isFull(ext)} id={ext.id} name={ext.name!} c={c} context={{ type, files: files.map(shown) }} answer={answer} post={post} />
      {ask?.t === "connect" && <ConnectDialog ext={ext} kind={ask.kind} onDone={ask.done} />}
      {ask?.t === "members" && <MembersDialog ext={ext} space={ask.space} onClose={() => ask.done(null)} />}
      {ask?.t === "link" && <LinkDialog ext={ext} url={ask.url} onClose={() => ask.done(null)} />}
    </>
  );
}
