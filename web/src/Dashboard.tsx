import { t } from "./i18n";
import { useEffect, useState } from "react";
import { HardDrive, Link2, Lock, Puzzle, ShieldAlert, Trash2, Upload, Users, type LucideIcon } from "lucide-react";
import { ExtensionFrame } from "./ExtensionFrame";
import { useExtensions, widgets } from "./extensions";
import { date, plural, size, until } from "./format";
import { byId, isTrashed, placeOf } from "./listing";
import * as store from "./store";
import type { Item } from "./types";
import { KindIcon } from "./ui";
import { useLeft } from "./uploads";
import { biggest, share, soonErased, usage } from "./usage";

/** What calls for a decision. Nothing is displayed when all is well. */
interface Notice { icon: LucideIcon; text: string; hint: string; link?: [string, string] }

export function Dashboard({ say, onOpen, onShare }: { say: (t: string) => void; onOpen: (i: Item) => void; onShare: (i: Item) => void }) {
  const { items, machine, disk, versions, quota, admin } = store.useAttic();
  const left = useLeft();
  const extensions = useExtensions();
  const [shared, setShared] = useState<store.AllShared | null>(null);
  const [about, setAbout] = useState<store.About | null>(null);
  const [error, setError] = useState("");
  const load = () => store.allShared().then(setShared, (e: Error) => setError(e.message));
  // The list also changes from another device: what is shared follows.
  useEffect(() => { load(); }, [items]);
  useEffect(() => { store.about().then(setAbout, () => {}); }, []);

  const parts = usage(items, versions);
  const used = parts.reduce((n, p) => n + p.size, 0);
  const trash = parts.find((p) => p.id === "trash")!.size;
  const soon = soonErased(items, Date.now());
  const big = biggest(items, 5);
  const full = disk.total > 0 && disk.free < Math.min(5e9, disk.total * 0.1);

  /** Only offer to empty the trash if it makes a difference. */
  const worth = trash > 50e6;

  const notices: Notice[] = [
    ...(quota !== null && used > quota * 0.9 ? [{ icon: HardDrive, text: used >= quota ? t("Your storage is full") : t`Only ${size(quota - used)} left of your ${size(quota)}`,
      hint: trash > 0 ? t`Emptying the trash would free ${size(trash)}.` : t("Free up space, or ask the person who runs this Attic for more."), link: trash > 0 ? ["#/trash", t("Open trash")] as [string, string] : undefined }] : []),
    ...(full ? [{ icon: HardDrive, text: t`Only ${size(disk.free)} free on ${machine}`, hint: worth ? t`Emptying the trash would free ${size(trash)}.` : t("Free up some space so you can upload more files."),
      link: worth ? ["#/trash", t("Open trash")] as [string, string] : undefined }] : []),
    ...(soon.length ? [{ icon: Trash2, text: t`${plural(soon.length, "item")} in the trash to be deleted this week`,
      hint: t("Restore what you want to keep."), link: ["#/trash", t("Open trash")] as [string, string] }] : []),
    ...(left.length ? [{ icon: Upload, text: plural(left.length, "interrupted upload"), hint: t("Choose the file again, at the bottom of the screen, to continue.") }] : []),
    ...extensions.filter((e) => e.failure && !e.changed && !e.error).map((e) => ({ icon: Puzzle, text: t`“${e.name}” couldn’t finish its background work`,
      hint: e.failure!, link: ["#/settings/extensions", t("See extensions")] as [string, string] })),
    ...extensions.filter((e) => e.changed || e.error).map((e) => ({ icon: Puzzle, text: t`The extension “${e.name ?? e.id}” is stopped`,
      hint: e.error ?? t("It has asked for more permissions since its update."), link: ["#/settings/extensions", t("See extensions")] as [string, string] })),
    { icon: ShieldAlert, text: t("No backup copy"), hint: t`Attic doesn’t make backups yet: your files exist only on ${machine}. Keep your originals somewhere else.` },
  ];
  /** A shared item, with the people and links that give access to it. */
  const given = [...new Set([...(shared?.people ?? []), ...(shared?.links ?? [])].map((x) => x.item))].flatMap((id) => {
    const item = byId(items, id);
    return item ? [{ item, people: shared!.people.filter((p) => p.item === id), links: shared!.links.filter((l) => l.item === id) }] : [];
  });

  return (
    <>
      <section aria-labelledby="attention">
        <h2 id="attention">{t("Needs attention")}</h2>
        <ul className="notices">{notices.map((n) => (
          <li key={n.text}><n.icon size={18} aria-hidden /><span className="grow">{n.text}<small>{n.hint}</small></span>
            {n.link && <a className="btn" href={n.link[0]}>{n.link[1]}</a>}</li>))}</ul>
      </section>

      {widgets(extensions).map((w) => <section key={`${w.ext.id}/${w.c.id}`} aria-label={w.c.title}>
        <h2>{w.c.title}</h2><div className="widget"><ExtensionFrame {...w} type="widget" files={[]} say={say} onClose={() => {}} /></div></section>)}

      <section aria-labelledby="place">
        <h2 id="place">{t("Space used")}</h2>
        <p className="hero">{size(used)}{quota !== null && <small>{t`of ${size(quota)} allowed`}</small>}</p>
        {used > 0 && <div className="parts" aria-hidden>{parts.filter((p) => p.size > 0).map((p) =>
          <i key={p.id} data-part={p.id} style={{ flexGrow: p.size }} title={t`${p.label}: ${size(p.size)}, ${share(p.size, used)}`} />)}</div>}
        <table className="plain"><tbody>{parts.filter((p) => p.size > 0).map((p) => (
          <tr key={p.id}><td><i className="dot" data-part={p.id} aria-hidden />{p.label}</td><td className="num muted">{share(p.size, used)}</td><td className="num">{size(p.size)}</td></tr>))}</tbody></table>
        <p className="disk"><HardDrive size={16} aria-hidden />{t`${size(disk.free)} free out of ${size(disk.total)}, on the disk of ${machine}`}</p>
      </section>

      {big.length > 0 && <section aria-labelledby="largest">
        <h2 id="largest">{t("Your largest files")}</h2>
        <ul className="lines">{big.map((i) => (
          <li key={i.id}><KindIcon kind={i.kind} size={20} />
            <span className="grow"><button className="name" onClick={() => onOpen(i)}>{i.name}</button><small>{isTrashed(items, i) ? t("Trash") : placeOf(items, i)}, {date(i.modified)}</small></span>
            <span className="num">{size(i.size)}</span></li>))}</ul>
      </section>}

      <section aria-labelledby="sharing">
        <h2 id="sharing">{t("What you share")}</h2>
        {shared && !given.length && <p className="muted">{t("Only you can access your files.")}</p>}
        <ul className="lines">{given.map(({ item, people, links }) => (
          <li key={item.id}><KindIcon kind={item.kind} size={20} />
            <span className="grow"><strong>{item.name}</strong>
              {people.length > 0 && <small><Users size={13} aria-hidden />{people.map((p) => `${p.name} (${p.edit ? t("can edit") : t("can view")})`).join(", ")}</small>}
              {links.map((l) => <small key={l.token}>{l.locked ? <Lock size={13} aria-hidden /> : <Link2 size={13} aria-hidden />}{t`Link open until ${until(l.expires)}${l.locked && t(", with a password")}`}<button className="linkish" aria-label={t`Delete the link to ${item.name}`} onClick={() => { store.removeLink(l).then(() => { say(t("This link no longer works.")); return load(); }, (e: Error) => setError(e.message)); }}>{t("Delete")}</button></small>)}</span>
            <button className="btn" onClick={() => onShare(item)}>{t("Change")}</button></li>))}</ul>
        {error && <p className="error" role="alert">{error}</p>}
      </section>

      {about && <section aria-labelledby="about">
        <h2 id="about">{t("About")}</h2>
        <table className="plain"><tbody>
          <tr><td>{t("Version")}</td><td>{t`Attic ${about.version}`}</td></tr>
          {admin && about.data && <tr><td>{t("Your data is in")}</td><td className="path">{about.data}</td></tr>}
          <tr><td>{t("Licence")}</td><td>{t("Free software, AGPL-3.0 or later")}</td></tr>
        </tbody></table>
      </section>}
    </>
  );
}
