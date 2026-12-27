import { t } from "./i18n";
import { useRef, useState } from "react";
import { Check, FileUp, RotateCcw, X } from "lucide-react";
import { plural } from "./format";
import { abandon, cancelUploads, clearUploads, resume, retryUploads, useLeft, useUploads } from "./uploads";
import type { Pending } from "./store";

export function UploadTray() {
  const rows = useUploads();
  const left = useLeft();
  const input = useRef<HTMLInputElement>(null);
  const [picking, setPicking] = useState<Pending | null>(null);
  const [wrong, setWrong] = useState("");
  if (!rows.length && !left.length) return null;
  const busy = rows.filter((s) => s.state !== "done" && s.state !== "failed").length;
  const failed = rows.filter((s) => s.state === "failed").length;
  const title = busy ? t`Uploading: ${rows.length - busy} of ${rows.length}`
    : failed ? plural(failed, "file not uploaded", "files not uploaded") : rows.length ? t("Upload finished") : plural(left.length, "upload to resume", "uploads to resume");
  // What fails first, then what is in progress.
  const shown = rows.filter((s) => s.state !== "done" || !busy).sort((a, b) => Number(b.state === "failed") - Number(a.state === "failed")).slice(0, 30);
  return (
    <div className="tray" role="status">
      <header>
        <strong>{title}</strong>
        {busy ? <button className="linkish" onClick={cancelUploads}>{t("Cancel")}</button> : <>
          {failed > 0 && <button className="linkish push" onClick={retryUploads}><RotateCcw size={14} aria-hidden />{t(" Try again")}</button>}
          <button className="icon" aria-label={t("Close")} onClick={clearUploads}><X size={16} /></button></>}
      </header>
      <ul>{shown.map((s) => (
        <li key={s.id}><span>{s.name}{s.error && <small className="error">{s.error}</small>}{s.state === "interrupted" && <small>{t("Connection lost. The upload will resume by itself.")}</small>}</span>
          {s.state === "done" ? <Check size={16} /> : s.state !== "failed" && <progress max={100} value={s.pct} />}</li>))}
        {left.map((p) => (
          <li key={p.id}><span>{p.name}<small className={wrong === p.id ? "error" : ""}>{wrong === p.id ? t("This is not the same file, or it has changed since.") : t`Stopped at ${Math.floor((p.received / p.size) * 100)}%. Choose it again to continue.`}</small></span>
            <button className="icon" aria-label={t`Resume ${p.name}`} title={t("Choose the file")} onClick={() => { setPicking(p); input.current?.click(); }}><FileUp size={16} /></button>
            <button className="icon" aria-label={t`Discard ${p.name}`} title={t("Discard")} onClick={() => { abandon(p).catch(() => {}); }}><X size={16} /></button></li>))}</ul>
      <input ref={input} type="file" hidden onChange={(e) => { const f = e.target.files?.[0]; if (f && picking) setWrong(resume(picking, f) ? "" : picking.id); e.target.value = ""; }} />
    </div>
  );
}
