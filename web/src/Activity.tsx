import { t } from "./i18n";
import { Fragment, useEffect, useState } from "react";
import { ArchiveRestore, FilePlus2, FolderInput, MessageSquare, Pencil, PenLine, Share2, Trash2, type LucideIcon } from "lucide-react";
import { dayOf, hour } from "./format";
import { byId } from "./listing";
import * as store from "./store";
import type { Item } from "./types";

const icons: Record<string, LucideIcon> = { add: FilePlus2, change: PenLine, rename: Pencil, move: FolderInput, trash: Trash2, restore: ArchiveRestore, share: Share2, comment: MessageSquare };
/** What happened, without the item's name. */
function what(e: store.Event) {
  const who = e.actor ?? t("A former account");
  switch (e.kind) {
    case "add": return e.me ? t("You added") : t`${who} added`;
    case "change": return e.me ? t("You changed") : t`${who} changed`;
    case "rename": return e.me ? t`You renamed “${e.detail}” to` : t`${who} renamed “${e.detail}” to`;
    case "move": return e.me ? t("You moved") : t`${who} moved`;
    case "trash": return e.me ? t("You moved to the trash") : t`${who} moved to the trash`;
    case "restore": return e.me ? t("You restored") : t`${who} restored`;
    case "share": return e.me ? t`You shared with ${e.detail}` : t`${who} shared with ${e.detail}`;
    default: return e.me ? t("You commented on") : t`${who} commented on`;
  }
}

/** The log: of everything one can see, or of a single item. */
export function Activity({ item, onOpen }: { item?: string; onOpen?: (i: Item) => void }) {
  const { items } = store.useAttic();
  const [log, setLog] = useState<{ events: store.Event[]; more: boolean } | null>(null);
  const [error, setError] = useState("");
  const load = (before?: number) => store.activity(item, before).then((l) => setLog((old) => (before && old ? { events: [...old.events, ...l.events], more: l.more } : l)), (e: Error) => setError(e.message));
  // The file list changes when something happens: so does the log.
  useEffect(() => { load(); }, [item, items]); // eslint-disable-line react-hooks/exhaustive-deps
  /** Lines whose items are all displayed. */
  const [wide, setWide] = useState<number[]>([]);
  const days: [string, store.Event[][]][] = [];
  for (const e of log?.events ?? []) {
    const d = dayOf(e.at);
    if (days.at(-1)?.[0] !== d) days.push([d, []]);
    const lines = days.at(-1)![1], last = lines.at(-1)?.at(-1);
    // Ten files uploaded at once fit on one line. A renaming gets its own: it mentions the former name.
    if (!item && last && last.kind === e.kind && e.kind !== "rename" && last.actor === e.actor && last.me === e.me && last.detail === e.detail && last.at - e.at < 6e5) lines.at(-1)!.push(e); else lines.push([e]);
  }
  const name = (e: store.Event) => { const there = byId(items, e.itemId); return there && onOpen ? <button className="linkish" onClick={() => onOpen(there)}>{e.name}</button> : <strong>{e.name}</strong>; };
  const H = item ? "h4" : "h2";
  return (
    <>
      {error && <p className="error" role="alert">{error}</p>}
      {log && !log.events.length && <p className="muted">{item ? t("Nothing in the last 90 days.") : t("Nothing yet. What happens to your files shows here for 90 days.")}</p>}
      {days.map(([d, list]) => <section key={d}><H>{d}</H>
        <ul className="lines">{list.map((all) => {
          const e = all[0], shown = all.length > 4 && !wide.includes(e.id) ? all.slice(0, 3) : all;
          const Icon = icons[e.kind] ?? PenLine;
          return <li key={e.id}><Icon size={18} aria-hidden /><span className="grow">{what(e)}{!item && shown.map((x, k) => <Fragment key={x.id}>{k ? ", " : " "}{name(x)}</Fragment>)}{shown.length < all.length && <> <button className="linkish more-of" onClick={() => setWide([...wide, e.id])}>{t`and ${all.length - shown.length} more`}</button></>}</span><time>{hour(e.at)}</time></li>;
        })}</ul></section>)}
      {log?.more && <button className="btn" onClick={() => load(log.events.at(-1)!.id)}>{t("Show older")}</button>}
    </>
  );
}
