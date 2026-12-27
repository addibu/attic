import { language, t } from "./i18n";
import { useState } from "react";
import { Plus, X } from "lucide-react";
import { retag, useItems } from "./store";
import type { Item } from "./types";

/** An item's tags. Visible to everyone who can see it. */
export function Tags({ item, say, onSearch }: { item: Item; say: (t: string) => void; onSearch: (tag: string) => void }) {
  const [text, setText] = useState("");
  const known = [...new Set(useItems().flatMap((i) => i.tags))].filter((x) => !item.tags.includes(x)).sort((a, b) => a.localeCompare(b, language));
  const run = (add: string[], remove: string[]) => retag([item.id], add, remove).then(() => setText(""), (e: Error) => say(e.message));
  const editable = item.role !== "read";
  if (!editable && !item.tags.length) return null;
  return (
    <section><h3>{t("Tags")}</h3>
      {item.tags.length > 0 && <ul className="tags">{item.tags.map((x) => (
        <li key={x}><button onClick={() => onSearch(x)} title={t`Show everything tagged “${x}”`}>{x}</button>
          {editable && <button aria-label={t`Remove the tag ${x}`} onClick={() => run([], [x])}><X size={14} /></button>}</li>))}</ul>}
      {editable && <form className="new-tag" onSubmit={(e) => { e.preventDefault(); if (text.trim()) run([text.trim()], []); }}>
        <input value={text} onChange={(e) => setText(e.target.value)} list="known-tags" aria-label={t("New tag")} placeholder={t("Add a tag")} maxLength={50} />
        <button className="icon" aria-label={t("Add this tag")} disabled={!text.trim()}><Plus size={18} /></button>
        <datalist id="known-tags">{known.map((x) => <option key={x} value={x} />)}</datalist>
      </form>}
    </section>
  );
}
