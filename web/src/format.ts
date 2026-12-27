import { language, locale, t } from "./i18n.ts";
import type { Kind } from "./types";

const nb = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
export function size(o: number) {
  const units = [t("B"), t("KB"), t("MB"), t("GB"), t("TB")];
  let u = 0;
  while (o >= 1000 && u < 4) { o /= 1000; u++; }
  return `${o >= 100 ? Math.round(o) : nb.format(o)}\u00a0${units[u]}`;
}
export function date(iso: string) {
  const d = new Date(iso);
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(new Date()) - day(d)) / 864e5);
  if (diff === 0) return t`Today, ${d.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })}`;
  if (diff === 1) return t("Yesterday");
  return d.toLocaleDateString(locale, {
    day: "numeric", month: "short",
    year: d.getFullYear() === new Date().getFullYear() ? undefined : "numeric",
  });
}
/** "Safari on iPhone", based on what the browser announces. */
export function deviceName(agent: string | null) {
  const pick = (list: [RegExp, string][]) => list.find(([r]) => r.test(agent ?? ""))?.[1];
  const app = pick([[/Edg/, "Edge"], [/OPR/, "Opera"], [/Firefox|FxiOS/, "Firefox"], [/Chrome|CriOS/, "Chrome"], [/Safari/, "Safari"]]);
  const system = pick([[/iPhone/, "iPhone"], [/iPad/, "iPad"], [/Android/, "Android"], [/Mac OS/, "Mac"], [/Windows/, "Windows"], [/Linux/, "Linux"]]);
  return app && system ? t`${app} on ${system}` : app ?? system ?? t("Unknown device");
}
/** End date of a link or an invitation. */
export const until = (ms: number) => new Date(ms).toLocaleDateString(locale, { day: "numeric", month: "long", year: "numeric" });
/** The words go through `t` here: write plural(n, "file"). In English, zero takes the plural. */
export const plural = (n: number, one: string, many = one + "s") => `${n}\u00a0${t((language === "fr" ? n > 1 : n !== 1) ? many : one)}`;

export const kindLabel: Record<Kind, string> = {
  folder: t("Folder"), document: t("Document"), spreadsheet: t("Spreadsheet"), presentation: t("Presentation"),
  pdf: "PDF", image: t("Image"), video: t("Video"), audio: t("Audio"), archive: t("Archive"),
};

/** The cells of a CSV file. The separator is the one the first line uses most. */
export function cells(text: string, rows: number): string[][] {
  const first = text.split("\n", 1)[0];
  const cut = [";", ",", "\t"].map((c) => [c, first.split(c).length] as const).sort((a, b) => b[1] - a[1])[0][0];
  const all: string[][] = [[""]];
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i], row = all.at(-1)!;
    if (c === '"') { if (quoted && text[i + 1] === '"') { row[row.length - 1] += c; i++; } else quoted = !quoted; }
    else if (quoted) row[row.length - 1] += c;
    else if (c === cut) row.push("");
    else if (c === "\n") { if (all.length === rows) break; all.push([""]); }
    else if (c !== "\r") row[row.length - 1] += c;
  }
  if (all.at(-1)!.join("") === "") all.pop();
  return all;
}

/** "August 2026". Dates taken are in the camera's time: read as universal time. */
export const monthOf = (ms: number) => { const m = new Date(ms).toLocaleDateString(locale, { month: "long", year: "numeric", timeZone: "UTC" }); return m[0].toUpperCase() + m.slice(1); };
export const takenOn = (ms: number) => new Date(ms).toLocaleString(locale, { day: "numeric", month: "long", year: "numeric", hour: "2-digit", minute: "2-digit", timeZone: "UTC" });
export const dayOf = (ms: number) => { const d = new Date(ms).toLocaleDateString(locale, { weekday: "long", day: "numeric", month: "long" }); return d[0].toUpperCase() + d.slice(1); };
export const hour = (ms: number) => new Date(ms).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
