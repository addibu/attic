import type { Item, Kind } from "./types";

const groups: { id: string; label: string; kinds: Kind[] }[] = [
  { id: "video", label: "Videos and sound", kinds: ["video", "audio"] },
  { id: "archive", label: "Archives", kinds: ["archive"] },
  { id: "image", label: "Images", kinds: ["image"] },
  { id: "document", label: "Documents", kinds: ["document", "spreadsheet", "presentation", "pdf"] },
];
export const usage = (items: Item[]) =>
  groups.map((g) => ({ ...g, size: items.filter((i) => g.kinds.includes(i.kind)).reduce((n, i) => n + i.size, 0) }));
