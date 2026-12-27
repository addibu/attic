import { useEffect, useMemo, useRef, useState, type DragEvent, type MouseEvent } from "react";
import {
  ArrowDown, ArrowUp, Check, ChevronRight, Clock, Download, Eye, FolderInput, FolderOpen, FolderPlus, HardDrive, Home, Import as ImportIcon, Info,
  LayoutGrid, List, ListFilter, Menu as MenuIcon, MoreVertical, Pencil, Plus, RotateCcw, Search, Settings, Star, Trash2, Upload, UserPlus, Users, X,
  type LucideIcon,
} from "lucide-react";
import { AppearanceDialog, useLook } from "./Appearance";
import { Details } from "./Details";
import { DestroyDialog, MoveDialog, Preview, ShareDialog } from "./Dialogs";
import { date, kindLabel, plural, size } from "./format";
import { FilePreview } from "./FilePreview";
import { Import } from "./Import";
import { Places } from "./Places";
import { go, useRoute } from "./route";
import { DISK_TOTAL, ME, people } from "./seed";
import * as store from "./store";
import { Tree } from "./Tree";
import type { Item, Kind, View } from "./types";
import { KindIcon, Menu, NameDialog, type Action } from "./ui";

const nav: { view: View; label: string; icon: LucideIcon }[] = [
  { view: "files", label: "My files", icon: Home },
  { view: "recents", label: "Recent", icon: Clock },
  { view: "favourites", label: "Favourites", icon: Star },
  { view: "shared", label: "Shared", icon: Users },
  { view: "trash", label: "Trash", icon: Trash2 },
];
const empty: Partial<Record<View, [string, string]>> = {
  files: ["This folder is empty", "Drop files here, or use the Add button."],
  favourites: ["No favourites yet", "Star a file to find it here."],
  shared: ["Nothing is shared", "Files you share, or that others share with you, appear here."],
  trash: ["The trash is empty", "Deleted items stay here for 30 days."],
};

type Dialog =
  | { t: "folder" } | { t: "look" } | { t: "rename"; item: Item } | { t: "share"; id: string }
  | { t: "move"; ids: string[] } | { t: "destroy"; ids: string[] } | { t: "preview"; item: Item };
type SortKey = "name" | "modified" | "size";
interface Sending { id: number; name: string; pct: number }

const noFilter = { kind: "", person: "", days: "" };

export function App() {
  const all = store.useItems();
  const { view, folder: wanted } = useRoute();
  const found = store.byId(all, wanted);
  const folder = found?.kind === "folder" ? found.id : null;

  const [query, setQuery] = useState("");
  const [sel, setSel] = useState<string[]>([]);
  const [look, setLook] = useLook();
  const grid = look.grid;
  const [filter, setFilter] = useState(noFilter);
  const [showFilters, setShowFilters] = useState(false);
  const [sort, setSort] = useState<{ key: SortKey; up: boolean }>({ key: "name", up: true });
  const [panel, setPanel] = useState(false);
  const [drawer, setDrawer] = useState(false);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; actions: Action[] } | null>(null);
  const [toast, setToast] = useState<{ text: string; undo?: () => void } | null>(null);
  const [sending, setSending] = useState<Sending[]>([]);
  const [dropOver, setDropOver] = useState<string | null>(null);
  const [filesOver, setFilesOver] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const dragged = useRef<string[]>([]);

  const say = (text: string, undo?: () => void) => setToast({ text, undo });
  useEffect(() => { if (!toast) return; const t = setTimeout(() => setToast(null), 6000); return () => clearTimeout(t); }, [toast]);
  const keepQuery = useRef(false);
  useEffect(() => {
    setSel([]); setDrawer(false); setFilter(noFilter);
    if (!keepQuery.current) setQuery("");
    keepQuery.current = false;
  }, [view, folder]);

  const isList = view !== "places" && view !== "import";
  const q = query.trim().toLocaleLowerCase("en");
  const rows = useMemo(() => {
    const live = (i: Item) => !store.isTrashed(all, i);
    let r: Item[];
    if (q) r = all.filter((i) => live(i) && i.name.toLocaleLowerCase("en").includes(q));
    else if (view === "trash") r = all.filter((i) => i.trashedAt);
    else if (view === "favourites") r = all.filter((i) => i.starred && live(i));
    else if (view === "shared") r = all.filter((i) => live(i) && (i.shares.length || i.link || i.ownerId !== ME));
    else if (view === "recents") r = all.filter((i) => i.kind !== "folder" && live(i));
    else r = all.filter((i) => i.parentId === folder && live(i));
    if (filter.kind) r = r.filter((i) => i.kind === filter.kind);
    if (filter.person) r = r.filter((i) => i.ownerId === filter.person || i.shares.some((x) => x.personId === filter.person));
    if (filter.days) r = r.filter((i) => Date.now() - Date.parse(i.modified) < Number(filter.days) * 864e5);
    if (view === "recents" && !q) return r.sort((a, b) => b.modified.localeCompare(a.modified)).slice(0, 15);
    const dir = sort.up ? 1 : -1;
    return r.sort((a, b) =>
      Number(b.kind === "folder") - Number(a.kind === "folder") ||
      dir * (sort.key === "size" ? store.sizeOf(all, a) - store.sizeOf(all, b)
        : sort.key === "modified" ? a.modified.localeCompare(b.modified)
        : a.name.localeCompare(b.name, "en", { numeric: true })));
  }, [all, q, view, folder, sort, filter]);

  const chosen = rows.filter((r) => sel.includes(r.id));
  const ids = chosen.map((c) => c.id);
  const inTrash = view === "trash" && !q;
  const used = all.reduce((n, i) => n + i.size, 0);

  // ---------- Actions ----------
  const open = (i: Item) => {
    if (inTrash) setSel([i.id]);
    else if (i.kind === "folder") { setQuery(""); go("files", i.id); }
    else setDialog({ t: "preview", item: i });
  };
  const download = (list: Item[]) => {
    if (list.length === 1 && list[0].url) {
      const a = document.createElement("a"); a.href = list[0].url; a.download = list[0].name; a.click();
    } else say("Mock-up: this sample file has no content to download.");
  };
  const toTrash = (list: Item[]) => {
    const t = list.map((i) => i.id);
    store.trash(t); setSel([]);
    say(list.length > 1 ? `${list.length} items moved to trash` : `“${list[0].name}” moved to trash`, () => store.restore(t));
  };
  const moveTo = (what: string[], to: string | null) => {
    if (!store.canMove(all, what, to)) return;
    const before = what.map((id) => [id, store.byId(all, id)!.parentId] as const);
    store.move(what, to); setSel([]);
    say(`Moved to “${store.byId(all, to)?.name ?? "My files"}”`, () => before.forEach(([id, p]) => store.move([id], p)));
  };
  const restore = (list: Item[]) => { store.restore(list.map((i) => i.id)); setSel([]); say(list.length > 1 ? `${list.length} items restored` : `“${list[0].name}” restored`); };

  const actionsFor = (list: Item[]): Action[] => {
    const one = list.length === 1 ? list[0] : null;
    const t = list.map((i) => i.id);
    if (inTrash) return [
      { label: "Restore", icon: RotateCcw, run: () => restore(list) },
      { label: "Delete forever", icon: Trash2, danger: true, run: () => setDialog({ t: "destroy", ids: t }) },
    ];
    const starred = list.every((i) => i.starred);
    return [
      ...(one ? [
        { label: "Open", icon: one.kind === "folder" ? FolderOpen : Eye, run: () => open(one) },
        { label: "Share", icon: UserPlus, run: () => setDialog({ t: "share", id: one.id }) },
        { label: "Rename", icon: Pencil, run: () => setDialog({ t: "rename", item: one }) },
      ] : []),
      { label: "Download", icon: Download, run: () => download(list) },
      { label: "Move", icon: FolderInput, run: () => setDialog({ t: "move", ids: t }) },
      { label: starred ? "Remove from favourites" : "Add to favourites", icon: Star, run: () => store.star(t, !starred) },
      ...(one ? [{ label: "View details", icon: Info, run: () => { setSel(t); setPanel(true); } }] : []),
      { label: "Move to trash", icon: Trash2, danger: true, run: () => toTrash(list) },
    ];
  };
  const openMenu = (e: MouseEvent, i: Item) => {
    e.preventDefault(); e.stopPropagation();
    const group = sel.includes(i.id) ? chosen : [i];
    if (!sel.includes(i.id)) setSel([i.id]);
    setMenu({ at: { x: e.clientX, y: e.clientY }, actions: actionsFor(group) });
  };

  // ---------- Adding files (simulated upload) ----------
  const target = view === "files" ? folder : null;
  const send = (files: File[], to: string | null) => files.forEach((file) => {
    const id = Math.random();
    setSending((s) => [...s, { id, name: file.name, pct: 0 }]);
    let pct = 0;
    const timer = setInterval(() => {
      pct = Math.min(100, pct + 8 + Math.random() * 14);
      setSending((s) => s.map((x) => (x.id === id ? { ...x, pct } : x)));
      if (pct < 100) return;
      clearInterval(timer);
      store.create({ name: file.name, kind: store.kindOf(file.name), size: file.size, parentId: to, url: URL.createObjectURL(file) });
      setTimeout(() => setSending((s) => s.filter((x) => x.id !== id)), 2500);
    }, 120);
  });
  const hasFiles = (e: DragEvent) => e.dataTransfer.types.includes("Files");

  const select = (e: MouseEvent, i: Item) => {
    if (e.metaKey || e.ctrlKey) setSel((s) => (s.includes(i.id) ? s.filter((x) => x !== i.id) : [...s, i.id]));
    else if (e.shiftKey && sel.length) {
      const [a, b] = [rows.findIndex((r) => r.id === sel[0]), rows.indexOf(i)].sort((x, y) => x - y);
      const range = rows.slice(a, b + 1).map((r) => r.id);
      setSel([sel[0], ...range.filter((x) => x !== sel[0])]);
    } else setSel([i.id]);
  };
  const dropZone = (id: string | null) => ({
    onDragOver: (e: DragEvent) => { if (hasFiles(e) || store.canMove(all, dragged.current, id)) { e.preventDefault(); e.stopPropagation(); setDropOver(id ?? "root"); setFilesOver(false); } },
    onDragLeave: () => setDropOver(null),
    onDrop: (e: DragEvent) => {
      e.preventDefault(); e.stopPropagation(); setDropOver(null); setFilesOver(false);
      if (hasFiles(e)) send([...e.dataTransfer.files], id); else moveTo(dragged.current, id);
    },
  });
  const itemProps = (i: Item) => ({
    "data-id": i.id,
    className: `${sel.includes(i.id) ? "on" : ""} ${dropOver === i.id ? "over" : ""}`,
    onClick: (e: MouseEvent) => select(e, i),
    onDoubleClick: () => open(i),
    onContextMenu: (e: MouseEvent) => openMenu(e, i),
    draggable: !inTrash,
    onDragStart: (e: DragEvent) => { dragged.current = sel.includes(i.id) ? ids : [i.id]; e.dataTransfer.setData("text/plain", i.name); e.dataTransfer.effectAllowed = "move"; },
    onDragEnd: () => { dragged.current = []; setDropOver(null); },
    ...(i.kind === "folder" && !inTrash ? dropZone(i.id) : {}),
  });
  const toggle = (i: Item) => (
    <input type="checkbox" aria-label={`Select ${i.name}`} checked={sel.includes(i.id)} onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}
      onChange={() => setSel((s) => (s.includes(i.id) ? s.filter((x) => x !== i.id) : [...s, i.id]))} />
  );
  const nameButton = (i: Item) => (
    <button className="name" onClick={(e) => { if (e.metaKey || e.ctrlKey || e.shiftKey) return; e.stopPropagation(); open(i); }} onDoubleClick={(e) => e.stopPropagation()}>{i.name}</button>
  );
  const marks = (i: Item) => i.starred && <span className="marks">
    {i.starred && <Star size={14} className="mark star" fill="currentColor" aria-label="Favourite" />}
  </span>;
  const access = (i: Item) => {
    const others = [...new Set([i.ownerId, ...i.shares.map((x) => x.personId)])].filter((p) => p !== ME).map((p) => people.find((x) => x.id === p)!.name.split(" ")[0]);
    return [...others, ...(i.link ? ["Public link"] : [])].join(", ");
  };
  const more = (i: Item) => <button className="icon more" aria-label={`Actions for ${i.name}`} onClick={(e) => {
    const r = e.currentTarget.getBoundingClientRect();
    openMenu({ ...e, clientX: r.left, clientY: r.bottom, preventDefault() {}, stopPropagation: () => e.stopPropagation() } as MouseEvent, i);
  }}><MoreVertical size={18} /></button>;

  // Keyboard shortcuts
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (dialog || menu || (e.target as HTMLElement).matches("input:not([type=checkbox]), select, textarea")) return;
      if (e.key === "/") { e.preventDefault(); search.current?.focus(); }
      if (e.key === "Escape") setSel([]);
      if (!isList) return;
      if ((e.key === "ArrowDown" || e.key === "ArrowUp") && rows.length) {
        e.preventDefault();
        const at = rows.findIndex((r) => r.id === sel.at(-1));
        const n = Math.max(0, Math.min(rows.length - 1, at < 0 ? 0 : at + (e.key === "ArrowDown" ? 1 : -1)));
        setSel([rows[n].id]);
        document.querySelector(`[data-id="${rows[n].id}"]`)?.scrollIntoView({ block: "nearest" });
      }
      if (e.key === "Enter" && chosen.length === 1 && !(e.target as HTMLElement).closest("button, a")) open(chosen[0]);
      if ((e.metaKey || e.ctrlKey) && e.key === "a") { e.preventDefault(); setSel(rows.map((r) => r.id)); }
      if ((e.key === "Delete" || e.key === "Backspace") && chosen.length) { if (inTrash) setDialog({ t: "destroy", ids }); else toTrash(chosen); }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  });

  const head = (key: SortKey, label: string, cls = "") => (
    <th className={cls} aria-sort={sort.key === key ? (sort.up ? "ascending" : "descending") : "none"}>
      {view === "recents" && !q ? label
        : <button onClick={() => setSort((s) => ({ key, up: s.key === key ? !s.up : key === "name" }))}>{label}{sort.key === key && (sort.up ? <ArrowUp size={14} /> : <ArrowDown size={14} />)}</button>}
    </th>
  );
  const crumbs = store.pathOf(all, folder);
  const filtered = Object.values(filter).some(Boolean);
  const none = filtered ? ["No file matches the filters", "Widen or clear the filters."]
    : q ? ["No file found", "Check the spelling or try a shorter word."] : empty[view];
  const folders = rows.filter((r) => r.kind === "folder"), files = rows.filter((r) => r.kind !== "folder");
  const waiting = all.filter((i) => i.kind !== "folder" && !i.backedUp && !store.isTrashed(all, i)).length;
  const newMenu = (e: MouseEvent) => {
    const b = e.currentTarget.getBoundingClientRect();
    setMenu({ at: { x: b.left, y: b.bottom + 6 }, actions: [
      { label: "New folder", icon: FolderPlus, run: () => setDialog({ t: "folder" }) },
      { label: "Upload files", icon: Upload, run: () => input.current?.click() },
      { label: "Bring files from another service", icon: ImportIcon, run: () => go("import") },
    ] });
  };
  const chip = (key: keyof typeof filter, label: string, options: [string, string][]) => (
    <select className="chip" aria-label={label} data-on={!!filter[key]} value={filter[key]} onChange={(e) => { setFilter({ ...filter, [key]: e.target.value }); setSel([]); }}>
      <option value="">{label}</option>{options.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
    </select>
  );


  return (
    <div className={`app ${panel && isList ? "with-panel" : ""}`}
      onDragOver={(e) => { if (hasFiles(e)) { e.preventDefault(); if (isList && !inTrash) setFilesOver(true); } }}
      onDragLeave={(e) => { if (!e.relatedTarget) setFilesOver(false); }}
      onDrop={(e) => { if (hasFiles(e)) { e.preventDefault(); setFilesOver(false); if (isList && !inTrash) send([...e.dataTransfer.files], target); } }}>

      {drawer && <div className="veil" onClick={() => setDrawer(false)} />}
      <nav className={drawer ? "side open" : "side"} aria-label="Navigation" onClick={(e) => { if ((e.target as HTMLElement).closest("a")) { setQuery(""); setDrawer(false); } }}>
        <a className="brand" href="#/files"><svg viewBox="0 0 24 24" width="30" height="30" aria-hidden><path d="M12 2.500 22.500 11v9a1.500 1.500 0 0 1-1.500 1.500H3A1.500 1.500 0 0 1 1.500 20v-9z" /><path className="door" d="M8 13h8v8.500H8z" /></svg>Attic</a>
        <a href="#/files" aria-current={view === "files" && !folder ? "page" : undefined} className={dropOver === "root" ? "over" : ""} {...dropZone(null)}><Home size={18} aria-hidden />My files</a>
        <Tree all={all} current={folder} over={dropOver} zone={dropZone} />
        <div className="gap" />
        {nav.slice(1).map((n) => <a key={n.view} href={`#/${n.view}`} aria-current={view === n.view ? "page" : undefined}><n.icon size={18} aria-hidden />{n.label}</a>)}
        <div className="gap" />
        <a className="health" href="#/places" aria-current={view === "places" ? "page" : undefined}>
          <strong><HardDrive size={16} aria-hidden />Living-room mini PC</strong>
          <progress max={DISK_TOTAL} value={used} aria-label="Space used" />
          <span>{size(DISK_TOTAL - used)} free</span>
          <span>{waiting ? `${plural(waiting, "file")} to copy tonight` : "Backup up to date"}</span>
        </a>
      </nav>

      <header className="top">
        <button className="icon burger" aria-label="Open the menu" onClick={() => setDrawer(true)}><MenuIcon size={22} /></button>
        <label className="search"><Search size={20} aria-hidden /><input ref={search} type="search" placeholder="Search" aria-label="Search for a file" value={query}
          onChange={(e) => { setQuery(e.target.value); setSel([]); if (!isList) { keepQuery.current = true; go("files"); } }} /></label>
        <button className="icon" aria-label="Appearance" title="Appearance" onClick={() => setDialog({ t: "look" })}><Settings size={19} /></button>
        <button className="btn primary add" onClick={newMenu}><Plus size={18} aria-hidden />Add</button>
      </header>

      <main>
        <div className="head">
          <h1>{q ? "Search results" : view === "places" ? "Devices and storage" : view === "import" ? "Bring my files over"
            : view !== "files" ? nav.find((n) => n.view === view)?.label
            : <>{crumbs.length ? <a href="#/files" {...dropZone(null)}>My files</a> : "My files"}
              {crumbs.map((c, k) => <span key={c.id}><ChevronRight size={18} aria-hidden />{k < crumbs.length - 1 ? <a href={`#/files/${c.id}`} {...dropZone(c.id)}>{c.name}</a> : c.name}</span>)}</>}</h1>
          {isList && <>
            <button className="btn quiet" aria-expanded={showFilters || filtered} onClick={() => { setShowFilters(!(showFilters || filtered)); if (filtered) setFilter(noFilter); }}><ListFilter size={16} aria-hidden /><span>Filter</span></button>
            <div className="views" role="group" aria-label="View">
              <button aria-label="List" title="List" aria-pressed={!grid} onClick={() => setLook({ grid: false })}><List size={18} /></button>
              <button aria-label="Grid" title="Grid" aria-pressed={grid} onClick={() => setLook({ grid: true })}><LayoutGrid size={18} /></button></div>
            <button className="icon" aria-label="Details" title="Details" aria-pressed={panel} onClick={() => setPanel(!panel)}><Info size={20} /></button></>}
        </div>

        {view === "places" ? <Places /> : view === "import" ? <Import /> : <>
          {chosen.length > 0 ? (
            <div className="bar picking" role="toolbar" aria-label="Actions on the selection">
              <button className="icon" aria-label="Clear the selection" title="Clear the selection" onClick={() => setSel([])}><X size={18} /></button>
              <span>{plural(chosen.length, "selected", "selected")}</span>
              {actionsFor(chosen).filter((a) => a.label !== "View details" && a.label !== "Open").map((a) =>
                <button key={a.label} className="icon" aria-label={a.label} title={a.label} onClick={a.run}><a.icon size={18} /></button>)}
            </div>
          ) : (showFilters || filtered || (inTrash && rows.length > 0)) && (
            <div className="bar">
              {(showFilters || filtered) && <>{chip("kind", "Type", (Object.keys(kindLabel) as Kind[]).map((k) => [k, kindLabel[k]]))}
              {chip("person", "People", people.filter((p) => p.id !== ME).map((p) => [p.id, p.name]))}
              {chip("days", "Modified", [["1", "Since yesterday"], ["7", "Last 7 days"], ["30", "Last 30 days"], ["365", "Last year"]])}</>}
              {filtered && <button className="linkish" onClick={() => setFilter(noFilter)}>Clear the filters</button>}
              {inTrash && rows.length > 0 && <button className="linkish push" onClick={() => setDialog({ t: "destroy", ids: rows.map((r) => r.id) })}>Empty the trash</button>}
            </div>
          )}
          <div className={filesOver ? "content receiving" : "content"} onClick={(e) => { if (e.target === e.currentTarget) setSel([]); }}>
            {rows.length === 0 ? <div className="empty"><FolderOpen size={44} strokeWidth={1.3} aria-hidden /><strong>{none?.[0]}</strong><p>{none?.[1]}</p></div>
              : grid ? <>
                {folders.length > 0 && <section><h2>Folders</h2><ul className="folders">{folders.map((i) => (
                  <li key={i.id} {...itemProps(i)}><KindIcon kind="folder" size={34} /><div className="who">{nameButton(i)}<small>{plural(store.descendants(all, i.id).filter((d) => d.kind !== "folder").length, "file")}, {size(store.sizeOf(all, i))}</small></div>{marks(i)}{more(i)}</li>))}</ul></section>}
                {files.length > 0 && <section><h2>Files</h2><ul className="files">{files.map((i) => (
                  <li key={i.id} {...itemProps(i)}><div className="face"><FilePreview item={i} />{toggle(i)}</div>
                    <div className="cap"><div className="who">{nameButton(i)}<small>{date(inTrash ? i.trashedAt! : i.modified)}, {size(i.size)}</small></div>{marks(i)}{more(i)}</div></li>))}</ul></section>}
              </>
              : <table className="list"><thead><tr><th className="c-check"><input type="checkbox" aria-label="Select all" checked={chosen.length === rows.length} onChange={(e) => setSel(e.target.checked ? rows.map((r) => r.id) : [])} /></th>
                {head("name", "Name")}{(q || view !== "files") && <th className="c-path">Location</th>}<th className="c-people">Shared with</th>{head("modified", inTrash ? "Deleted" : "Modified", "c-date")}<th className="c-copy">Backup</th>{head("size", "Size", "c-size")}<th className="c-more"><span className="sr">Actions</span></th></tr></thead>
                <tbody>{rows.map((i) => (
                  <tr key={i.id} {...itemProps(i)}>
                    <td className="c-check">{toggle(i)}</td>
                    <td><div className="n"><KindIcon kind={i.kind} size={20} />{nameButton(i)}{marks(i)}</div></td>
                    {(q || view !== "files") && <td className="c-path">{store.pathOf(all, i.parentId).map((p) => p.name).join(" / ") || "My files"}</td>}
                    <td className="c-people">{access(i)}</td>
                    <td className="c-date">{date(inTrash ? i.trashedAt! : i.modified)}</td>
                    <td className="c-copy">{store.isBackedUp(all, i) ? "Up to date" : "Tonight"}</td>
                    <td className="c-size">{size(store.sizeOf(all, i))}</td>
                    <td className="c-more">{more(i)}</td>
                  </tr>))}</tbody></table>}
          </div></>}
      </main>
      <button className="fab" aria-label="New" onClick={newMenu}><Plus size={26} /></button>

      {panel && isList && <Details item={chosen.length === 1 ? chosen[0] : store.byId(all, folder)} onClose={() => setPanel(false)} onShare={(id) => setDialog({ t: "share", id })} />}

      <input ref={input} type="file" multiple hidden onChange={(e) => { send([...(e.target.files ?? [])], target); e.target.value = ""; if (!isList || inTrash) go("files"); }} />
      {sending.length > 0 && <div className="tray" role="status"><strong>{sending.every((s) => s.pct >= 100) ? "Upload complete" : `Uploading ${plural(sending.length, "file")}`}</strong>
        <ul>{sending.map((s) => <li key={s.id}><span>{s.name}</span>{s.pct >= 100 ? <Check size={16} /> : <progress max={100} value={s.pct} />}</li>)}</ul></div>}
      {toast && <div className="toast" role="status">{toast.text}{toast.undo && <button onClick={() => { toast.undo!(); setToast(null); }}>Undo</button>}</div>}
      {menu && <Menu {...menu} onClose={() => setMenu(null)} />}

      {dialog?.t === "look" && <AppearanceDialog look={look} set={setLook} onClose={() => setDialog(null)} />}
      {dialog?.t === "folder" && <NameDialog title="New folder" initial="Untitled" action="Create" onClose={() => setDialog(null)}
        onSubmit={(name) => { store.create({ name, kind: "folder", parentId: target }); setDialog(null); say(`Folder “${name}” created`); if (view !== "files") go("files"); }} />}
      {dialog?.t === "rename" && <NameDialog title="Rename" initial={dialog.item.name} action="Rename" onClose={() => setDialog(null)}
        onSubmit={(name) => { store.rename(dialog.item.id, name); setDialog(null); }} />}
      {dialog?.t === "share" && <ShareDialog id={dialog.id} onClose={() => setDialog(null)} toast={say} />}
      {dialog?.t === "move" && <MoveDialog ids={dialog.ids} onClose={() => setDialog(null)} onMove={(to) => { moveTo(dialog.ids, to); setDialog(null); }} />}
      {dialog?.t === "destroy" && <DestroyDialog count={dialog.ids.length} onClose={() => setDialog(null)} onConfirm={() => { store.destroy(dialog.ids); setDialog(null); setSel([]); say("Deleted forever"); }} />}
      {dialog?.t === "preview" && <Preview key="p" item={dialog.item} siblings={rows.filter((r) => r.kind !== "folder")} onGo={(item) => setDialog({ t: "preview", item })} onClose={() => setDialog(null)} onDownload={() => download([dialog.item])} />}
    </div>
  );
}
