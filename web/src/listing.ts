// Computations on the file list, with no interface or network. Tested in tests/listing.test.ts.
import { language, t } from "./i18n.ts";
import type { Item } from "./types";

/** Made-up folder holding the items that others share with us. */
export const SHARED = "shared";

interface Index {
  byId: Map<string, Item>;
  children: Map<string | null, Item[]>;
  /** Items in the trash, themselves or through a folder above them. */
  trashed: Set<string>;
  /** Visible contents of each folder. */
  totals: Map<string, { size: number; count: number }>;
}
// Each list is only gone through once: the result serves every screen.
const cache = new WeakMap<Item[], Index>();

function index(all: Item[]): Index {
  const known = cache.get(all);
  if (known) return known;
  const ix: Index = { byId: new Map(), children: new Map(), trashed: new Set(), totals: new Map() };
  for (const i of all) {
    ix.byId.set(i.id, i);
    const siblings = ix.children.get(i.parentId);
    if (siblings) siblings.push(i);
    else ix.children.set(i.parentId, [i]);
  }
  const visit = (parent: string | null, inTrash: boolean) => {
    const total = { size: 0, count: 0 };
    for (const i of ix.children.get(parent) ?? []) {
      const trashed = inTrash || !!i.trashedAt;
      if (trashed) ix.trashed.add(i.id);
      const own = i.kind === "folder" ? visit(i.id, trashed) : { size: i.size, count: 1 };
      if (i.kind === "folder") ix.totals.set(i.id, own);
      if (i.trashedAt) continue;
      total.size += own.size;
      total.count += own.count;
    }
    return total;
  };
  visit(null, false);
  visit(SHARED, false);
  cache.set(all, ix);
  return ix;
}

export const byId = (all: Item[], id: string | null) => (id ? index(all).byId.get(id) : undefined);
export const childrenOf = (all: Item[], id: string | null) => index(all).children.get(id) ?? [];
export const isTrashed = (all: Item[], i: Item) => index(all).trashed.has(i.id);
export const sizeOf = (all: Item[], i: Item) => (i.kind === "folder" ? (index(all).totals.get(i.id)?.size ?? 0) : i.size);
export const countIn = (all: Item[], id: string) => index(all).totals.get(id)?.count ?? 0;

/** From the highest folder down to the item. */
export function pathOf(all: Item[], id: string | null): Item[] {
  const path: Item[] = [];
  for (let i = byId(all, id); i; i = byId(all, i.parentId)) path.unshift(i);
  return path;
}
/** Location to display: "My files / Photos", "Shared / Holidays". */
export const placeOf = (all: Item[], i: Item) => [i.owner ? t("Shared") : t("My files"), ...pathOf(all, i.parentId).map((p) => p.name)].join(" / ");
/** Can these items be stored in this folder? Not if read-only, nor inside themselves. */
export const canCopy = (all: Item[], ids: string[], target: string | null) =>
  byId(all, target)?.role !== "read" && !pathOf(all, target).some((p) => ids.includes(p.id));
/** What becomes of an item brought into this folder. From one space to another, it is a copy: each keeps their own. */
export function dropKind(all: Item[], ids: string[], target: string | null): "move" | "copy" | null {
  const to = byId(all, target);
  if (!canCopy(all, ids, target)) return null;
  const list = ids.map((id) => byId(all, id)).filter((i) => !!i);
  if (list.some((i) => !i.movable || i.owner !== (to?.owner ?? null))) return "copy";
  return list.some((i) => i.parentId !== target) ? "move" : null;
}

export type SortKey = "name" | "modified" | "size";
export interface Sort { key: SortKey; up: boolean }
export interface Wanted { view: string; folder: string | null; query: string; kind: string; days: string; sort: Sort }

/** A photo's moment: when it was taken, or else the file's date. */
export const takenAt = (i: Item) => i.taken ?? Date.parse(i.modified) - new Date(i.modified).getTimezoneOffset() * 6e4;
/** Without capitals or accents: "ete" finds "Été". */
const plain = (t: string) => t.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
/** The name or a tag contains the search. "#invoice" only looks in tags. */
const matches = (i: Item, q: string) => (q.startsWith("#") ? i.tags.some((t) => plain(t).startsWith(q.slice(1))) : plain(i.name).includes(q) || i.tags.some((t) => plain(t).includes(q)));
const names = new Intl.Collator(language, { numeric: true });
/** The rows to display: the view, the search, the filters, then the order, folders first. */
export function rowsFor(all: Item[], w: Wanted): Item[] {
  const live = (i: Item) => !isTrashed(all, i);
  const q = plain(w.query.trim());
  let rows: Item[];
  if (q && w.view === "trash") rows = all.filter((i) => i.trashedAt && !i.owner && matches(i, q));
  else if (q) rows = all.filter((i) => matches(i, q) && live(i));
  else if (w.view === "trash") rows = all.filter((i) => i.trashedAt && !i.owner);
  else if (w.view === "shared") rows = all.filter((i) => (i.shared || i.parentId === SHARED) && live(i));
  else if (w.view === "favourites") rows = all.filter((i) => i.starred && live(i));
  else if (w.view === "recents") rows = all.filter((i) => i.kind !== "folder" && live(i));
  else if (w.view === "photos") return all.filter((i) => (i.kind === "image" || i.kind === "video") && live(i)).sort((a, b) => takenAt(b) - takenAt(a) || names.compare(b.name, a.name));
  else rows = childrenOf(all, w.folder).filter(live);
  if (w.kind) rows = rows.filter((i) => i.kind === w.kind);
  if (w.days) rows = rows.filter((i) => Date.now() - Date.parse(i.modified) < Number(w.days) * 864e5);
  if (w.view === "recents" && !q) return rows.sort((a, b) => (a.added < b.added ? 1 : -1)).slice(0, 50);
  const dir = w.sort.up ? 1 : -1;
  const by = {
    name: (a: Item, b: Item) => names.compare(a.name, b.name),
    size: (a: Item, b: Item) => sizeOf(all, a) - sizeOf(all, b),
    modified: (a: Item, b: Item) => Date.parse(a.modified) - Date.parse(b.modified),
  }[w.sort.key];
  return rows.sort((a, b) => Number(b.kind === "folder") - Number(a.kind === "folder") || dir * by(a, b) || names.compare(a.name, b.name));
}
