import { t } from "./i18n";
import { useState } from "react";
import { changePassword, useAttic } from "./store";
import { Modal } from "./ui";

export function PasswordDialog({ onClose, say }: { onClose: () => void; say: (t: string) => void }) {
  const { user } = useAttic();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const [error, setError] = useState("");
  const field = (label: string, value: string, set: (v: string) => void, kind: string, min?: number) => (
    <label className="field">{label}<input type="password" value={value} onChange={(e) => set(e.target.value)} autoComplete={kind} minLength={min} required /></label>
  );
  return (
    <Modal title={t("Change password")} onClose={onClose}>
      <form className="stack" onSubmit={async (e) => {
        e.preventDefault();
        if (next !== again) return setError(t("The two new passwords are different."));
        try {
          await changePassword(current, next);
          onClose();
          say(t("Password changed. Your other devices have been signed out."));
        } catch (x) { setError((x as Error).message); }
      }}>
        <input type="text" name="username" autoComplete="username" value={user} readOnly hidden />
        {field(t("Current password"), current, setCurrent, "current-password")}
        {field(t("New password (at least 10 characters)"), next, setNext, "new-password", 10)}
        {field(t("Once more"), again, setAgain, "new-password", 10)}
        {error && <p className="error" role="alert">{error}</p>}
        <footer><button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button><button className="btn primary">{t("Change")}</button></footer>
      </form>
    </Modal>
  );
}
