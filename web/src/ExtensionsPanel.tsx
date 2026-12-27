import { t } from "./i18n";
import { useEffect, useState } from "react";
import { catalogue, explain, install, isFull, leaks, loadExtensions, setEnabled, uninstall, update, useExtensions, type Extension, type Offer } from "./extensions";
import { ExtensionFrame } from "./ExtensionFrame";
import { useAttic } from "./store";
import { Modal } from "./ui";

export function ExtensionsPanel({ say }: { say: (t: string) => void }) {
  const { admin } = useAttic();
  const all = useExtensions();
  const [offers, setOffers] = useState<Offer[]>([]);
  const [ask, setAsk] = useState<Extension | null>(null);
  /** Extension whose setup page is open. */
  const [setup, setSetup] = useState<Extension | null>(null);
  const accept = async (e: Extension) => { await setEnabled(e, true); if (e.contributes!.setup) setSetup(e); };
  const [url, setUrl] = useState("");
  /** What is being installed or updated. */
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const run = (what: string, p: Promise<unknown>) => { setError(""); setBusy(what); p.catch((e: Error) => setError(e.message)).finally(() => setBusy("")); };
  useEffect(() => { run("", Promise.all([loadExtensions(), catalogue().then(setOffers)])); }, []);
  const add = (source: string, id?: string) => run(id ?? source, install(source, id).then((e) => { setUrl(""); setAsk(e); }));
  const refresh = (e: Extension) => run(e.id, update(e).then((did) => say(did ? t`“${e.name ?? e.id}” is up to date.` : t("Nothing new."))));
  const newer = (e: Extension) => offers.find((o) => o.id === e.id && o.source === e.source)?.version;
  const left = offers.filter((o) => !all.some((e) => e.id === o.id));

  return (
    <>
    <section>
      <h2>{t("Installed extensions")}</h2>
      {all.length === 0 && <p className="muted">{t("No extensions installed.")}</p>}
      <ul className="exts">{all.map((e) => (
        <li key={e.id}>
          <div><strong>{e.name ?? e.id}</strong>{e.version && <em> {e.version}{e.author && t`, by ${e.author}`}</em>}
            {e.description && <small>{e.description}</small>}
            {e.source?.startsWith("https://") && <small><a href={e.source} target="_blank" rel="noreferrer">{t("View the code on GitHub")}</a></small>}
            {e.error && <small className="error">{e.error}</small>}
            {e.failure && <small className="error">{isFull(e) ? t`It isn’t working: ${e.failure}` : t`Its background task failed: ${e.failure}`}</small>}
            {isFull(e) && <small>{e.enabled ? t("Full access, turned on for everyone.") : t("Asks for full access.")}</small>}
            {e.enabled && !e.ready && (admin || !isFull(e)) && <small className="error">{t("It still needs to be set up.")}</small>}
            {e.changed && <small className="error">{t("Updated: it asks for more permissions. Turn it on again to accept them.")}</small>}</div>
          <div className="acts">
            {admin && e.source && (e.source !== "attic" || newer(e) !== e.version) &&
              <button className="btn" disabled={!!busy} onClick={() => refresh(e)}>{busy === e.id ? t("Checking…") : e.source === "attic" ? t`Update to version ${newer(e)}` : t("Check for updates")}</button>}
            {admin && e.source && <button className="btn" disabled={!!busy} aria-label={t`Remove ${e.name ?? e.id}`} onClick={() => run(e.id, uninstall(e).then(() => say(t`“${e.name ?? e.id}” has been removed.`)))}>{t("Remove")}</button>}
            {e.enabled && e.contributes?.setup && (admin || !isFull(e)) && <button className={e.ready ? "btn" : "btn primary"} disabled={!!busy} aria-label={t`Configure ${e.name}`} onClick={() => setSetup(e)}>{t("Configure")}</button>}
            {!e.error && (admin || !isFull(e)) && <button className={e.enabled ? "btn" : "btn primary"} disabled={!!busy} onClick={() => (e.enabled ? run(e.id, setEnabled(e, false)) : setAsk(e))}>{e.enabled ? t("Turn off") : t("Turn on")}</button>}</div>
        </li>))}</ul>
      {error && <p className="error" role="alert">{error}</p>}
    </section>

    {admin && left.length > 0 && <section>
      <h2>{t("Catalogue")}</h2>
      <p className="muted">{t("Offered by the project and the community. Each person then chooses which ones to turn on.")}</p>
      <ul className="exts">{left.map((o) => (
        <li key={o.id}>
          <div><strong>{o.name}</strong><em> {o.version}{t`, by ${o.author}`}</em><small>{o.description}</small>
            {o.source !== "attic" && <small><a href={o.source} target="_blank" rel="noreferrer">{t("View the code on GitHub")}</a></small>}</div>
          <button className="btn" disabled={!!busy} aria-label={t`Install ${o.name}`} onClick={() => add(o.source, o.source === "attic" ? o.id : undefined)}>{busy && [o.id, o.source].includes(busy) ? t("Installing…") : t("Install")}</button>
        </li>))}</ul>
    </section>}

    {admin && <section>
      <h2>{t("Add from GitHub")}</h2>
      <p className="muted">{t("These extensions have not been reviewed by the project. Attic contacts GitHub when you install one and when you check for updates, never on its own.")}</p>
      <form className="from-github" onSubmit={(e) => { e.preventDefault(); add(url); }}>
        <label className="field">{t("Repository address")}<input type="text" inputMode="url" value={url} placeholder={t("https://github.com/account/extension")} onChange={(e) => setUrl(e.target.value)} spellCheck={false} autoCapitalize="none" required /></label>
        <button className="btn" disabled={!!busy}>{busy && busy === url ? t("Installing…") : t("Install")}</button>
      </form>
    </section>}

    {ask && <Modal key="ask" title={t`Turn on “${ask.name}”?`} onClose={() => setAsk(null)}>
      {isFull(ask) ? <><p>{t("This extension asks for full access. Nothing limits it. It will be able to:")}</p>
          <ul className="rights"><li>{t("read, change and erase everyone’s files")}</li><li>{t("act as any person, and see the passwords typed into Attic")}</li><li>{t("run a program on this computer, with the same rights as Attic")}</li></ul>
          <p className="error">{t("It will be on for everyone on this Attic. Only accept if you know its author or have read its code.")}</p></>
        : ask.permissions!.length ? <><p>{t("This extension will be able to:")}</p><ul className="rights">{ask.permissions!.map((p) => <li key={p}>{explain(p)}</li>)}</ul></>
        : <p>{t("It will only see the files you open with it and what it saves itself.")}</p>}
      {ask.permissions!.includes("files:read") && ask.permissions!.some(leaks) &&
        <p className="error">{t("So it can send your files outside this machine. Accept only if you trust its author.")}</p>}
      <footer><button className="btn" onClick={() => setAsk(null)}>{t("Not now")}</button>
        <button className="btn primary" onClick={() => { run(ask.id, accept(ask)); setAsk(null); }}>{t("Turn on")}</button></footer>
    </Modal>}
    {setup && <Modal key="setup" wide title={setup.contributes!.setup!.title} onClose={() => setSetup(null)}>
      <div className="setup"><ExtensionFrame ext={setup} c={{ id: "setup", fileTypes: [], ...setup.contributes!.setup! }} type="setup" files={[]} say={say} onClose={() => setSetup(null)} /></div>
    </Modal>}
    </>
  );
}
