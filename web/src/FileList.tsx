import { t } from "./i18n";
import { useEffect, useRef, useState, type HTMLAttributes, type MouseEvent } from "react";
import { ArrowDown, ArrowUp, FolderOpen, MessageSquare, MoreVertical, Star, Users } from "lucide-react";
import { date, plural, size } from "./format";
import { FilePreview } from "./FilePreview";
import { SHARED, countIn, placeOf, sizeOf, type Sort, type SortKey } from "./listing";
import type { Item } from "./types";
import { KindIcon } from "./ui";

const STEP = 200;

export interface FileListProps {
  all: Item[]; rows: Item[]; grid: boolean; inTrash: boolean;
  /** Displays the "Location" column: search, favourites, trash… */
  showPath: boolean;
  sel: string[]; setSel: (f: (s: string[]) => string[]) => void;
  /** Absent when the order is imposed. */
  sort?: Sort; setSort: (s: Sort) => void;
  /** "Recent" shows the arrival date. */
  byArrival: boolean;
  /** A row's selection, drag and drop, and context menu. */
  itemProps: (i: Item) => HTMLAttributes<HTMLElement>;
  onOpen: (i: Item) => void;
  onMenu: (i: Item, at: { x: number; y: number }) => void;
}

/** The list or the grid. Only displays the beginning; the rest comes with scrolling. */
export function FileList(p: FileListProps) {
  const { all, rows, sel } = p;
  const [limit, setLimit] = useState(STEP);
  const end = useRef<HTMLDivElement>(null);
  // Keyboard selection may go beyond what is already displayed.
  const last = sel.length === 1 ? rows.findIndex((r) => r.id === sel[0]) : -1;
  const shown = Math.max(limit, last + 20);
  const more = shown < rows.length;
  useEffect(() => {
    if (!more) return;
    const o = new IntersectionObserver(([e]) => { if (e.isIntersecting) setLimit(shown + STEP); }, { rootMargin: "800px" });
    o.observe(end.current!);
    return () => o.disconnect();
  }, [more, shown]);

  const toggle = (i: Item) => (
    <input type="checkbox" aria-label={t`Select ${i.name}`} checked={sel.includes(i.id)}
      onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}
      onChange={() => p.setSel((s) => (s.includes(i.id) ? s.filter((x) => x !== i.id) : [...s, i.id]))} />
  );
  const name = (i: Item) => (
    <button className="name" title={i.name} onDoubleClick={(e) => e.stopPropagation()}
      onClick={(e) => { if (e.metaKey || e.ctrlKey || e.shiftKey) return; e.stopPropagation(); if (e.detail < 2) p.onOpen(i); }}><span>{i.name}</span></button>
  );
  const star = (i: Item) => (i.starred || i.shared || i.comments > 0 || i.parentId === SHARED) && <span className="marks">
    {(i.shared || i.parentId === SHARED) && <Users size={14} aria-label={i.owner ? t`Shared by ${i.owner}` : t("Shared with others")} />}
    {i.comments > 0 && <MessageSquare size={14} aria-label={plural(i.comments, "comment")} />}
    {i.starred && <Star size={14} fill="currentColor" aria-label={t("Favourite")} />}</span>;
  const menu = (i: Item) => (
    <button className="icon more" aria-label={t`Actions for ${i.name}`} onClick={(e: MouseEvent<HTMLElement>) => {
      e.stopPropagation();
      const r = e.currentTarget.getBoundingClientRect();
      p.onMenu(i, { x: r.left, y: r.bottom });
    }}><MoreVertical size={18} /></button>
  );
  const when = (i: Item) => date(p.inTrash ? i.trashedAt! : p.byArrival ? i.added : i.modified);
  const head = (key: SortKey, label: string, cls = "") => (
    <th className={cls} aria-sort={p.sort?.key === key ? (p.sort.up ? "ascending" : "descending") : "none"}>
      {!p.sort ? label : (
        <button onClick={() => p.setSort({ key, up: p.sort!.key === key ? !p.sort!.up : key === "name" })}>
          {label}{p.sort.key === key && (p.sort.up ? <ArrowUp size={14} /> : <ArrowDown size={14} />)}
        </button>
      )}
    </th>
  );
  const sentinel = more && <div ref={end} className="sentinel" />;

  if (p.grid) {
    const folders = rows.filter((r) => r.kind === "folder");
    const files = rows.filter((r) => r.kind !== "folder");
    return <>
      {folders.length > 0 && <section><h2>{t("Folders")}</h2><ul className="folders">{folders.slice(0, shown).map((i) => (
        <li key={i.id} {...p.itemProps(i)}>
          <KindIcon kind="folder" size={34} />
          <div className="who">{name(i)}<small>{i.parentId === SHARED ? t`By ${i.owner}` : <>{plural(countIn(all, i.id), "file")}, {size(sizeOf(all, i))}</>}</small></div>
          {star(i)}{menu(i)}
        </li>))}</ul></section>}
      {files.length > 0 && <section><h2>{t("Files")}</h2><ul className="files">{files.slice(0, Math.max(0, shown - folders.length)).map((i) => (
        <li key={i.id} {...p.itemProps(i)}>
          <div className="face"><FilePreview item={i} />{toggle(i)}{menu(i)}</div>
          <div className="cap"><div className="who">{name(i)}<div className="meta"><small>{when(i)}{!p.byArrival && <>, {size(i.size)}</>}</small>{star(i)}</div></div></div>
        </li>))}</ul></section>}
      {sentinel}
    </>;
  }
  const everything = sel.length === rows.length;
  return <>
    <table className="list">
      <thead><tr>
        <th className="c-check"><input type="checkbox" aria-label={t("Select all")} checked={everything} onChange={() => p.setSel(() => (everything ? [] : rows.map((r) => r.id)))} /></th>
        {head("name", t("Name"))}
        {p.showPath && <th className="c-path">{t("Location")}</th>}
        {head("modified", p.inTrash ? t("Deleted") : p.byArrival ? t("Added") : t("Modified"), "c-date")}
        {head("size", t("Size"), "c-size")}
        <th className="c-more"><span className="sr">{t("Actions")}</span></th>
      </tr></thead>
      <tbody>{rows.slice(0, shown).map((i) => (
        <tr key={i.id} {...p.itemProps(i)}>
          <td className="c-check">{toggle(i)}</td>
          <td><div className="n"><KindIcon kind={i.kind} size={20} />{name(i)}{star(i)}</div></td>
          {p.showPath && <td className="c-path">{placeOf(all, i)}</td>}
          <td className="c-date">{when(i)}</td>
          <td className="c-size">{size(sizeOf(all, i))}</td>
          <td className="c-more">{menu(i)}</td>
        </tr>))}</tbody>
    </table>
    {sentinel}
  </>;
}

export const Nothing = ({ title, hint }: { title: string; hint: string }) => (
  <div className="empty"><FolderOpen size={44} strokeWidth={1.3} aria-hidden /><strong>{title}</strong><p>{hint}</p></div>
);
