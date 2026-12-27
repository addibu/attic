import { t } from "./i18n.ts";
import { isTrashed } from "./listing.ts";
import type { Item, Kind } from "./types";

const DAY = 864e5;
/** How long things stay in the trash, as on the server. */
const KEPT = 30 * DAY;
const groups: { id: string; label: string; kinds: Kind[] }[] = [
  { id: "video", label: t("Videos and sounds"), kinds: ["video", "audio"] },
  { id: "archive", label: t("Archives"), kinds: ["archive"] },
  { id: "image", label: t("Images"), kinds: ["image"] },
  { id: "document", label: t("Documents"), kinds: ["document", "spreadsheet", "presentation", "pdf"] },
];
/** How the space used by one's own files is divided. The order is fixed: each part keeps its colour. */
export function usage(items: Item[], versions: number) {
  const mine = items.filter((i) => !i.owner && i.kind !== "folder").map((i) => ({ kind: i.kind, size: i.size, trashed: isTrashed(items, i) }));
  const sum = (keep: (i: (typeof mine)[number]) => boolean) => mine.filter(keep).reduce((n, i) => n + i.size, 0);
  return [
    ...groups.map(({ id, label, kinds }) => ({ id, label, size: sum((i) => !i.trashed && kinds.includes(i.kind)) })),
    { id: "versions", label: t("Old versions"), size: versions },
    { id: "trash", label: t("Trash"), size: sum((i) => i.trashed) },
  ];
}
export function share(part: number, whole: number) {
  const p = (part / whole) * 100;
  return p < 1 ? t("less than 1%") : t`${Math.round(p)}%`;
}
export const biggest = (items: Item[], n: number) =>
  items.filter((i) => !i.owner && i.kind !== "folder" && i.size > 0).sort((a, b) => b.size - a.size).slice(0, n);
/** What the trash will delete within seven days. */
export const soonErased = (items: Item[], now: number) =>
  items.filter((i) => !i.owner && i.trashedAt && Date.parse(i.trashedAt) + KEPT < now + 7 * DAY);
