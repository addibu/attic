import { t } from "./i18n";
import { useEffect, useState } from "react";
import { KeyRound, Plus } from "lucide-react";
import { date } from "./format";
import * as store from "./store";
import { CopyField, Modal } from "./ui";

/** Connecting a computer or a phone: network drive (WebDAV), synchronised folder, app passwords. */
export function Programs({ say }: { say: (t: string) => void }) {
  const { user } = store.useAttic();
  const [all, setAll] = useState<store.AppPassword[]>([]);
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState("");
  const fail = (e: Error) => setError(e.message);
  const load = () => store.appPasswords().then(setAll, fail);
  useEffect(() => { load(); }, []);
  const when = (ms: number) => date(new Date(ms).toISOString());
  return (
    <section>
      <h2>{t("Computer and phone")}</h2>
      <p className="muted">{t("Open your files in your computer’s file manager or any software that supports WebDAV, with this address, your name and an app password.")}</p>
      <CopyField value={`${location.origin}/dav/`} label={t("Copy address")} />
      <h3>{t("App passwords")}</h3>
      <p className="muted">{t("One per device or program. It opens your files but not your settings, and can be removed without affecting anything else.")}</p>
      <ul className="lines">{all.map((p) => (
        <li key={p.id}><KeyRound size={20} aria-hidden /><span className="grow"><strong>{p.name}</strong><small>{p.seen ? t`Used: ${when(p.seen)}` : t("Never used")}</small></span>
          <button className="btn" aria-label={t`Remove the password for ${p.name}`} onClick={() => store.removeAppPassword(p).then(() => { say(t`“${p.name}” no longer has access.`); return load(); }, fail)}>{t("Remove")}</button></li>))}</ul>
      {error && <p className="error" role="alert">{error}</p>}
      <button className="btn" onClick={() => setAdding(true)}><Plus size={16} />{t("Create a password")}</button>
      <details className="sync"><summary>{t("Keep a folder on your computer in sync")}</summary>
        <p>{t("With the Attic program installed on that computer, this command keeps a folder identical on both sides for as long as it runs. It asks for an app password.")}</p>
        <CopyField value={`attic sync ~/Attic ${location.origin} "${user}"`} label={t("Copy command")} />
        <p className="muted">{t("A file changed on both sides at once is kept twice. What is deleted on one side stays in the other side’s trash.")}</p>
      </details>
      {adding && <NewPassword onClose={() => { setAdding(false); load(); }} />}
    </section>
  );
}

function NewPassword({ onClose }: { onClose: () => void }) {
  const [name, setName] = useState("");
  const [made, setMade] = useState("");
  const [error, setError] = useState("");
  return (
    <Modal title={t("New app password")} onClose={onClose}>
      {made ? <><p>{t`For “${name}”. Copy it now: it won’t be shown again.`}</p><CopyField value={made} label={t("Copy")} autoSelect />
        <footer><button className="btn primary" onClick={onClose}>{t("Done")}</button></footer></>
        : <form onSubmit={(e) => { e.preventDefault(); store.addAppPassword(name.trim()).then((p) => setMade(p.password!), (x: Error) => setError(x.message)); }}>
          <label className="field">{t("For which device or program?")}<input value={name} maxLength={60} placeholder={t("Living room computer")} onChange={(e) => setName(e.target.value)} autoFocus required /></label>
          {error && <p className="error" role="alert">{error}</p>}
          <footer><button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button><button className="btn primary" disabled={!name.trim()}>{t("Create")}</button></footer></form>}
    </Modal>
  );
}
