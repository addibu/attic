import { useLayoutEffect, useState } from "react";
import { Modal } from "./ui";

export interface Look { color: string; theme: "auto" | "light" | "dark"; density: "comfort" | "compact"; grid: boolean }
const initial: Look = { color: "teal", theme: "auto", density: "comfort", grid: true };
const colors = [["teal", "Teal"], ["blue", "Blue"], ["green", "Green"], ["purple", "Purple"], ["orange", "Orange"], ["pink", "Pink"], ["grey", "Grey"]];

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

export function AppearanceDialog({ look, set, onClose }: { look: Look; set: (p: Partial<Look>) => void; onClose: () => void }) {
  return (
    <Modal title="Appearance" onClose={onClose}>
      <fieldset className="choice"><legend>Colour</legend>
        <div className="swatches">{colors.map(([id, label]) =>
          <button key={id} data-color={id} aria-pressed={look.color === id} onClick={() => set({ color: id })}><i />{label}</button>)}</div></fieldset>
      <Choice label="Theme" value={look.theme} onChange={(theme) => set({ theme })} options={[["auto", "Same as device"], ["light", "Light"], ["dark", "Dark"]]} />
      <Choice label="Density" value={look.density} onChange={(density) => set({ density })} options={[["comfort", "Comfortable"], ["compact", "Compact"]]} />
      <Choice label="File view" value={look.grid ? "grid" : "list"} onChange={(v) => set({ grid: v === "grid" })} options={[["grid", "Grid"], ["list", "List"]]} />
      <footer><button className="btn primary" onClick={onClose}>Done</button></footer>
    </Modal>
  );
}
