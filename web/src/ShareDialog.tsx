import { t } from "./i18n";
import { useEffect, useState } from "react";
import { Link2, Lock, Trash2, UsersRound } from "lucide-react";
import { until } from "./format";
import { doorUrl } from "./route";
import * as store from "./store";
import type { Item } from "./types";
import { CopyField, Face, Modal } from "./ui";

const day = (ms: number) => { const d = new Date(ms); return new Date(d.getTime() - d.getTimezoneOffset() * 6e4).toISOString().slice(0, 10); };
const DAY = 864e5;

/** Who has access to an item: the other accounts, and the links open to everyone. */
export function ShareDialog({ item, onClose, onPeople, say }: { item: Item; onClose: () => void; onPeople: () => void; say: (t: string) => void }) {
  const { admin } = store.useAttic();
  const [people, setPeople] = useState<store.Person[] | null>(null);
  const [groups, setGroups] = useState<store.Group[]>([]);
  const [address, setAddress] = useState("");
  const [sending, setSending] = useState(false);
  const [state, setState] = useState<store.Sharing | null>(null);
  const [end, setEnd] = useState(day(Date.now() + 7 * DAY));
  const [password, setPassword] = useState("");
  const [fresh, setFresh] = useState("");
  const [error, setError] = useState("");
  const load = async () => { const [p, s, g] = await Promise.all([store.people(), store.sharing(item), store.groups()]); setGroups(g); setPeople(p.filter((x) => !x.me)); setState(s); };
  /** Applies a change, then reads back what the server really kept. */
  const run = (action: Promise<unknown>) => { setError(""); action.then(load).catch((e: Error) => { setError(e.message); load().catch(() => {}); }); };
  useEffect(() => { run(Promise.resolve()); }, [item.id]); // eslint-disable-line react-hooks/exhaustive-deps
  const what = item.kind === "folder" ? t("this folder and everything in it") : t("this file");
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(location.hostname);
  const row = (who: { id: string; name: string }, given: { edit: boolean } | undefined, set: (edit: boolean | null) => Promise<void>, note?: string) => (
    <li key={who.id}>{note ? <i className="avatar small" aria-hidden><UsersRound size={16} /></i> : <Face name={who.name} />}<span>{who.name}{note && <small>{note}</small>}</span>
      <select aria-label={t`Access for ${who.name}`} value={given ? (given.edit ? "edit" : "read") : ""}
        onChange={(e) => run(set(e.target.value ? e.target.value === "edit" : null))}>
        <option value="">{t("No access")}</option><option value="read">{t("Can view")}</option><option value="edit">{t("Can edit")}</option>
      </select></li>
  );
  return (
    <Modal title={t`Share “${item.name}”`} onClose={onClose}>
      <h3>{t("With the people on this Attic")}</h3>
      {people?.length === 0 && <p className="muted">{t("You are alone here for now. ")}{admin ? <button className="linkish" onClick={onPeople}>{t("Invite someone")}</button> : null}</p>}
      <ul className="people">
        {groups.map((g) => row(g, state?.groups.find((x) => x.id === g.id), (edit) => store.shareGroup(item, g.id, edit), t("Group")))}
        {people?.map((p) => row(p, state?.people.find((x) => x.id === p.id), (edit) => store.share(item, p.id, edit)))}
      </ul>

      <h3>{t("With a link")}</h3>
      <p className="muted">{t`Anyone with the link can view and download ${what}, without an account.`}</p>
      {local && <p className="muted">{t("Your Attic is only open on this computer: the link won’t work anywhere else for now.")}</p>}
      {state?.links.map((l) => (
        <div key={l.token} className="link">
          <CopyField value={doorUrl("link", l.token)} label={t("Copy link")} autoSelect={l.token === fresh} />
          <small>{l.locked ? <Lock size={13} aria-hidden /> : <Link2 size={13} aria-hidden />}{t`Until ${until(l.expires)}${l.locked && t(", with a password")}`}</small>
          <button className="linkish" onClick={() => run(store.removeLink(l).then(() => say(t("This link no longer works."))))}><Trash2 size={13} aria-hidden />{t(" Delete")}</button>
        </div>
      ))}
      <form className="new-link" onSubmit={(e) => {
        e.preventDefault();
        // Until the end of the chosen day, in the person's time.
        run(store.addLink(item, new Date(`${end}T23:59:59`).getTime(), password).then((l) => { setFresh(l.token); setPassword(""); }));
      }}>
        <label className="field">{t("Valid until")}<input type="date" value={end} min={day(Date.now())} max={day(Date.now() + 365 * DAY)} onChange={(e) => setEnd(e.target.value)} required /></label>
        <label className="field">{t("Password (optional)")}<input type="password" value={password} minLength={8} autoComplete="new-password" onChange={(e) => setPassword(e.target.value)} /></label>
        <button className="btn">{t("Create a link")}</button>
      </form>
      <details className="sync"><summary>{t("With someone on another Attic")}</summary>
      <p className="muted">{t`This person will get a notification and can view and copy ${what}. The link stays valid for a year, or until you delete it here.`}</p>
      <form className="from-github" onSubmit={(e) => {
        e.preventDefault(); setSending(true);
        run(store.sendElsewhere(item, address.trim()).then(() => { say(t`Sent to ${address.trim()}`); setAddress(""); }).finally(() => setSending(false)));
      }}>
        <label className="field">{t("Their address")}<input value={address} placeholder={t("name@attic.example.org")} onChange={(e) => setAddress(e.target.value)} spellCheck={false} autoCapitalize="none" required /></label>
        <button className="btn" disabled={sending}>{sending ? t("Sending…") : t("Send")}</button>
      </form></details>
      {error && <p className="error" role="alert">{error}</p>}
      <footer><button className="btn primary" onClick={onClose}>{t("Done")}</button></footer>
    </Modal>
  );
}
