import { t } from "./i18n";
import { useEffect, useState } from "react";
import { Trash2 } from "lucide-react";
import { date, hour } from "./format";
import * as store from "./store";
import type { Item } from "./types";

/** An item's comments, visible to everyone who has access to it. */
export function Comments({ item }: { item: Item }) {
  const [all, setAll] = useState<store.Comment[]>([]);
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const load = () => store.comments(item).then(setAll, (e: Error) => setError(e.message));
  const run = (p: Promise<unknown>, done?: () => void) => { setError(""); p.then(() => { done?.(); return load(); }, (e: Error) => setError(e.message)); };
  useEffect(() => { load(); }, [item.id, item.comments]); // eslint-disable-line react-hooks/exhaustive-deps
  const when = (ms: number) => { const d = date(new Date(ms).toISOString()); return d.includes(",") ? d : `${d}, ${hour(ms)}`; };
  return (
    <section><h3>{t("Comments")}</h3>
      <ul className="comments">{all.map((c) => (
        <li key={c.id}><div><strong>{c.author}</strong><small>{when(c.created)}</small>
          {c.removable && <button className="icon" aria-label={t`Delete ${c.author}’s comment`} title={t("Delete")} onClick={() => run(store.removeComment(c))}><Trash2 size={15} /></button>}</div>
          <p>{c.text}</p></li>))}</ul>
      <form className="write" onSubmit={(e) => { e.preventDefault(); if (text.trim()) run(store.addComment(item, text.trim()), () => setText("")); }}>
        <textarea rows={2} value={text} maxLength={5000} aria-label={t("Your comment")} placeholder={item.shared || item.owner ? t("Write to the people who have access") : t("Write a note for later")}
          onChange={(e) => setText(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) e.currentTarget.form!.requestSubmit(); }} />
        <button className="btn" disabled={!text.trim()}>{t("Post")}</button>
      </form>
      {error && <p className="error" role="alert">{error}</p>}
    </section>
  );
}
