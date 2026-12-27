import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { fr } from "../src/fr.ts";

/** Every key passed to `t` or `plural`, read from the code. */
export function keys() {
  const found = new Set<string>();
  const text = (s: string) => s.replace(/\\n/g, "\n").replace(/\\u00a0/g, "\u00a0").replace(/\\(["`\\$])/g, "$1");
  /** A template starts at `at`: returns its key and where it ends. Nested templates are read separately. */
  const template = (code: string, at: number) => {
    let key = "", n = 0, i = at;
    while (code[i] !== "`") {
      if (code[i] === "\\") { key += code.slice(i, i + 2); i += 2; }
      else if (code.startsWith("${", i)) { key += `{${n++}}`; i = expression(code, i + 2) + 1; }
      else key += code[i++];
    }
    return { key: text(key), end: i };
  };
  const expression = (code: string, at: number): number => {
    let depth = 0, i = at;
    for (; depth || code[i] !== "}"; i++) {
      if (code[i] === "{") depth++;
      else if (code[i] === "}") depth--;
      else if (code[i] === '"') { for (i++; code[i] !== '"'; i++) if (code[i] === "\\") i++; }
      else if (code[i] === "`") i = template(code, i + 1).end;
    }
    return i;
  };
  for (const f of readdirSync("src").filter((f) => /\.tsx?$/.test(f) && !/^(fr|i18n)\.ts$/.test(f))) {
    const code = readFileSync(`src/${f}`, "utf8").replace(/^\s*(\/\/|\/?\*).*$/gm, "");
    for (const m of code.matchAll(/(?<![\w.])t\("((?:[^"\\]|\\.)*)"/g)) found.add(text(m[1]));
    for (const m of code.matchAll(/(?<![\w.])t`/g)) found.add(template(code, m.index + 2).key);
    for (const m of code.matchAll(/plural\([^"]*?"([^"]+)"(?:, "([^"]+)")?\)/g)) { found.add(m[1]); found.add(m[2] ?? `${m[1]}s`); }
  }
  return found;
}
const holes = (s: string) => [...s.matchAll(/\{\d\}/g)].map((m) => m[0]).sort().join();

test("every text of the interface has its French translation", () => {
  const used = keys();
  assert.ok(used.size > 300);
  assert.deepEqual([...used].filter((k) => !(k in fr)), [], "to be added to src/fr.ts");
  assert.deepEqual(Object.keys(fr).filter((k) => !used.has(k)), [], "to be removed from src/fr.ts");
});
test("a translation keeps the values of the original text", () => {
  assert.deepEqual(Object.entries(fr).filter(([en, text]) => holes(en) !== holes(text)), []);
});
