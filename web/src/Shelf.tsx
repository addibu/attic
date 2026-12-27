import { t } from "./i18n";
import { useState, type ReactNode } from "react";
import { ChevronRight, Download } from "lucide-react";
import { Preview } from "./Dialogs";
import { FilePreview, FileView } from "./FilePreview";
import { date, plural, size } from "./format";
import { byId, countIn, pathOf, rowsFor, sizeOf } from "./listing";
import * as store from "./store";
import type { Item } from "./types";
import { KindIcon } from "./ui";

/** Browsing a received share: a public link, or a folder from another Attic. Read-only. */
export function Shelf({ opened, archive, extra }: { opened: store.Opened; archive: string; extra?: (here: Item) => ReactNode }) {
  const { root, items: all } = opened;
  const [error, setError] = useState("");
  const [folder, setFolder] = useState<string | null>(null);
  const [preview, setPreview] = useState<Item | null>(null);
  // The open folder may have disappeared since.
  const here = byId(all, folder) ?? root;
  const rows = rowsFor(all, { view: "files", folder: here.id, query: "", kind: "", days: "", sort: { key: "name", up: true } });
  const [folders, files] = [rows.filter((i) => i.kind === "folder"), rows.filter((i) => i.kind !== "folder")];
  const get = (list: Item[]) => store.download(list, setError, archive);
  return (
    <>
      <div className="head">
        <h1>{pathOf(all, here.id).map((p, k, path) => <span key={p.id}>{k > 0 && <ChevronRight size={18} aria-hidden />}
          {k < path.length - 1 ? <button className="crumb" onClick={() => setFolder(p.id)}>{p.name}</button> : p.name}</span>)}</h1>
        {extra?.(here)}
        {(root.kind !== "folder" || rows.length > 0) && <button className="btn primary" onClick={() => get([here])}><Download size={16} />{root.kind === "folder" ? t("Download all") : t("Download")}</button>}
      </div>
      {error && <p className="error" role="alert">{error}</p>}
      {root.kind !== "folder" ? <><div className="stage"><FileView item={root} /></div><p className="muted">{size(root.size)}</p></> : <div className="content">
        {rows.length === 0 && <p className="muted">{t("This folder is empty.")}</p>}
        {folders.length > 0 && <ul className="folders">{folders.map((i) => (
          <li key={i.id} onClick={() => setFolder(i.id)}><KindIcon kind="folder" size={34} />
            <div className="who"><button className="name">{i.name}</button><small>{plural(countIn(all, i.id), "file")}, {size(sizeOf(all, i))}</small></div></li>))}</ul>}
        {files.length > 0 && <ul className="files">{files.map((i) => (
          <li key={i.id} onClick={() => setPreview(i)}><div className="face"><FilePreview item={i} /></div>
            <div className="cap"><div className="who"><button className="name" title={i.name}><span>{i.name}</span></button><small>{date(i.modified)}, {size(i.size)}</small></div></div></li>))}</ul>}
      </div>}
      {preview && <Preview item={preview} siblings={files} say={setError} onGo={setPreview} onClose={() => setPreview(null)} onDownload={() => get([preview])} />}
    </>
  );
}
