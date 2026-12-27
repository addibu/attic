// The only file that touches the data. Today everything lives in memory;
// later each function will call the Rust API without the screens changing.
import { useSyncExternalStore } from "react";
import { ME, seed } from "./seed";
import type { Item, Kind, PublicLink, Share } from "./types";

let items: Item[] = seed;
const listeners = new Set<() => void>();
const set = (next: Item[]) => { items = next; listeners.forEach((l) => l()); };
const patch = (ids: string[], p: Partial<Item>) =>
  set(items.map((i) => (ids.includes(i.id) ? { ...i, ...p } : i)));

export const useItems = () =>
  useSyncExternalStore((l) => { listeners.add(l); return () => { listeners.delete(l); }; }, () => items);

// ---------- Reading ----------
export const byId = (all: Item[], id: string | null) => all.find((i) => i.id === id);

export function pathOf(all: Item[], id: string | null): Item[] {
  const path: Item[] = [];
  for (let i = byId(all, id); i; i = byId(all, i.parentId)) path.unshift(i);
  return path;
}
/** An item is in the trash if it, or a folder above it, is there. */
export const isTrashed = (all: Item[], i: Item) => pathOf(all, i.id).some((p) => p.trashedAt);

export function descendants(all: Item[], id: string): Item[] {
  return all.filter((i) => i.parentId === id).flatMap((i) => [i, ...descendants(all, i.id)]);
}
export const sizeOf = (all: Item[], i: Item) =>
  i.kind === "folder" ? descendants(all, i.id).reduce((n, d) => n + d.size, 0) : i.size;

export const isBackedUp = (all: Item[], i: Item) =>
  i.kind === "folder" ? descendants(all, i.id).every((d) => d.backedUp) : i.backedUp;

// ---------- Writing ----------
const newItem = (p: Pick<Item, "name" | "kind" | "parentId"> & Partial<Item>): Item => ({
  id: crypto.randomUUID(), size: 0, modified: new Date().toISOString(), ownerId: ME,
  starred: false, trashedAt: null, shares: [], link: null, backedUp: false, ...p,
});

/** Adds "(2)", "(3)"… if the name is already taken in the folder. */
function freeName(name: string, parentId: string | null) {
  const taken = new Set(items.filter((i) => i.parentId === parentId && !i.trashedAt).map((i) => i.name));
  if (!taken.has(name)) return name;
  const dot = name.lastIndexOf(".");
  const [base, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
  let n = 2;
  while (taken.has(`${base} (${n})${ext}`)) n++;
  return `${base} (${n})${ext}`;
}

export function create(p: Pick<Item, "name" | "kind" | "parentId"> & Partial<Item>) {
  const item = newItem({ ...p, name: freeName(p.name, p.parentId) });
  set([...items, item]);
  return item;
}
export const rename = (id: string, name: string) => patch([id], { name, modified: new Date().toISOString() });
export const star = (ids: string[], starred: boolean) => patch(ids, { starred });
export const trash = (ids: string[]) => patch(ids, { trashedAt: new Date().toISOString() });
export const setShares = (id: string, shares: Share[]) => patch([id], { shares });
export const setLink = (id: string, link: PublicLink | null) => patch([id], { link });

export function restore(ids: string[]) {
  set(items.map((i) => {
    if (!ids.includes(i.id)) return i;
    const parent = byId(items, i.parentId);
    // The original folder is gone: put the item back at the root.
    const parentId = parent && !isTrashed(items, parent) ? i.parentId : null;
    return { ...i, trashedAt: null, parentId };
  }));
}
export function destroy(ids: string[]) {
  const gone = new Set(ids.flatMap((id) => [id, ...descendants(items, id).map((d) => d.id)]));
  set(items.filter((i) => !gone.has(i.id)));
}
export const canMove = (all: Item[], ids: string[], target: string | null) =>
  !pathOf(all, target).some((p) => ids.includes(p.id)) &&
  ids.some((id) => byId(all, id)?.parentId !== target);

export function move(ids: string[], target: string | null) {
  if (canMove(items, ids, target)) patch(ids, { parentId: target });
}

const EXT: [RegExp, Kind][] = [
  [/\.(jpe?g|png|gif|webp|avif|heic|svg|tiff?)$/i, "image"],
  [/\.(mp4|mkv|mov|webm|avi)$/i, "video"],
  [/\.(mp3|flac|ogg|wav|m4a|opus)$/i, "audio"],
  [/\.pdf$/i, "pdf"],
  [/\.(ods|xlsx?|csv)$/i, "spreadsheet"],
  [/\.(odp|pptx?)$/i, "presentation"],
  [/\.(zip|tar|gz|zst|7z|rar|tgz)$/i, "archive"],
];
export const kindOf = (name: string): Kind => EXT.find(([r]) => r.test(name))?.[1] ?? "document";
