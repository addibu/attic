import { t } from "./i18n";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import {
  Check, Copy, FileArchive, Puzzle, FileAudio, FileImage, FileSpreadsheet, FileText, FileVideo, Folder, Presentation, X,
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
      onMouseDown={(e) => { if (e.target === ref.current && e.detail < 2) onClose(); }}>
      <div className="modal-in">
        <header><h2>{title}</h2><button className="icon" onClick={onClose} aria-label={t("Close")}><X size={20} /></button></header>
        {children}
      </div>
    </dialog>
  );
}

/** Asks for a name: new folder, renaming. */
export function NameDialog({ title, initial, action, onSubmit, onClose }: {
  title: string; initial: string; action: string; onClose: () => void;
  /** An error is displayed in the window, without losing what was typed. */
  onSubmit: (v: string) => Promise<unknown>;
}) {
  const [v, setV] = useState(initial);
  const [error, setError] = useState("");
  const ext = /.(\.[a-z0-9]{1,5})$/i.exec(initial)?.[1];
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const dot = initial.lastIndexOf(".");
    ref.current?.focus();
    ref.current?.setSelectionRange(0, dot > 0 ? dot : initial.length);
  }, [initial]);
  const bad = v.includes("/");
  return (
    <Modal title={title} onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); if (v.trim() && !bad) onSubmit(v.trim()).then(onClose, (x: Error) => setError(x.message)); }}>
        <label className="field">{t("Name")}<input ref={ref} value={v} onChange={(e) => { setV(e.target.value); setError(""); }} /></label>
        {bad && <p className="error">{t("The name can’t contain “/”.")}</p>}
        {error && <p className="error" role="alert">{error}</p>}
        {ext && !v.trim().toLowerCase().endsWith(ext.toLowerCase()) && <p className="muted">{t`Without “${ext}” at the end, this file may no longer open.`}</p>}
        <footer><button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button>
          <button className="btn primary" disabled={!v.trim() || bad}>{action}</button></footer>
      </form>
    </Modal>
  );
}

/** An address to send, with its button to copy it. */
export function CopyField({ value, label, autoSelect }: { value: string; label: string; autoSelect?: boolean }) {
  const ref = useRef<HTMLInputElement>(null);
  const [done, setDone] = useState(false);
  useEffect(() => { if (autoSelect) ref.current?.select(); }, [autoSelect, value]);
  const copy = async () => {
    ref.current!.select();
    // Outside HTTPS, the browser gives no access to the clipboard: we copy the selection.
    try { await navigator.clipboard.writeText(value); } catch { if (!document.execCommand("copy")) return; }
    setDone(true);
    setTimeout(() => setDone(false), 2000);
  };
  return <div className="copy"><input ref={ref} value={value} readOnly aria-label={t("Address to send")} onFocus={(e) => e.target.select()} />
    <button type="button" className="btn" onClick={copy}>{done ? <Check size={16} /> : <Copy size={16} />}{done ? t("Copied") : label}</button></div>;
}

/** The drawing provided by an extension, repainted in the person's colours. */
export function ExtIcon({ ext, icon, size = 18 }: { ext: string; icon?: string; size?: number }) {
  if (!icon) return <Puzzle size={size} aria-hidden />;
  return <i className="ext-icon" style={{ width: size, height: size, maskImage: `url("/extensions/${ext}/${icon}")` }} aria-hidden />;
}

export interface Action { label: string; icon: LucideIcon; run: () => void; danger?: boolean }

export function Menu({ at, actions, onClose }: { at: { x: number; y: number }; actions: Action[]; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState(at);
  useLayoutEffect(() => {
    const el = ref.current!;
    const back = document.activeElement as HTMLElement | null;
    // Its size at rest: getBoundingClientRect would give the one at the start of the animation.
    setPos({ x: Math.max(8, Math.min(at.x, innerWidth - el.offsetWidth - 8)), y: Math.max(8, Math.min(at.y, innerHeight - el.offsetHeight - 8)) });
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

/** A person's initial. */
export const Face = ({ name }: { name: string }) => <i className="avatar small" aria-hidden>{[...name][0]?.toUpperCase()}</i>;

export const Logo = () => (
  <span className="logo"><svg viewBox="0 0 24 24" width="30" height="30" aria-hidden><path d="M12 2.500 22.500 11v9a1.500 1.500 0 0 1-1.500 1.500H3A1.500 1.500 0 0 1 1.500 20v-9z" /><path className="door" d="M8 13h8v8.500H8z" /></svg>Attic</span>
);
