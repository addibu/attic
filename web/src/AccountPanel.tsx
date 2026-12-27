import { t } from "./i18n";
import { useEffect, useState } from "react";
import { LogOut, Monitor, Smartphone } from "lucide-react";
import { date, deviceName } from "./format";
import { PasswordDialog } from "./PasswordDialog";
import { Programs } from "./Programs";
import { TwoFactor } from "./TwoFactor";
import * as store from "./store";
import { uploading } from "./uploads";

export function AccountPanel({ say }: { say: (t: string) => void }) {
  const { user, admin, outside } = store.useAttic();
  const [devices, setDevices] = useState<store.Device[]>([]);
  const [changing, setChanging] = useState(false);
  const [error, setError] = useState("");
  const fail = (e: Error) => setError(e.message);
  const load = () => store.devices().then(setDevices, fail);
  useEffect(() => { load(); }, []);
  return (
    <>
      <section>
        <h2>{user}</h2>
        <p className="muted">{admin ? t("You manage this Attic: you can invite and remove people.") : t("Only you can see your files, except the ones you share.")}</p>
        <div className="row">
          {!outside && <button className="btn" onClick={() => setChanging(true)}>{t("Change password")}</button>}
          <button className="btn" onClick={() => { if (uploading()) setError(t("An upload is in progress. Wait for it to finish, or cancel it.")); else store.signOut().catch(fail); }}><LogOut size={16} />{t("Sign out")}</button>
        </div>
        {error && <p className="error" role="alert">{error}</p>}
      </section>
      {!outside && <TwoFactor say={say} />}
      <Programs say={say} />
      <section>
        <h2>{t("Signed-in devices")}</h2>
        <p className="muted">{t("If you don’t recognise one, sign it out, then change your password.")}</p>
        <ul className="lines">{devices.map((d) => {
          const name = deviceName(d.device);
          const Icon = /iPhone|iPad|Android/.test(name) ? Smartphone : Monitor;
          return (
            <li key={d.id}><Icon size={20} aria-hidden /><span className="grow"><strong>{name}</strong><small>{d.current ? t("This device") : d.seen ? t`Seen: ${date(new Date(d.seen).toISOString())}` : t("Last visit unknown")}</small></span>
              {!d.current && <button className="btn" aria-label={t`Sign out ${name}`} onClick={() => { store.disconnect(d).then(() => { say(t("Device signed out.")); return load(); }, fail); }}>{t("Disconnect")}</button>}</li>
          );
        })}</ul>
      </section>
      {changing && <PasswordDialog say={(t) => { say(t); load(); }} onClose={() => setChanging(false)} />}
    </>
  );
}
