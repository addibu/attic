import { t } from "./i18n";
import { useEffect, useState, type ReactNode } from "react";
import { FolderDown, Globe, Plus } from "lucide-react";
import { until } from "./format";
import { go } from "./route";
import { Shelf } from "./Shelf";
import * as store from "./store";
import { Modal } from "./ui";

/** In "Shared": what people on other Attics have sent us. */
export function Neighbors({ say, empty }: { say: (t: string) => void; /** Displayed if nothing came from elsewhere either. */ empty?: ReactNode }) {
  const [all, setAll] = useState<store.Neighbor[]>([]);
  const [adding, setAdding] = useState(false);
  const load = () => store.neighbors().then(setAll, (e: Error) => say(e.message));
  useEffect(() => { load(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return (<>
    {!all.length && empty}
    <section className="elsewhere">
      <div className="row"><h2>{t("From other Attics")}</h2><button className="btn" onClick={() => setAdding(true)}><Plus size={16} />{t("Add a link you received")}</button></div>
      {all.length > 0 && <ul className="lines">{all.map((n) => (
        <li key={n.id}><Globe size={20} aria-hidden /><span className="grow"><a href={`#/neighbor/${n.id}`}><strong>{n.name}</strong></a><small>{t`By ${n.owner}, on ${n.host}, until ${until(n.expires)}`}</small></span>
          <button className="btn" aria-label={t`Remove ${n.name}`} onClick={() => store.removeNeighbor(n.id).then(load, (e: Error) => say(e.message))}>{t("Remove")}</button></li>))}</ul>}
      {adding && <AddDialog onClose={() => setAdding(false)} onAdded={(id) => { setAdding(false); go("neighbor", id); }} />}
    </section></>
  );
}

function AddDialog({ onClose, onAdded }: { onClose: () => void; onAdded: (id: string) => void }) {
  const [link, setLink] = useState("");
  /** `null` as long as no password is required. */
  const [password, setPassword] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  return (
    <Modal title={t("Add a link you received")} onClose={onClose}>
      <form className="stack" onSubmit={(e) => {
        e.preventDefault(); setError(""); setBusy(true);
        store.addNeighbor(link, password ?? "").then((id) => { if (id) return onAdded(id); setPassword(""); setBusy(false); }, (x: Error) => { setError(x.message); setBusy(false); });
      }}>
        <p className="muted">{t("Paste a sharing link made on another Attic. Its content will open here, and you can keep a copy.")}</p>
        <label className="field">{t("Link")}<input type="text" inputMode="url" value={link} placeholder="https://attic.example.org/#/link/…" onChange={(e) => { setLink(e.target.value); setPassword(null); }} spellCheck={false} autoCapitalize="none" autoFocus required /></label>
        {password !== null && <label className="field">{t("This link needs a password")}<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" autoFocus required /></label>}
        {error && <p className="error" role="alert">{error}</p>}
        <footer><button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button><button className="btn primary" disabled={busy}>{busy ? t("Opening…") : t("Add")}</button></footer>
      </form>
    </Modal>
  );
}

/** The contents of a share from another Attic, read there each time it is opened. */
export function NeighborPage({ id, say }: { id: string; say: (t: string) => void }) {
  const [state, setState] = useState<store.Opened | null | undefined>(undefined);
  const [password, setPassword] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const load = () => store.openNeighbor(id).then((s) => { setError(""); setState(s); }, (e: Error) => setError(e.message));
  useEffect(() => { setState(undefined); load(); }, [id]); // eslint-disable-line react-hooks/exhaustive-deps
  const back = <p className="page"><a className="back" href="#/shared">{t("Shared")}</a></p>;
  if (!state) return (
    <>{back}<div className="page">
      {state === undefined && !error && <p className="muted">{t("Opening…")}</p>}
      {state === null && <form className="stack narrow" onSubmit={(e) => { e.preventDefault(); setError(""); store.unlockNeighbor(id, password).then(load, (x: Error) => setError(x.message)); }}>
        <label className="field">{t("This link needs a password")}<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" autoFocus required /></label><div><button className="btn primary">{t("Open")}</button></div></form>}
      {error && <p className="error" role="alert">{error}</p>}</div></>
  );
  return (
    <div className="shelf">
      <p className="from"><a href="#/shared">{t("Shared")}</a><span className="muted">{t`Shared by ${state.owner} until ${until(state.expires)}`}</span></p>
      <Shelf opened={state} archive={`/api/neighbors/${id}/archive`} extra={(here) => <button className="btn" disabled={busy} onClick={() => {
        setBusy(true);
        store.keepFromNeighbor(id, here.id).then(() => say(t`“${here.name}” copied to My files`), (e: Error) => say(e.message)).finally(() => setBusy(false));
      }}><FolderDown size={16} />{busy ? t("Copying…") : t("Copy to my files")}</button>} />
    </div>
  );
}
