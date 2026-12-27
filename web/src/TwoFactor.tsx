import { t } from "./i18n";
import { useState } from "react";
import { ShieldCheck } from "lucide-react";
import * as store from "./store";
import { Modal } from "./ui";

/** The setting, in "My account". */
export function TwoFactor({ say }: { say: (t: string) => void }) {
  const { twoFactor } = store.useAttic();
  const [open, setOpen] = useState(false);
  return (
    <section>
      <h2>{t("Two-factor authentication")}</h2>
      <p className="muted">{twoFactor ? <><ShieldCheck size={16} className="inline" aria-hidden />{t(" On. A code from your phone is asked for each time you sign in.")}</>
        : t("After the password, Attic asks for a code shown by your phone. A stolen password is no longer enough to get in.")}</p>
      <div className="row"><button className="btn" onClick={() => setOpen(true)}>{twoFactor ? t("Turn off") : t("Turn on")}</button></div>
      {open && (twoFactor ? <Disable say={say} onClose={() => setOpen(false)} /> : <Enable say={say} onClose={() => setOpen(false)} />)}
    </section>
  );
}

const CodeField = ({ value, set, label }: { value: string; set: (v: string) => void; label: string }) => (
  <label className="field">{label}<input value={value} onChange={(e) => set(e.target.value)} inputMode="numeric" autoComplete="one-time-code" spellCheck={false} required /></label>
);

function Enable({ say, onClose }: { say: (t: string) => void; onClose: () => void }) {
  const [password, setPassword] = useState("");
  const [setup, setSetup] = useState<store.TwoFactorSetup | null>(null);
  const [code, setCode] = useState("");
  const [recovery, setRecovery] = useState<string[] | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const go = (p: Promise<unknown>) => { setError(""); setBusy(true); p.catch((e: Error) => setError(e.message)).finally(() => setBusy(false)); };
  const done = () => { store.markTwoFactor(true); say(t("Two-factor authentication turned on.")); onClose(); };
  if (recovery) return (
    <Modal title={t("Keep these backup codes")} onClose={done}>
      <p>{t("If you lose your phone, each of these codes lets you sign in once. Write them down somewhere other than Attic: they won’t be shown again.")}</p>
      <ul className="codes">{recovery.map((c) => <li key={c}>{c}</li>)}</ul>
      <footer><button className="btn primary" onClick={done}>{t("I’ve written them down")}</button></footer>
    </Modal>
  );
  return (
    <Modal title={t("Turn on two-factor authentication")} onClose={onClose}>
      {!setup ? (
        <form className="stack" onSubmit={(e) => { e.preventDefault(); go(store.startTwoFactor(password).then(setSetup)); }}>
          <p className="muted">{t("You need an authenticator app on your phone, such as Aegis or Ente Auth, both free software.")}</p>
          <label className="field">{t("Your password")}<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" autoFocus required /></label>
          {error && <p className="error" role="alert">{error}</p>}
          <footer><button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button><button className="btn primary" disabled={busy}>{t("Continue")}</button></footer>
        </form>
      ) : (
        <form className="stack" onSubmit={(e) => { e.preventDefault(); go(store.enableTwoFactor(password, setup.secret, code).then(setRecovery)); }}>
          <p>{t("Scan this code with the app, then enter the six digits it shows.")}</p>
          <svg className="qr" viewBox={`-4 -4 ${setup.width + 8} ${setup.width + 8}`} role="img" aria-label={t("QR code to scan")} shapeRendering="crispEdges"><path d={setup.path} /></svg>
          <p className="muted">{t("On the same phone? ")}<a href={setup.uri}>{t("Open the app")}</a>{t(", or type this key: ")}<span className="path">{setup.secret.match(/.{4}/g)!.join(" ")}</span></p>
          <CodeField label={t("Code shown")} value={code} set={setCode} />
          {error && <p className="error" role="alert">{error}</p>}
          <footer><button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button><button className="btn primary" disabled={busy}>{t("Turn on")}</button></footer>
        </form>
      )}
    </Modal>
  );
}

function Disable({ say, onClose }: { say: (t: string) => void; onClose: () => void }) {
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [error, setError] = useState("");
  return (
    <Modal title={t("Turn off two-factor authentication")} onClose={onClose}>
      <form className="stack" onSubmit={(e) => { e.preventDefault(); setError(""); store.disableTwoFactor(password, code).then(() => { store.markTwoFactor(false); say(t("Two-factor authentication turned off.")); onClose(); }, (x: Error) => setError(x.message)); }}>
        <p className="muted">{t("Your password alone will be enough to get in again.")}</p>
        <label className="field">{t("Your password")}<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" autoFocus required /></label>
        <CodeField label={t("Code from the phone, or backup code")} value={code} set={setCode} />
        {error && <p className="error" role="alert">{error}</p>}
        <footer><button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button><button className="btn danger">{t("Turn off")}</button></footer>
      </form>
    </Modal>
  );
}
