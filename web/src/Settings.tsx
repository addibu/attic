import { t } from "./i18n";
import { useEffect, useRef, type ReactNode } from "react";
import { AppearancePanel, type Look } from "./Appearance";
import { AccountPanel } from "./AccountPanel";
import { Dashboard } from "./Dashboard";
import { ExtensionsPanel } from "./ExtensionsPanel";
import { PeoplePanel } from "./PeoplePanel";
import { useAttic } from "./store";
import type { Item } from "./types";

/** Settings page. Each part has its own address: #/settings/account. */
export function Settings({ section, look, setLook, say, onOpen, onShare }: {
  section: string; look: Look; setLook: (p: Partial<Look>) => void; say: (t: string) => void; onOpen: (i: Item) => void; onShare: (i: Item) => void;
}) {
  const { admin } = useAttic();
  const parts: [string, string, ReactNode][] = [
    ["", t("Dashboard"), <Dashboard say={say} onOpen={onOpen} onShare={onShare} />],
    ["account", t("My account"), <AccountPanel say={say} />],
    ...(admin ? [["people", t("People"), <PeoplePanel />] as [string, string, ReactNode]] : []),
    ["appearance", t("Appearance"), <AppearancePanel look={look} set={setLook} />],
    ["extensions", t("Extensions"), <ExtensionsPanel say={say} />],
  ];
  const here = parts.find(([id]) => id === section) ?? parts[0];
  // On a phone, the open tab may be off screen.
  const tabs = useRef<HTMLElement>(null);
  useEffect(() => { tabs.current?.querySelector("[aria-current]")?.scrollIntoView({ inline: "center", block: "nearest" }); }, [here[0]]);
  return (
    <>
      <nav ref={tabs} className="tabs" aria-label={t("Settings")}>{parts.map(([id, label]) =>
        <a key={id} href={`#/settings${id && `/${id}`}`} aria-current={id === here[0] ? "page" : undefined}>{label}</a>)}</nav>
      <div className="page settings" key={here[0]}>{here[2]}</div>
    </>
  );
}
