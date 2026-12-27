import { CloudOff, HardDrive, ShieldCheck, Star, UserPlus, X } from "lucide-react";
import { date, kindLabel, plural, size } from "./format";
import { people } from "./seed";
import { descendants, isBackedUp, isTrashed, pathOf, sizeOf, star, useItems } from "./store";
import { FilePreview } from "./FilePreview";
import type { Item } from "./types";
import { KindIcon } from "./ui";

export function Details({ item, onClose, onShare }: { item: Item | undefined; onClose: () => void; onShare: (id: string) => void }) {
  const all = useItems();
  const close = <button className="icon" onClick={onClose} aria-label="Close details"><X size={20} /></button>;
  if (!item) return <aside className="details"><header><h2>Details</h2>{close}</header><p className="muted">Select a file to see where it is kept and who has access to it.</p></aside>;
  const saved = isBackedUp(all, item);
  const trashed = isTrashed(all, item);
  return (
    <aside className="details" aria-label="Details">
      <header><h2><KindIcon kind={item.kind} size={18} />{item.name}</h2>{close}</header>
      {item.kind !== "folder" && <div className="face"><FilePreview item={item} /></div>}
      {!trashed && <div className="row">
        <button className="btn" onClick={() => onShare(item.id)}><UserPlus size={16} />Share</button>
        <button className="btn" aria-pressed={item.starred} onClick={() => star([item.id], !item.starred)}>
          <Star size={16} fill={item.starred ? "currentColor" : "none"} />{item.starred ? "Favourite" : "Add to favourites"}</button>
      </div>}
      <section><h3>Where it is</h3>
        <ul className="where">
          <li><HardDrive size={16} /><span>Living-room mini PC<small>Original, at your place</small></span></li>
          {saved ? <li><ShieldCheck size={16} /><span>Disk at Claire’s<small>Encrypted copy, last night at 3 am</small></span></li>
            : <li className="wait"><CloudOff size={16} /><span>No backup yet<small>Next backup tonight at 3 am</small></span></li>}
        </ul></section>
      <section><h3>Who has access</h3>
        <ul className="people">
          <li><span>{people.find((p) => p.id === item.ownerId)?.name}</span><em>Owner</em></li>
          {item.shares.map((s) => <li key={s.personId}><span>{people.find((p) => p.id === s.personId)?.name}</span><em>{s.role === "read" ? "Can view" : "Can edit"}</em></li>)}
        </ul>
        {item.link && <p className="muted">Anyone with the link can view it{item.link.expires ? `, until ${date(item.link.expires)}` : ""}.</p>}</section>
      <section><h3>Information</h3>
        <dl><dt>Type</dt><dd>{kindLabel[item.kind]}</dd><dt>Size</dt><dd>{size(sizeOf(all, item))}</dd>
          {item.kind === "folder" && <><dt>Contents</dt><dd>{plural(descendants(all, item.id).filter((d) => d.kind !== "folder").length, "file")}</dd></>}
          <dt>Modified</dt><dd>{date(item.modified)}</dd>
          <dt>Folder</dt><dd>{["My files", ...pathOf(all, item.parentId).map((p) => p.name)].join(" / ")}</dd></dl></section>
    </aside>
  );
}
