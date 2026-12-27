// Texts are written in English in the code. fr.ts gives their French translation, and a test checks that none is missing.
import { fr } from "./fr.ts";

export type Language = "fr" | "en";
const KEY = "attic-language";
/** The language chosen on this device, or else the browser's. Outside a browser (tests): English. */
function find(): Language {
  if (typeof document === "undefined") return "en";
  try { const kept = localStorage.getItem(KEY); if (kept === "fr" || kept === "en") return kept; } catch { /* storage blocked */ }
  for (const l of navigator.languages) { if (/^fr/i.test(l)) return "fr"; if (/^en/i.test(l)) return "en"; }
  return "en";
}
export const language = find();
/** For dates and numbers: the browser's locale if it matches, so that "en-US" keeps its conventions. */
export const locale = language === "fr" ? "fr-FR" : typeof document === "undefined" ? "en-GB" : navigator.languages.find((l) => /^en/i.test(l)) ?? "en-GB";
if (typeof document !== "undefined") document.documentElement.lang = language;

/** Reloads the page: some texts are computed only once, at startup. */
export function setLanguage(l: Language) {
  try { localStorage.setItem(KEY, l); } catch { /* storage blocked: this choice cannot be remembered */ }
  location.reload();
}

type Value = string | number | boolean | null | undefined;
export const fill = (text: string, values: Value[]) =>
  text.replace(/\{(\d)\}/g, (_, n) => { const v = values[+n]; return v == null || typeof v === "boolean" ? "" : String(v); });
/** t("Close"), or t`Remove ${name}`: the key is then "Remove {0}". */
export function t(text: string | TemplateStringsArray, ...values: Value[]): string {
  const key = typeof text === "string" ? text : text.reduce((all, s, n) => `${all}{${n - 1}}${s}`);
  const found = language === "fr" ? fr[key] ?? key : key;
  const said = typeof text === "string" ? found : fill(found, values);
  // A quotation mark does not stay alone at the end of a line.
  return said.includes("«") ? said.replaceAll("« ", "«\u00a0").replaceAll(" »", "\u00a0»") : said;
}
