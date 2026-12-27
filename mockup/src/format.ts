import type { Kind } from "./types";

const nb = new Intl.NumberFormat("en-GB", { maximumFractionDigits: 1 });
export function size(o: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let u = 0;
  while (o >= 1000 && u < 4) { o /= 1000; u++; }
  return `${o >= 100 ? Math.round(o) : nb.format(o)}\u00a0${units[u]}`;
}
export function date(iso: string) {
  const d = new Date(iso);
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(new Date()) - day(d)) / 864e5);
  if (diff === 0) return `Today, ${d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}`;
  if (diff === 1) return "Yesterday";
  return d.toLocaleDateString("en-GB", {
    day: "numeric", month: "short",
    year: d.getFullYear() === new Date().getFullYear() ? undefined : "numeric",
  });
}
export const plural = (n: number, one: string, many = one + "s") => `${n}\u00a0${n > 1 ? many : one}`;

export const kindLabel: Record<Kind, string> = {
  folder: "Folder", document: "Document", spreadsheet: "Spreadsheet", presentation: "Presentation",
  pdf: "PDF", image: "Image", video: "Video", audio: "Audio", archive: "Archive",
};
