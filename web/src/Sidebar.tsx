import { t } from "./i18n";
import { Activity, Clock, HardDrive, Home, Images, Star, Trash2, Users, type LucideIcon } from "lucide-react";
import type { DragEvent } from "react";
import type { Mounted } from "./extensions";
import { size } from "./format";
import { byId } from "./listing";
import { useAttic } from "./store";
import { Tree } from "./Tree";
import type { View } from "./types";
import { ExtIcon, Logo } from "./ui";

export const nav: { view: View; label: string; icon: LucideIcon }[] = [
  { view: "files", label: t("My files"), icon: Home },
  { view: "recents", label: t("Recent"), icon: Clock },
  { view: "photos", label: t("Photos"), icon: Images },
  { view: "favourites", label: t("Favourites"), icon: Star },
  { view: "shared", label: t("Shared"), icon: Users },
  { view: "activity", label: t("Activity"), icon: Activity },
  { view: "trash", label: t("Trash"), icon: Trash2 },
];
export interface DropZone {
  onDragOver: (e: DragEvent) => void;
  onDragLeave: () => void;
  onDrop: (e: DragEvent) => void;
}

export function Sidebar({ view, folder, page, extPages, open, onNavigate, dropOver, dropZone, trashZone }: {
  view: View; folder: string | null; page: string; extPages: Mounted[]; open: boolean; onNavigate: () => void;
  dropOver: string | null; dropZone: (id: string | null) => DropZone; trashZone: DropZone;
}) {
  const { items, machine, disk, badges } = useAttic();
  // A folder someone shares with us opens from "Shared".
  const theirs = !!byId(items, folder)?.owner;
  const here = (on: boolean) => (on ? "page" : undefined);
  return (
    <nav className={open ? "side open" : "side"} aria-label={t("Navigation")} onClick={(e) => { if ((e.target as HTMLElement).closest("a")) onNavigate(); }}>
      <a className="brand" href="#/files"><Logo /></a>
      <a href="#/files" aria-current={here(view === "files" && !folder)} className={dropOver === "root" ? "over" : ""} {...dropZone(null)}>
        <Home size={18} aria-hidden />{t("My files")}</a>
      <Tree all={items} current={folder} over={dropOver} zone={dropZone} />
      <div className="gap" />
      {nav.slice(1).map((n) => (
        <a key={n.view} href={`#/${n.view}`} aria-current={here(view === n.view || ((theirs || view === "neighbor") && n.view === "shared"))}
          {...(n.view === "trash" ? { className: dropOver === "trash" ? "over" : "", ...trashZone } : {})}><n.icon size={18} aria-hidden />{n.label}</a>
      ))}
      {extPages.length > 0 && <div className="gap" />}
      {extPages.map(({ ext, c }) => {
        const path = `${ext.id}/${c.id}`;
        return <a key={path} href={`#/extension/${path}`} aria-current={here(page === path)}><ExtIcon ext={ext.id} icon={c.icon} /><span className="cut">{c.title}</span>{badges[ext.id] > 0 && <b className="badge">{badges[ext.id]}</b>}</a>;
      })}
      <div className="gap" />
      <a className="health" href="#/settings" aria-current={here(view === "settings")}>
        <strong><HardDrive size={16} aria-hidden /><span>{machine}</span></strong>
        <progress className={disk.total > 0 && disk.free < Math.min(5e9, disk.total * 0.1) ? "low" : undefined} max={disk.total} value={disk.total - disk.free} aria-label={t("Disk used")} />
        <span>{t`${size(disk.free)} free`}</span>
        <span>{t("No backup copy")}</span>
      </a>
    </nav>
  );
}
