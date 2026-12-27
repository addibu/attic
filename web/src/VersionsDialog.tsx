import { t } from "./i18n";
import { useEffect, useRef, useState } from "react";
import { Download, RotateCcw, Trash2, Upload } from "lucide-react";
import { date, size } from "./format";
import * as store from "./store";
import type { Item } from "./types";
import { Modal } from "./ui";
import { sendVersion } from "./uploads";

/** A file's history: viewing, restoring or deleting a previous version. */
export function VersionsDialog({ item, onClose, say }: { item: Item; onClose: () => void; say: (t: string) => void }) {
  const [state, setState] = useState<Awaited<ReturnType<typeof store.history>> | null>(null);
  const [removing, setRemoving] = useState<store.Version | null>(null);
  const [error, setError] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const fail = (e: Error) => setError(e.message);
  // The content also changes when an upload finishes, or from another device.
  useEffect(() => { store.history(item).then(setState, fail); }, [item.id, item.content, item.versions]); // eslint-disable-line react-hooks/exhaustive-deps
  const by = (name: string | null) => (name ? t`, by ${name}` : "");
  if (removing) return (
    <Modal title={t("Delete this version?")} onClose={() => setRemoving(null)}>
      <p>{t`The version “${date(new Date(removing.added).toISOString())}” of ${item.name} will be deleted from the disk. You won’t be able to undo this.`}</p>
      <footer><button className="btn" onClick={() => setRemoving(null)}>{t("Cancel")}</button>
        <button className="btn danger" onClick={() => { store.removeVersion(item, removing).catch(fail); setRemoving(null); }}><Trash2 size={16} />{t("Delete")}</button></footer>
    </Modal>
  );
  return (
    <Modal title={t`Versions of “${item.name}”`} onClose={onClose}>
      <ul className="people versions">
        <li><span>{t("Current version")}<small>{date(item.added)}, {size(item.size)}{by(state?.author ?? null)}</small></span></li>
        {state?.versions.map((v) => (
          <li key={v.id}><span>{date(new Date(v.added).toISOString())}<small>{size(v.size)}{by(v.author)}</small></span>
            <button className="icon" aria-label={t("Download this version")} title={t("Download")} onClick={() => store.save(store.versionUrl(item, v))}><Download size={16} /></button>
            <button className="icon" aria-label={t("Restore this version")} title={t("Restore this version")} onClick={() => { store.restoreVersion(item, v).then(() => say(t("Version restored. The one it replaces stays in the history.")), fail); }}><RotateCcw size={16} /></button>
            {item.role === "owner" && <button className="icon" aria-label={t("Delete this version")} title={t("Delete")} onClick={() => setRemoving(v)}><Trash2 size={16} /></button>}</li>))}
      </ul>
      <p className="muted">{state?.versions.length ? t`Attic keeps the last ${state.kept} versions.` : t("When you replace this file, the old content will stay here.")}</p>
      {error && <p className="error" role="alert">{error}</p>}
      <input ref={input} type="file" hidden onChange={(e) => { const f = e.target.files?.[0]; if (f) sendVersion(item, f); e.target.value = ""; }} />
      <footer><button className="btn" onClick={() => input.current?.click()}><Upload size={16} />{t("Upload a new version")}</button><button className="btn primary" onClick={onClose}>{t("Done")}</button></footer>
    </Modal>
  );
}
