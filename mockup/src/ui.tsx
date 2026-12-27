import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import {
  FileArchive, FileAudio, FileImage, FileSpreadsheet, FileText, FileVideo, Folder, Presentation, X,
  type LucideIcon,
} from "lucide-react";
import type { Kind } from "./types";

const icons: Record<Kind, LucideIcon> = {
  folder: Folder, document: FileText, spreadsheet: FileSpreadsheet, presentation: Presentation,
  pdf: FileText, image: FileImage, video: FileVideo, audio: FileAudio, archive: FileArchive,
};
export function KindIcon({ kind, size = 20 }: { kind: Kind; size?: number }) {
  const I = icons[kind];
  if (kind === "folder") return <I size={size} className="folder-icon" fill="currentColor" strokeWidth={1} aria-hidden />;
  return <span className={`kind k-${kind}`} style={{ width: size, height: size, borderRadius: size * 0.16 }} aria-hidden><I size={size * 0.7} strokeWidth={2} /></span>;
}

export function Modal({ title, onClose, children, wide }: { title: string; onClose: () => void; children: ReactNode; wide?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => { const d = ref.current; d?.showModal(); return () => d?.close(); }, []);
  return (
    <dialog ref={ref} className={wide ? "modal wide" : "modal"} aria-label={title}
      onCancel={(e) => { e.preventDefault(); onClose(); }}
      onMouseDown={(e) => { if (e.target === ref.current) onClose(); }}>
      <div className="modal-in">
        <header><h2>{title}</h2><button className="icon" onClick={onClose} aria-label="Close"><X size={20} /></button></header>
        {children}
      </div>
    </dialog>
  );
}

/** Asks for a name: new folder, renaming. */
export function NameDialog({ title, initial, action, onSubmit, onClose }: {
  title: string; initial: string; action: string; onSubmit: (v: string) => void; onClose: () => void;
}) {
  const [v, setV] = useState(initial);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const dot = initial.lastIndexOf(".");
    ref.current?.focus();
    ref.current?.setSelectionRange(0, dot > 0 ? dot : initial.length);
  }, [initial]);
  const bad = v.includes("/");
  return (
    <Modal title={title} onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); if (v.trim() && !bad) onSubmit(v.trim()); }}>
        <label className="field">Name<input ref={ref} value={v} onChange={(e) => setV(e.target.value)} /></label>
        {bad && <p className="error">The name cannot contain “/”.</p>}
        <footer><button type="button" className="btn" onClick={onClose}>Cancel</button>
          <button className="btn primary" disabled={!v.trim() || bad}>{action}</button></footer>
      </form>
    </Modal>
  );
}

export interface Action { label: string; icon: LucideIcon; run: () => void; danger?: boolean }

export function Menu({ at, actions, onClose }: { at: { x: number; y: number }; actions: Action[]; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState(at);
  useLayoutEffect(() => {
    const el = ref.current!;
    const back = document.activeElement as HTMLElement | null;
    const r = el.getBoundingClientRect();
    setPos({ x: Math.max(8, Math.min(at.x, innerWidth - r.width - 8)), y: Math.max(8, Math.min(at.y, innerHeight - r.height - 8)) });
    el.querySelector("button")?.focus();
    return () => back?.focus?.();
  }, [at]);
  return (
    <div className="menu-veil" onMouseDown={onClose} onContextMenu={(e) => { e.preventDefault(); onClose(); }}>
      <div ref={ref} className="menu" role="menu" style={{ left: pos.x, top: pos.y }} onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Escape" || e.key === "Tab") { e.preventDefault(); onClose(); }
          if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            const b = [...ref.current!.querySelectorAll("button")];
            const n = b.indexOf(document.activeElement as HTMLButtonElement) + (e.key === "ArrowDown" ? 1 : -1);
            b[(n + b.length) % b.length].focus();
          }
        }}>
        {actions.map((a) => (
          <button key={a.label} role="menuitem" className={a.danger ? "danger" : ""} onClick={() => { onClose(); a.run(); }}>
            <a.icon size={18} aria-hidden />{a.label}
          </button>
        ))}
      </div>
    </div>
  );
}
