import { t } from "./i18n";
import { useState } from "react";
import { Plus, UsersRound } from "lucide-react";
import * as store from "./store";
import { Modal } from "./ui";

/** Groups: sharing with several people at once. */
export function Groups({ people, groups, run }: { people: store.Person[]; groups: store.Group[]; run: (p: Promise<unknown>) => void }) {
  const [edit, setEdit] = useState<Partial<store.Group> | null>(null);
  return (
    <section>
      <h2>{t("Groups")}</h2>
      <p className="muted">{t("Sharing with a group gives access to everyone in it, including people who join later.")}</p>
      <ul className="lines">{groups.map((g) => (
        <li key={g.id} className="person"><i className="avatar small" aria-hidden><UsersRound size={16} /></i><span className="grow"><strong>{g.name}</strong><small>{people.filter((p) => g.members.includes(p.id)).map((p) => p.name).join(", ") || t("Nobody yet")}</small></span>
          <button className="btn" aria-label={t`Edit group ${g.name}`} onClick={() => setEdit(g)}>{t("Change")}</button></li>))}</ul>
      <button className="btn" onClick={() => setEdit({ name: "", members: [] })}><Plus size={16} />{t("Create a group")}</button>
      {edit && <GroupDialog key={edit.id ?? ""} group={edit} people={people} run={run} onClose={() => setEdit(null)} />}
    </section>
  );
}

function GroupDialog({ group, people, run, onClose }: { group: Partial<store.Group>; people: store.Person[]; run: (p: Promise<unknown>) => void; onClose: () => void }) {
  const [name, setName] = useState(group.name!);
  const [members, setMembers] = useState(group.members!);
  const [error, setError] = useState("");
  const [removing, setRemoving] = useState(false);
  const done = (p: Promise<unknown>) => p.then(() => { run(Promise.resolve()); onClose(); }, (e: Error) => setError(e.message));
  return (
    <Modal title={group.id ? t`Group “${group.name}”` : t("New group")} onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); setError(""); done(store.saveGroup({ id: group.id, name: name.trim(), members })); }}>
        <label className="field">{t("Name")}<input value={name} maxLength={60} onChange={(e) => setName(e.target.value)} autoFocus required /></label>
        {people.map((p) => <label key={p.id} className="check"><input type="checkbox" checked={members.includes(p.id)} onChange={(e) => setMembers((m) => (e.target.checked ? [...m, p.id] : m.filter((x) => x !== p.id)))} />{p.name}</label>)}
        {removing && <p className="error">{t("Its people will lose access to what was shared with the group. No file is deleted.")}</p>}
        {error && <p className="error" role="alert">{error}</p>}
        <footer className="wrap">
          {group.id && <button type="button" className={removing ? "btn danger push-right" : "btn push-right"} onClick={() => (removing ? done(store.removeGroup(group as store.Group)) : setRemoving(true))}>{t("Delete group")}</button>}
          <button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button><button className="btn primary" disabled={!name.trim()}>{t("Save")}</button></footer>
      </form>
    </Modal>
  );
}
