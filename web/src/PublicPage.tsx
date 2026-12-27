import { t } from "./i18n";
import { useEffect, useState } from "react";
import { until } from "./format";
import { Shelf } from "./Shelf";
import * as store from "./store";
import { Logo } from "./ui";

/** What someone who opens a public link sees, without an account. */
export function PublicPage({ token }: { token: string }) {
  const [state, setState] = useState<store.Opened | null | undefined>(undefined);
  const [password, setPassword] = useState("");
  const [error, setError] = useState("");
  const [gone, setGone] = useState("");
  const load = () => store.openLink(token).then(setState, (e: Error) => setGone(e.message));
  useEffect(() => { load(); }, []); // eslint-disable-line react-hooks/exhaustive-deps

  if (gone) return <main className="sign"><div><Logo /><h1>{t("Link unavailable")}</h1><p className="muted">{gone}</p></div></main>;
  if (state === undefined) return null;
  if (state === null) return (
    <main className="sign"><form onSubmit={(e) => { e.preventDefault(); setError(""); store.unlockLink(token, password).then(load, (x: Error) => setError(x.message)); }}>
      <Logo /><h1>{t("This link is protected")}</h1>
      <label className="field">{t("Password")}<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoFocus required /></label>
      {error && <p className="error" role="alert">{error}</p>}
      <button className="btn primary">{t("Open")}</button></form></main>
  );
  return (
    <div className="public">
      <header><Logo /><span className="muted">{t`Shared by ${state.owner} until ${until(state.expires)}`}</span></header>
      <main><Shelf opened={state} archive={`/api/public/${token}/archive`} /></main>
    </div>
  );
}
