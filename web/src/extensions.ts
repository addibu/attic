import { t } from "./i18n";
import { useSyncExternalStore } from "react";
import { call } from "./store";
import type { Item } from "./types";

export interface Contribution { id: string; title: string; entry: string; fileTypes: string[]; folders?: boolean; icon?: string }
/** A kind of address the person can give to the extension. */
export interface ConnectionKind { id: string; title: string; description: string; example: string; secret?: { title: string } }
export interface Connection { id: string; kind: string; name: string; url: string }
export interface Space { id: string; name: string; mine: boolean; members: { id: string; name: string }[] }
export interface Extension {
  id: string; enabled: boolean; changed: boolean; ready: boolean; error: string | null;
  /** `attic`, a GitHub address, or `null` if its folder was dropped in by hand. */
  source: string | null;
  /** Why its background task failed last time. */
  failure: string | null;
  // Absent when the manifest is invalid.
  name?: string; version?: string; description?: string; author?: string; permissions?: string[];
  connections?: ConnectionKind[];
  /** Script loaded into Attic's page. */
  script?: string;
  contributes?: Record<Slot, Contribution[]> & { setup?: { title: string; entry: string } };
}
export type Slot = "actions" | "viewers" | "pages" | "topbar" | "widgets" | "public";
export interface Mounted { ext: Extension; c: Contribution }

let all: Extension[] = [];
const listeners = new Set<() => void>();
export const useExtensions = () => useSyncExternalStore((l) => { listeners.add(l); return () => { listeners.delete(l); }; }, () => all);
export async function loadExtensions() {
  all = await call<Extension[]>("GET", "/api/extensions");
  for (const e of all.filter((e) => e.enabled && e.script)) {
    const src = `/extensions/${e.id}/${e.script}`;
    if (!document.querySelector(`script[src="${src}"]`)) document.head.append(Object.assign(document.createElement("script"), { type: "module", src }));
  }
  listeners.forEach((l) => l());
}
/** Full access: it acts everywhere, for everyone, and only the person who manages Attic turns it on. */
export const isFull = (e: Extension) => !!e.permissions?.includes("full");
export async function setEnabled(e: Extension, enabled: boolean) {
  await call("POST", `/api/extensions/${e.id}`, { enabled, permissions: e.permissions });
  // A script already running in the page cannot be removed from it.
  if (!enabled && e.script) return location.reload();
  await loadExtensions();
}

/** Its setup page has finished. */
export async function setReady(e: Extension) { await call("POST", `/api/extensions/${e.id}/ready`); await loadExtensions(); }

/** A request to the server, on behalf of this extension. */
export const rpc = <T,>(id: string, method: string, args: unknown[]) => call<T>("POST", `/api/extensions/${id}/call`, { method, args });
export const connectTo = (id: string, c: { kind: string; name: string; url: string; secret: string }) => call<Connection>("POST", `/api/extensions/${id}/connections`, c);
export const setMember = (id: string, space: string, user: string, member: boolean) => call<void>("POST", `/api/extensions/${id}/spaces/${space}/members`, { user, member });

/** What can be installed in one click. `version` is only known for the project's extensions. */
export interface Offer { id: string; name: string; description: string; author: string; source: string; version?: string }
export const catalogue = () => call<Offer[]>("GET", "/api/catalogue");
/** Installs without turning on, and returns the extension so that the person can read its permissions. */
export async function install(source: string, id?: string) {
  const made = await call<{ id: string }>("POST", "/api/extensions", { source, id });
  await loadExtensions();
  return all.find((e) => e.id === made.id)!;
}
export async function update(e: Extension) {
  const { updated } = await call<{ updated: boolean }>("POST", `/api/extensions/${e.id}/update`);
  await loadExtensions();
  return updated;
}
export async function uninstall(e: Extension) { await call("DELETE", `/api/extensions/${e.id}`); await loadExtensions(); }

const list = (exts: Extension[], slot: Slot): Mounted[] => exts.filter((e) => e.enabled).flatMap((ext) => ext.contributes![slot].map((c) => ({ ext, c })));
export const pages = (exts: Extension[]) => list(exts, "pages");
export const topbar = (exts: Extension[]) => list(exts, "topbar");
export const widgets = (exts: Extension[]) => list(exts, "widgets");
export const forFiles = (exts: Extension[], slot: "actions" | "viewers", files: Item[]) =>
  list(exts, slot).filter(({ c }) => files.every((f) => (f.kind === "folder" ? slot === "actions" && c.folders
    : !c.fileTypes.length || c.fileTypes.some((t) => f.name.toLowerCase().endsWith(t.toLowerCase())))));

const meaning: Record<string, string> = {
  full: t("Do anything in Attic, for everyone"),
  "files:read": t("Read all your files"),
  "files:write": t("Add, edit, rename, move and tag your files, and move them to the trash"),
  connections: t("Exchange data with the addresses you give it"),
  background: t("Work in the background, even when Attic is closed in your browser"),
  spaces: t("Share its data with the people on this Attic you choose"),
  public: t("Open pages to visitors without an account and receive their answers"),
  endpoints: t("Answer other software, at a secret address"),
};
/** What can let data out without the person choosing where it goes. */
export const leaks = (p: string) => p.startsWith("network:") || p === "public" || p === "endpoints";
export const explain = (p: string) =>
  meaning[p] ?? t`Exchange data with ${p.replace("network:https://", "")}`;
