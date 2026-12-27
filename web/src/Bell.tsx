import { t } from "./i18n";
import { useEffect, useState } from "react";
import { Bell as BellIcon, MessageSquare, Share2, X } from "lucide-react";
import { date } from "./format";
import { byId } from "./listing";
import { addNeighbor } from "./store";
import * as store from "./store";
import type { Item } from "./types";

/** The bell and what it announces: a share, a comment, a file from another Attic. */
export function Bell({ open, setOpen, onOpen, onComment, onNeighbor }: {
  open: boolean; setOpen: (o: boolean) => void; onOpen: (i: Item) => void; onComment: (i: Item) => void; onNeighbor: (id: string) => void;
}) {
  const { unread, items } = store.useAttic();
  const [all, setAll] = useState<store.Notice[] | null>(null);
  const [error, setError] = useState("");
  const fail = (e: Error) => setError(e.message);
  useEffect(() => {
    if (!open) return;
    setError("");
    // Read as soon as they are displayed; these keep their dot until it is closed.
    store.notices().then((n) => { setAll(n); if (n.some((x) => !x.read)) store.readNotices(n[0].id).catch(() => {}); }, fail);
  }, [open]);
  const forget = (n: store.Notice) => store.removeNotice(n).then(() => setAll((l) => l!.filter((x) => x.id !== n.id)), fail);
  const say = (n: store.Notice) => n.kind === "comment" ? t`${n.actor} commented on “${n.name}”` : n.kind === "neighbor" ? t`${n.actor} is sending you “${n.name}”` : t`${n.actor} shared “${n.name}” with you`;
  const accept = (n: store.Notice) => addNeighbor(n.link!, "").then((id) => { if (id) return forget(n).then(() => { setOpen(false); onNeighbor(id); }); setError(t("This link needs a password. Add it from Shared.")); }, fail);
  return (
    <>
      <button className="icon bell" aria-label={unread ? t`Notifications, ${unread} unread` : t("Notifications")} title={t("Notifications")} aria-expanded={open} onClick={() => setOpen(true)}>
        <BellIcon size={19} />{unread > 0 && <b className="badge">{unread > 99 ? "99+" : unread}</b>}</button>
      {open && <div className="pop-veil" onMouseDown={() => setOpen(false)}><div className="pop news" role="dialog" aria-label={t("Notifications")} onMouseDown={(e) => e.stopPropagation()}>
        <header><h2>{t("Notifications")}</h2><button className="icon" aria-label={t("Close")} onClick={() => setOpen(false)}><X size={18} /></button></header>
        {error && <p className="error" role="alert">{error}</p>}
        {all?.length === 0 && <p className="muted">{t("Nothing new. Other people’s shares and comments show here.")}</p>}
        <ul>{all?.map((n) => {
          const there = byId(items, n.itemId);
          return (
            <li key={n.id} data-new={!n.read}>{n.kind === "comment" ? <MessageSquare size={18} aria-hidden /> : <Share2 size={18} aria-hidden />}
              <div className="grow">
                {n.kind !== "neighbor" && there ? <button className="name" onClick={() => { setOpen(false); (n.kind === "comment" ? onComment : onOpen)(there); }}>{say(n)}</button> : <span>{say(n)}</span>}
                {n.detail && <small>{n.kind === "neighbor" ? t`From ${n.detail}. The name isn’t verified: accept if you were expecting this.` : n.detail}</small>}
                <small>{date(new Date(n.at).toISOString())}{n.kind !== "neighbor" && !there && t(". No longer available.")}</small>
                {n.kind === "neighbor" && <div className="row"><button className="btn primary" onClick={() => accept(n)}>{t("Accept")}</button><button className="btn" onClick={() => forget(n)}>{t("Decline")}</button></div>}
              </div>
              {n.kind !== "neighbor" && <button className="icon" aria-label={t("Clear this notification")} title={t("Delete")} onClick={() => forget(n)}><X size={15} /></button>}</li>
          );
        })}</ul>
      </div></div>}
    </>
  );
}
