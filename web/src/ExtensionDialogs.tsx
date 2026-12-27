// Windows opened at an extension's request, but drawn by Attic: the person decides.
import { t } from "./i18n";
import { useEffect, useState } from "react";
import { connectTo, rpc, setMember, type Connection, type ConnectionKind, type Extension, type Space } from "./extensions";
import * as store from "./store";
import { Modal } from "./ui";

export function ConnectDialog({ ext, kind, onDone }: { ext: Extension; kind: ConnectionKind; onDone: (c: Connection | null) => void }) {
  const [url, setUrl] = useState("");
  const [name, setName] = useState("");
  const [secret, setSecret] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  return (
    <Modal title={kind.title} onClose={() => onDone(null)}>
      <form className="stack" autoComplete="off" onSubmit={(e) => {
        e.preventDefault(); setBusy(true); setError("");
        connectTo(ext.id, { kind: kind.id, url, name, secret }).then(onDone, (x: Error) => { setError(x.message); setBusy(false); });
      }}>
        <p className="muted">{t`${kind.description ? `${kind.description} ` : ""}“${ext.name}” will be able to read and send data at this address, and nowhere else.`}</p>
        <label className="field">{t("Address")}<input type="text" inputMode="url" value={url} placeholder={kind.example || "https://"} onChange={(e) => setUrl(e.target.value)} spellCheck={false} autoCapitalize="none" autoFocus required /></label>
        <label className="field">{t("Name, if you like")}<input value={name} onChange={(e) => setName(e.target.value)} /></label>
        {kind.secret && <label className="field">{kind.secret.title}<input type="password" value={secret} onChange={(e) => setSecret(e.target.value)} autoComplete="off" required />
          <small>{t("Kept on your machine and sent only to this address. The extension can’t see it.")}</small></label>}
        {error && <p className="error" role="alert">{error}</p>}
        <footer><button type="button" className="btn" onClick={() => onDone(null)}>{t("Cancel")}</button><button className="btn primary" disabled={busy}>{t("Connect")}</button></footer>
      </form>
    </Modal>
  );
}

export function MembersDialog({ ext, space, onClose }: { ext: Extension; space: Space; onClose: () => void }) {
  const [people, setPeople] = useState<store.Person[] | null>(null);
  const [members, setMembers] = useState(space.members.map((m) => m.id));
  const [error, setError] = useState("");
  const fail = (e: Error) => setError(e.message);
  useEffect(() => { store.people().then((all) => setPeople(all.filter((p) => !p.me)), fail); }, []);
  const change = (id: string, member: boolean) => setMember(ext.id, space.id, id, member)
    .then(() => rpc<Space[]>(ext.id, "spaces.list", [])).then((all) => setMembers(all.find((s) => s.id === space.id)?.members.map((m) => m.id) ?? []), fail);
  return (
    <Modal title={t`Share “${space.name}”`} onClose={onClose}>
      <p className="muted">{t`The people you choose will see and be able to edit everything in this space. They also need to turn on “${ext.name}” in their settings.`}</p>
      {people?.length === 0 && <p>{t("You are alone on this Attic. Invite someone in Settings, People.")}</p>}
      {people?.map((p) => <label key={p.id} className="check"><input type="checkbox" checked={members.includes(p.id)} onChange={(e) => change(p.id, e.target.checked)} />{p.name}</label>)}
      {error && <p className="error" role="alert">{error}</p>}
      <footer><button className="btn primary" onClick={onClose}>{t("Done")}</button></footer>
    </Modal>
  );
}

export function LinkDialog({ ext, url, onClose }: { ext: Extension; url: string; onClose: () => void }) {
  return (
    <Modal title={t("Open this site?")} onClose={onClose}>
      <p>{t`“${ext.name}” wants to open `}<strong>{new URL(url).host}</strong>{t(" in a new tab.")}</p>
      <p className="muted path">{url}</p>
      <footer><button className="btn" onClick={onClose}>{t("Cancel")}</button><a className="btn primary" href={url} target="_blank" rel="noreferrer noopener" onClick={onClose}>{t("Open")}</a></footer>
    </Modal>
  );
}
