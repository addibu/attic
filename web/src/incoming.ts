// What is about to be uploaded, compared with what is already there. No interface, no network.
import { childrenOf } from "./listing.ts";
import type { Item } from "./types";

/** A file with the folders that contain it, or an empty folder when `file` is missing. */
export interface Incoming { dirs: string[]; file?: File }

export const live = (all: Item[], parent: string | null, name: string, folder: boolean) =>
  childrenOf(all, parent).find((i) => !i.trashedAt && i.name === name && (i.kind === "folder") === folder);

export const existingFolder = (all: Item[], parent: string | null, name: string) => live(all, parent, name, true);

/** Existing folder where this path would arrive; `undefined` if it has yet to be created. */
export function landing(all: Item[], parent: string | null, dirs: string[]): string | null | undefined {
  let at = parent;
  for (const d of dirs) {
    const next = existingFolder(all, at, d);
    if (!next) return undefined;
    at = next.id;
  }
  return at;
}
/** The file already present in the same place under the same name. */
export function clash(all: Item[], parent: string | null, e: Incoming): Item | undefined {
  const at = e.file && landing(all, parent, e.dirs);
  return e.file && at !== undefined ? live(all, at, e.file.name.normalize("NFC"), false) : undefined;
}
/** The name the server will give if both are kept. */
export function freeName(all: Item[], old: Item): string {
  const taken = new Set(childrenOf(all, old.parentId).filter((i) => !i.trashedAt).map((i) => i.name));
  const dot = old.name.lastIndexOf(".");
  const [base, ext] = dot > 0 ? [old.name.slice(0, dot), old.name.slice(dot)] : [old.name, ""];
  let n = 2;
  while (taken.has(`${base} (${n})${ext}`)) n++;
  return `${base} (${n})${ext}`;
}
