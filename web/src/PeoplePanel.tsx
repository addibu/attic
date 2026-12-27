import { t } from "./i18n";
import { useEffect, useState } from "react";
import { Mail, Trash2, UserPlus } from "lucide-react";
import { Groups } from "./Groups";
import { size, until } from "./format";
import { doorUrl } from "./route";
import * as store from "./store";
import { CopyField, Face, Modal } from "./ui";

/** Storage limits offered, in GB. */
const places = [1, 5, 10, 20, 50, 100, 200, 500, 1000];
/** This Attic's accounts, for the person who manages it. */
export function PeoplePanel() {
  const [people, setPeople] = useState<store.Person[]>([]);
  const [groups, setGroups] = useState<store.Group[]>([]);
  const [waiting, setWaiting] = useState<store.Invite[]>([]);
  const [fresh, setFresh] = useState<store.Invite | null>(null);
  const [removing, setRemoving] = useState<store.Person | null>(null);
  const [error, setError] = useState("");
  const load = async () => { const [p, i, g] = await Promise.all([store.people(), store.invites(), store.groups()]); setPeople(p); setGroups(g); setWaiting(i); };
  const run = (action: Promise<unknown>) => { setError(""); action.then(load).catch((e: Error) => setError(e.message)); };
  useEffect(() => { run(Promise.resolve()); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <>
      <section>
        <h2>{t("People")}</h2>
        <p className="muted">{t("Everyone has their own space. In Attic, nobody sees other people’s files, except the ones that are shared.")}</p>
        <ul className="lines">{people.map((p) => (
          <li key={p.id} className="person"><Face name={p.name} /><span className="grow"><strong>{p.name}</strong><small>{p.me ? t("You, managing this Attic") : p.admin ? t("Manages this Attic") : t("Has their own space")}</small></span>
            <span className="num">{size(p.used ?? 0)}</span>
            <select className="chip" aria-label={t`Storage limit for ${p.name}`} value={p.quota ?? ""} onChange={(e) => run(store.setQuota(p.id, e.target.value ? Number(e.target.value) : null))}>
              <option value="">{t("No limit")}</option>
              {[...new Set([...places.map((g) => g * 1e9), ...(p.quota ? [p.quota] : [])])].sort((a, b) => a - b).map((q) => <option key={q} value={q}>{size(q)}</option>)}</select>
            {!p.me && <button className="btn" aria-label={t`Delete ${p.name}’s account`} onClick={() => setRemoving(p)}>{t("Delete")}</button>}</li>))}</ul>
      </section>
      <Groups people={people} groups={groups} run={run} />
      <section>
        <h2>{t("Invitations")}</h2>
        {fresh?.token && <>
          <p>{t`Send this link to the person. It works once, until ${until(fresh.expires)}, and won’t be shown again.`}</p>
          <CopyField value={doorUrl("invitation", fresh.token)} label={t("Copy invitation")} autoSelect /></>}
        <ul className="lines">{waiting.filter((i) => i.id !== fresh?.id).map((i) => (
          <li key={i.id}><Mail size={20} aria-hidden /><span className="grow">{t("Pending")}<small>{t`Valid until ${until(i.expires)}`}</small></span><button className="btn" onClick={() => run(store.cancelInvite(i.id))}>{t("Cancel invitation")}</button></li>))}</ul>
        {error && <p className="error" role="alert">{error}</p>}
        <button className="btn" onClick={() => run(store.invite().then(setFresh))}><UserPlus size={16} />{t("Invite someone")}</button>
      </section>
      {removing && <Modal title={t`Delete ${removing.name}’s account?`} onClose={() => setRemoving(null)}>
      <p>{t`All of ${removing.name}’s files will be deleted from the disk, including the trash and old versions. You won’t be able to undo this.`}</p>
      <footer><button className="btn" onClick={() => setRemoving(null)}>{t("Cancel")}</button>
        <button className="btn danger" onClick={() => { run(store.removePerson(removing.id)); setRemoving(null); }}><Trash2 size={16} />{t("Delete the account and its files")}</button></footer>
    </Modal>}
    </>
  );
}
