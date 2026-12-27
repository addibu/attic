import { useState } from "react";
import { ChevronLeft, ChevronRight, Copy, Download, Folder, Home, Trash2, X } from "lucide-react";
import { date, kindLabel, size } from "./format";
import { ME, people } from "./seed";
import { byId, canMove, isTrashed, setLink, setShares, useItems } from "./store";
import { FilePreview, hasPreview } from "./FilePreview";
import type { Item, Role } from "./types";
import { KindIcon, Modal } from "./ui";

export function ShareDialog({ id, onClose, toast }: { id: string; onClose: () => void; toast: (t: string) => void }) {
  const all = useItems();
  const item = byId(all, id);
  const [who, setWho] = useState("");
  const [role, setRole] = useState<Role>("read");
  if (!item) return null;
  const free = people.filter((p) => p.id !== ME && p.id !== item.ownerId && !item.shares.some((s) => s.personId === p.id));
  const url = item.link && `https://attic.example/s/${item.link.token}`;
  const inDays = (n: number) => new Date(Date.now() + n * 864e5).toISOString();
  return (
    <Modal title={`Share “${item.name}”`} onClose={onClose}>
      <section>
        <form className="invite" onSubmit={(e) => { e.preventDefault(); if (who) { setShares(id, [...item.shares, { personId: who, role }]); setWho(""); } }}>
          <select aria-label="Person to invite" value={who} onChange={(e) => setWho(e.target.value)} disabled={!free.length}>
            <option value="">{free.length ? "Choose a person" : "Everyone already has access"}</option>
            {free.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
          <select aria-label="Permission" value={role} onChange={(e) => setRole(e.target.value as Role)}>
            <option value="read">Can view</option><option value="edit">Can edit</option>
          </select>
          <button className="btn primary" disabled={!who}>Invite</button>
        </form>
        <ul className="people">
          <li><span>{people.find((p) => p.id === item.ownerId)?.name}</span><em>Owner</em></li>
          {item.shares.map((s) => {
            const p = people.find((x) => x.id === s.personId)!;
            return <li key={s.personId}><span>{p.name}<small>{p.email}</small></span>
              <select aria-label={`Permission for ${p.name}`} value={s.role} onChange={(e) => setShares(id, item.shares.map((x) => x.personId === s.personId ? { ...x, role: e.target.value as Role } : x))}>
                <option value="read">Can view</option><option value="edit">Can edit</option></select>
              <button className="icon" aria-label={`Remove ${p.name}`} onClick={() => setShares(id, item.shares.filter((x) => x.personId !== s.personId))}><X size={18} /></button></li>;
          })}
        </ul>
      </section>
      <section className="link-box">
        <label className="switch"><input type="checkbox" checked={!!item.link} onChange={(e) => setLink(id, e.target.checked
          ? { token: crypto.randomUUID().slice(0, 6), expires: inDays(7), password: false } : null)} />
          <span>Link for people without an account</span></label>
        {item.link && url && <>
          <div className="copy"><input readOnly value={url} aria-label="Link address" onFocus={(e) => e.target.select()} />
            <button className="btn" onClick={() => navigator.clipboard.writeText(url).then(() => toast("Link copied"), () => toast("The browser blocked copying. Select the link by hand."))}><Copy size={16} />Copy</button></div>
          <div className="link-opts">
            <label>Expires
              <select value="" onChange={(e) => setLink(id, { ...item.link!, expires: e.target.value === "0" ? null : inDays(+e.target.value) })}>
                <option value="" disabled hidden>{item.link.expires ? date(item.link.expires) : "Never"}</option>
                <option value="1">In 1 day</option><option value="7">In 7 days</option><option value="30">In 30 days</option><option value="0">Never</option>
              </select></label>
            <label className="check"><input type="checkbox" checked={item.link.password} onChange={(e) => setLink(id, { ...item.link!, password: e.target.checked })} />Ask for a password</label>
          </div></>}
      </section>
      <footer><button className="btn primary" onClick={onClose}>Done</button></footer>
    </Modal>
  );
}

export function MoveDialog({ ids, onMove, onClose }: { ids: string[]; onMove: (to: string | null) => void; onClose: () => void }) {
  const all = useItems();
  const [to, setTo] = useState<string | null | undefined>(undefined);
  const tree = (parent: string | null, depth: number): { i: Item; depth: number }[] =>
    all.filter((i) => i.parentId === parent && i.kind === "folder" && !isTrashed(all, i))
      .flatMap((i) => [{ i, depth }, ...tree(i.id, depth + 1)]);
  return (
    <Modal title="Move to" onClose={onClose}>
      <div className="tree">
        <button aria-pressed={to === null} disabled={!canMove(all, ids, null)} onClick={() => setTo(null)}><Home size={18} />My files</button>
        {tree(null, 1).map(({ i, depth }) =>
          <button key={i.id} style={{ paddingLeft: 12 + depth * 22 }} aria-pressed={to === i.id} disabled={!canMove(all, ids, i.id)} onClick={() => setTo(i.id)}><Folder size={18} />{i.name}</button>)}
      </div>
      <footer><button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn primary" disabled={to === undefined} onClick={() => onMove(to!)}>Move here</button></footer>
    </Modal>
  );
}

export function DestroyDialog({ count, onConfirm, onClose }: { count: number; onConfirm: () => void; onClose: () => void }) {
  return (
    <Modal title="Delete forever?" onClose={onClose}>
      <p>{count > 1 ? `These ${count} items` : "This item"} will be erased from the mini PC and from the backup at Claire’s. You will not be able to undo this.</p>
      <footer><button className="btn" onClick={onClose}>Cancel</button><button className="btn danger" onClick={onConfirm}><Trash2 size={16} />Delete</button></footer>
    </Modal>
  );
}

export function Preview({ item, siblings, onGo, onClose, onDownload }: {
  item: Item; siblings: Item[]; onGo: (i: Item) => void; onClose: () => void; onDownload: () => void;
}) {
  const n = siblings.findIndex((s) => s.id === item.id);
  const prev = siblings[n - 1], next = siblings[n + 1];
  return (
    <Modal title={item.name} onClose={onClose} wide>
      <div className="preview" onKeyDown={(e) => { if (e.key === "ArrowLeft" && prev) onGo(prev); if (e.key === "ArrowRight" && next) onGo(next); }}>
        <button className="icon nav" autoFocus disabled={!prev} onClick={() => onGo(prev)} aria-label="Previous file"><ChevronLeft /></button>
        <div className="stage">
          {hasPreview(item) ? <FilePreview item={item} />
            : <div className="no-preview"><KindIcon kind={item.kind} size={64} /><p>Sample file, with no content to show.</p></div>}
        </div>
        <button className="icon nav" disabled={!next} onClick={() => onGo(next)} aria-label="Next file"><ChevronRight /></button>
      </div>
      <footer><span className="muted">{kindLabel[item.kind]}, {size(item.size)}</span><button className="btn" onClick={onDownload}><Download size={16} />Download</button></footer>
    </Modal>
  );
}
