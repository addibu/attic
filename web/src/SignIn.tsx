import { language, setLanguage, t } from "./i18n";
import { useEffect, useState } from "react";
import { go } from "./route";
import { checkInvite, signIn, useAttic } from "./store";
import { Logo } from "./ui";

export function SignIn({ create, invite }: { create: boolean; invite?: string }) {
  const { expired, doors } = useAttic();
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  /** `null` as long as the server does not ask for a code. */
  const [code, setCode] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState("");
  useEffect(() => { if (invite) checkInvite(invite).catch((e: Error) => setRefused(e.message)); }, [invite]);
  if (refused) return <main className="sign"><div><Logo /><h1>{t("Invitation not valid")}</h1><p className="muted">{refused}</p><a className="btn" href="#/files">{t("Sign in")}</a></div></main>;
  return (
    <main className="sign">
      <form onSubmit={async (e) => {
        e.preventDefault(); setBusy(true); setError("");
        try { if (!await signIn(create, name, password, invite, code ?? undefined)) { setCode(""); setBusy(false); } else if (invite) go("files"); } catch (x) { setError((x as Error).message); setBusy(false); }
      }}>
        <Logo />
        <h1>{create ? t("Create your account") : code === null ? t("Sign in") : t("Enter your code")}</h1>
        {invite && <p className="muted">{t("You have been invited to this Attic. Only you will see your files here, except the ones you share.")}</p>}
        {create && !invite && <p className="muted">{t("This is the first account on this Attic. It stays on this machine.")}</p>}
        {expired && !create && <p className="muted">{t("Your session has ended. Sign in again to continue.")}</p>}
        {code !== null && <><p className="muted">{t("Open your authenticator app and copy the code for Attic. Without your phone, use a backup code.")}</p>
          <label className="field">{t("Code")}<input value={code} onChange={(e) => setCode(e.target.value)} inputMode="numeric" autoComplete="one-time-code" spellCheck={false} autoFocus required /></label></>}
        {code === null && <><label className="field">{t("Name")}<input value={name} onChange={(e) => setName(e.target.value)} autoComplete="username" autoFocus required /></label>
        <label className="field">{t("Password")}<input type="password" value={password} onChange={(e) => setPassword(e.target.value)}
          autoComplete={create ? "new-password" : "current-password"} minLength={create ? 10 : undefined} required /></label></>}
        {create && <small>{t("At least 10 characters. Write it down somewhere safe.")}</small>}
        {error && <p className="error" role="alert">{error}</p>}
        <button className="btn primary" disabled={busy}>{create ? t("Create account") : t("Sign in")}</button>
        {!create && code === null && doors.map((d) => <a key={d.url} className="btn" href={d.url}>{d.title}</a>)}
        {code !== null && <button type="button" className="linkish" onClick={() => { setCode(null); setPassword(""); setError(""); }}>{t("Use another account")}</button>}
        <button type="button" className="linkish" lang={language === "fr" ? "en" : "fr"} onClick={() => setLanguage(language === "fr" ? "en" : "fr")}>{language === "fr" ? "English" : "Français"}</button>
      </form>
    </main>
  );
}
