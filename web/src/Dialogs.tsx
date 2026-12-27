import { language, t } from "./i18n";
import { useEffect, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, Download, Folder, Home, PenLine, Trash2, Users } from "lucide-react";
import { kindLabel, size } from "./format";
import { ExtensionFrame } from "./ExtensionFrame";
import { forFiles, useExtensions } from "./extensions";
import { FileView, writable } from "./FilePreview";
import { useItems } from "./store";
import { SHARED, canCopy, childrenOf, dropKind, isTrashed } from "./listing";
import type { Item } from "./types";
import { Modal } from "./ui";

/** Chooses a folder, to move or to copy. */
export function MoveDialog({ ids, copy, onMove, onClose }: { ids: string[]; copy: boolean; onMove: (to: string | null, copy: boolean) => void; onClose: () => void }) {
  const all = useItems();
  const [to, setTo] = useState<string | null | undefined>(undefined);
  // Copying to where it already is is allowed: it makes a duplicate. Into itself or read-only, no.
  const kind = (id: string | null) => (copy ? canCopy(all, ids, id) && "copy" : dropKind(all, ids, id));
  const tree = (parent: string | null, depth: number): { i: Item; depth: number }[] =>
    childrenOf(all, parent).filter((i) => i.kind === "folder" && !isTrashed(all, i))
      .sort((a, b) => a.name.localeCompare(b.name, language, { numeric: true })).flatMap((i) => [{ i, depth }, ...tree(i.id, depth + 1)]);
  const row = ({ i, depth }: { i: Item; depth: number }) =>
    <button key={i.id} style={{ paddingLeft: 12 + depth * 22 }} aria-pressed={to === i.id} disabled={!kind(i.id)} onClick={() => setTo(i.id)}><Folder size={18} />{i.name}</button>;
  const theirs = tree(SHARED, 1).filter(({ i }) => i.role === "edit");
  const copies = copy || (to !== undefined && kind(to) === "copy");
  return (
    <Modal title={copy ? t("Copy to") : t("Move to")} onClose={onClose}>
      <div className="tree">
        <button aria-pressed={to === null} disabled={!kind(null)} onClick={() => setTo(null)}><Home size={18} />{t("My files")}</button>
        {tree(null, 1).map(row)}
        {theirs.length > 0 && <><p className="muted"><Users size={18} aria-hidden />{t("Shared")}</p>{theirs.map(row)}</>}
      </div>
      {copies && !copy && <p className="muted">{t("This folder belongs to someone else: a copy will be placed there, and the original stays where it is.")}</p>}
      <footer><button className="btn" onClick={onClose}>{t("Cancel")}</button>
        <button className="btn primary" disabled={to === undefined} onClick={() => onMove(to!, copies)}>{copies ? t("Copy here") : t("Move here")}</button></footer>
    </Modal>
  );
}

export function DestroyDialog({ count, onConfirm, onClose }: { count: number; onConfirm: () => void; onClose: () => void }) {
  return (
    <Modal title={t("Delete permanently?")} onClose={onClose}>
      <p>{t`${count > 1 ? t`These ${count} items will be deleted` : t("This item will be deleted")} from the disk. You won’t be able to undo this.`}</p>
      <footer><button className="btn" onClick={onClose}>{t("Cancel")}</button><button className="btn danger" onClick={onConfirm}><Trash2 size={16} />{t("Delete")}</button></footer>
    </Modal>
  );
}

export function Preview({ item, siblings, onGo, onClose, onDownload, onEdit, say }: { onEdit?: () => void; say: (t: string) => void;
  item: Item; siblings: Item[]; onGo: (i: Item) => void; onClose: () => void; onDownload: () => void;
}) {
  const viewer = forFiles(useExtensions(), "viewers", [item])[0];
  // The arrow keys must work from the start, and after a button has become inactive.
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => box.current?.focus(), [item.id]);
  /** Where the finger started: swiping sideways goes to the next file. */
  const touch = useRef<[number, number] | null>(null);
  const n = siblings.findIndex((s) => s.id === item.id);
  const prev = siblings[n - 1], next = siblings[n + 1];
  return (
    <Modal title={item.name} onClose={onClose} wide>
      <div ref={box} tabIndex={-1} className="preview" onTouchStart={(e) => { touch.current = e.touches.length === 1 ? [e.touches[0].clientX, e.touches[0].clientY] : null; }}
        onTouchEnd={(e) => { const from = touch.current, to = e.changedTouches[0]; if (!from || visualViewport && visualViewport.scale > 1.05) return; const x = to.clientX - from[0], y = to.clientY - from[1]; if (Math.abs(x) < 60 || Math.abs(y) > Math.abs(x) / 2) return; if (x > 0 && prev) onGo(prev); if (x < 0 && next) onGo(next); }}
        onKeyDown={(e) => { if (e.key === "ArrowLeft" && prev) onGo(prev); if (e.key === "ArrowRight" && next) onGo(next); }}>
        <button className="icon nav" disabled={!prev} onClick={() => onGo(prev)} aria-label={t("Previous file")}><ChevronLeft /></button>
        <div className="stage">
          {viewer ? <ExtensionFrame key={item.id} {...viewer} type="viewer" files={[item]} say={say} onClose={onClose} /> : <FileView key={item.id} item={item} />}
        </div>
        <button className="icon nav" disabled={!next} onClick={() => onGo(next)} aria-label={t("Next file")}><ChevronRight /></button>
      </div>
      <footer><span className="muted">{kindLabel[item.kind]}, {size(item.size)}</span>{onEdit && writable(item) && item.role !== "read" && <button className="btn" onClick={onEdit}><PenLine size={16} />{t("Change")}</button>}<button className="btn" onClick={onDownload}><Download size={16} />{t("Download")}</button></footer>
    </Modal>
  );
}
