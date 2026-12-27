import { t } from "./i18n";
import { Download, HardDrive, History, Share2, Star, Users, X } from "lucide-react";
import { useState } from "react";
import { Activity } from "./Activity";
import { Comments } from "./Comments";
import { date, kindLabel, plural, size, takenOn } from "./format";
import { FilePreview } from "./FilePreview";
import { download, useAttic } from "./store";
import { countIn, isTrashed, pathOf, placeOf, sizeOf } from "./listing";
import { Tags } from "./Tags";
import type { Item } from "./types";
import { KindIcon } from "./ui";

export function Details({ item, onClose, onStar, onShare, onVersions, onTag, say }: { onTag: (tag: string) => void; onShare: (i: Item) => void; onVersions: (i: Item) => void; item: Item | undefined; say: (t: string) => void; onClose: () => void; onStar: (i: Item) => void }) {
  const { items: all, machine } = useAttic();
  /** Item whose history is unfolded. */
  const [past, setPast] = useState("");
  const close = <button className="icon" onClick={onClose} aria-label={t("Close details")}><X size={20} /></button>;
  if (!item) return <aside className="details"><header><h2>{t("Details")}</h2>{close}</header><p className="muted">{t("Select a file to see its information.")}</p></aside>;
  const by = pathOf(all, item.id).find((p) => p.shared);
  const access = item.owner ? t`Shared by ${item.owner}, ${item.role === "read" ? t("read-only") : t("you can edit it")}`
    : by ? (by.id === item.id ? t("You share it") : t`Shared with the folder “${by.name}”`) : t("Only you have access");
  return (
    <aside className="details" aria-label={t("Details")}>
      <header><h2><KindIcon kind={item.kind} size={18} />{item.name}</h2>{close}</header>
      {item.kind !== "folder" && <div className="face"><FilePreview key={item.id} item={item} /></div>}
      {!isTrashed(all, item) && <div className="row">
        <button className="btn" onClick={() => download([item], say)}><Download size={16} />{t("Download")}</button>
        <button className="btn" aria-pressed={item.starred} onClick={() => onStar(item)}>
          <Star size={16} fill={item.starred ? "currentColor" : "none"} />{item.starred ? t("Favourite") : t("Add to favourites")}</button>
        {item.role === "owner" && <button className="btn" onClick={() => onShare(item)}><Share2 size={16} />{t("Share")}</button>}
        {item.versions > 0 && item.role !== "read" && <button className="btn" onClick={() => onVersions(item)}><History size={16} />{t("Versions")}</button>}
      </div>}
      {!isTrashed(all, item) && <Tags key={item.id} item={item} say={say} onSearch={onTag} />}
      <section><h3>{t("Where it is")}</h3>
        <ul className="where"><li><HardDrive size={16} /><span>{machine}</span></li><li><Users size={16} /><span>{access}</span></li></ul></section>
      <section><h3>{t("Information")}</h3>
        <dl><dt>{t("Type")}</dt><dd>{kindLabel[item.kind]}</dd><dt>{t("Size")}</dt><dd>{size(sizeOf(all, item))}</dd>
          {item.kind === "folder" && <><dt>{t("Contents")}</dt><dd>{plural(countIn(all, item.id), "file")}</dd></>}
          {item.taken && <><dt>{t("Taken")}</dt><dd>{takenOn(item.taken)}</dd></>}
          <dt>{t("Modified")}</dt><dd>{date(item.modified)}</dd>{item.kind !== "folder" && <><dt>{t("Added")}</dt><dd>{date(item.added)}</dd></>}
          <dt>{t("Folder")}</dt><dd>{placeOf(all, item)}</dd></dl></section>
      {!isTrashed(all, item) && <Comments key={item.id} item={item} />}
      <section className="past"><h3>{t("Activity")}</h3>
        {past === item.id ? <Activity item={item.id} /> : <button className="linkish" onClick={() => setPast(item.id)}>{t("Show what happened")}</button>}</section>
    </aside>
  );
}
