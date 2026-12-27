import { language, setLanguage, t } from "./i18n";
import { useLayoutEffect, useState } from "react";

export interface Look { color: string; theme: "auto" | "light" | "dark"; density: "comfort" | "compact"; grid: boolean }
const initial: Look = { color: "teal", theme: "auto", density: "comfort", grid: true };
const colors = [["teal", t("Teal")], ["blue", t("Blue")], ["green", t("Green")], ["purple", t("Purple")], ["orange", t("Orange")], ["pink", t("Pink")], ["grey", t("Grey")]];

/** The appearance the person chose, kept in the browser. */
export function useLook() {
  const [look, setLook] = useState<Look>(() => {
    try { return { ...initial, ...JSON.parse(localStorage.getItem("attic-look") ?? "{}") }; } catch { return initial; }
  });
  useLayoutEffect(() => {
    Object.assign(document.documentElement.dataset, { color: look.color, theme: look.theme, density: look.density });
    try { localStorage.setItem("attic-look", JSON.stringify(look)); } catch { /* storage blocked: the setting lasts for this visit */ }
  }, [look]);
  return [look, (p: Partial<Look>) => setLook((l) => ({ ...l, ...p }))] as const;
}

function Choice<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: [T, string][]; onChange: (v: T) => void }) {
  return (
    <fieldset className="choice"><legend>{label}</legend>
      <div className="seg">{options.map(([v, l]) => <button key={v} aria-pressed={v === value} onClick={() => onChange(v)}>{l}</button>)}</div>
    </fieldset>
  );
}

export function AppearancePanel({ look, set }: { look: Look; set: (p: Partial<Look>) => void }) {
  return (
    <section>
      <h2>{t("Appearance")}</h2>
      <p className="muted">{t("These choices apply to this device only.")}</p>
      <Choice label={t("Language")} value={language} onChange={setLanguage} options={[["fr", "Français"], ["en", "English"]]} />
      <fieldset className="choice"><legend>{t("Colour")}</legend>
        <div className="swatches">{colors.map(([id, label]) =>
          <button key={id} data-color={id} aria-pressed={look.color === id} onClick={() => set({ color: id })}><i />{label}</button>)}</div></fieldset>
      <Choice label={t("Theme")} value={look.theme} onChange={(theme) => set({ theme })} options={[["auto", t("Same as device")], ["light", t("Light")], ["dark", t("Dark")]]} />
      <Choice label={t("Density")} value={look.density} onChange={(density) => set({ density })} options={[["comfort", t("Comfortable")], ["compact", t("Compact")]]} />
      <Choice label={t("File view")} value={look.grid ? "grid" : "list"} onChange={(v) => set({ grid: v === "grid" })} options={[["grid", t("Grid")], ["list", t("List")]]} />
    </section>
  );
}
