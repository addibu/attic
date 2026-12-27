import { t } from "./i18n";
import { useEffect, useMemo, useRef, useState, type DragEvent, type MouseEvent } from "react";
import {
  ChevronRight, Copy, Download, Eye, CircleUser, FilePlus2, FolderInput, FolderOpen, FolderPlus, FolderUp, History, Info, LayoutGrid, List, ListFilter, LogOut,
  Menu as MenuIcon, Pencil, PenLine, Plus, Puzzle, RotateCcw, Search, Settings, Share2, Star, Trash2, Upload, UserMinus, X,
} from "lucide-react";
import { Activity } from "./Activity";
import { Bell } from "./Bell";
import { ConflictDialog } from "./ConflictDialog";
import type { Look } from "./Appearance";
import { Details } from "./Details";
import { DestroyDialog, MoveDialog, Preview } from "./Dialogs";
import { Editor } from "./Editor";
import { ExtensionFrame } from "./ExtensionFrame";
import { forFiles, loadExtensions, pages, topbar, useExtensions, type Mounted } from "./extensions";
import { FileList, Nothing } from "./FileList";
import { kindLabel, plural } from "./format";
import { writable } from "./FilePreview";
import { live } from "./incoming";
import { NeighborPage, Neighbors } from "./Neighbors";
import { Photos } from "./Photos";
import { go, onShowItem, useRoute } from "./route";
import { Settings as SettingsPage } from "./Settings";
import { ShareDialog } from "./ShareDialog";
import { nav, Sidebar } from "./Sidebar";
import * as store from "./store";
import { SHARED, byId, childrenOf, dropKind, isTrashed, pathOf, rowsFor, type Sort } from "./listing";
import type { Item, Kind, View } from "./types";
import { ExtIcon, Logo, Menu, Modal, NameDialog, type Action } from "./ui";
import { askEach, resumeFor, send, sendDrop, sendFolder, uploading, useQuestion } from "./uploads";
import { UploadTray } from "./UploadTray";
import { VersionsDialog } from "./VersionsDialog";

const empty: Partial<Record<View, [string, string]>> = {
  files: [t("This folder is empty"), t("Drop files here, or use the Add button.")],
  favourites: [t("No favourites yet"), t("Star a file to find it here.")],
  shared: [t("Nothing shared"), t("To share a file or a folder, open its menu and choose Share.")],
  photos: [t("No photos yet"), t("Photos and videos from all your folders show here, by month.")],
  trash: [t("The trash is empty"), t("Deleted items stay here for 30 days.")],
};

type Dialog =
  | { t: "folder" } | { t: "text" } | { t: "edit"; item: Item } | { t: "run"; on: Mounted; files: Item[] } | { t: "rename"; item: Item }
  | { t: "move"; ids: string[]; copy: boolean } | { t: "share"; id: string } | { t: "versions"; id: string } | { t: "destroy"; ids: string[] } | { t: "preview"; item: Item };

const noFilter = { kind: "", days: "" };

export function App({ look, setLook }: { look: Look; setLook: (p: Partial<Look>) => void }) {
  const { items: all, online, user, badges } = store.useAttic();
  const { view, folder: wanted, page } = useRoute();
  const question = useQuestion();
  const extensions = useExtensions();
  const extPages = pages(extensions);
  const extPage = extPages.find((p) => `${p.ext.id}/${p.c.id}` === page);
  const found = byId(all, wanted);
  /** Folder asked for but deleted, perhaps from another device. */
  const gone = !!wanted && (found?.kind !== "folder" || isTrashed(all, found));
  const folder = gone ? null : wanted;

  const [query, setQuery] = useState("");
  const [sel, setSel] = useState<string[]>([]);
  const grid = look.grid;
  const [filter, setFilter] = useState(noFilter);
  const [showFilters, setShowFilters] = useState(false);
  const [sort, setSort] = useState<Sort>({ key: "name", up: true });
  const [panel, setPanel] = useState(false);
  const [drawer, setDrawer] = useState(false);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; actions: Action[] } | null>(null);
  /** Panel opened by an extension's button, in the top bar. */
  const [pop, setPop] = useState<Mounted | null>(null);
  /** Item to select once its folder is open. */
  const pickNext = useRef<string | null>(null);
  const [bell, setBell] = useState(false);
  const [toast, setToast] = useState<{ text: string; undo?: () => void } | null>(null);
  const [dropOver, setDropOver] = useState<string | null>(null);
  const [filesOver, setFilesOver] = useState(false);
  const folderInput = useRef<HTMLInputElement>(null);
  /** Last item clicked a first time. */
  const clicked = useRef<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const dragged = useRef<string[]>([]);

  const say = (text: string, undo?: () => void) => setToast({ text, undo });
  /** Runs an action on the server; the success message only appears once it is done. */
  const run = (action: Promise<unknown>, done?: () => void) => { action.then(done, (e: Error) => say(e.message)); };
  useEffect(() => { if (!toast) return; const t = setTimeout(() => setToast(null), 6000); return () => clearTimeout(t); }, [toast]);
  useEffect(() => { loadExtensions().catch((e: Error) => say(e.message)); }, []);
  useEffect(() => { resumeFor(user).catch(() => {}); }, [user]);
  const keepQuery = useRef(false);
  useEffect(() => {
    setSel(pickNext.current ? [pickNext.current] : []); pickNext.current = null; setDrawer(false); setPop(null); setBell(false); setFilter(noFilter);
    if (!keepQuery.current) setQuery("");
    keepQuery.current = false;
  }, [view, folder, page]);

  const isList = !["settings", "extension", "activity", "neighbor"].includes(view);
  const q = query.trim();
  const rows = useMemo(() => (gone && !query.trim() ? [] : rowsFor(all, { view, folder, query, ...filter, sort })), [all, gone, view, folder, query, filter, sort]);

  const picked = useMemo(() => new Set(sel), [sel]);
  const chosen = rows.filter((r) => picked.has(r.id));
  const ids = chosen.map((c) => c.id);
  const photos = view === "photos" && !q, theirs = view === "shared" && !q;
  const inTrash = view === "trash";

  // ---------- Actions ----------
  const open = (i: Item) => {
    clicked.current = null;
    if (inTrash && i.kind === "folder") setSel([i.id]);
    else if (i.kind === "folder") { setQuery(""); go("files", i.id); }
    else setDialog({ t: "preview", item: i });
  };
  const toTrash = (list: Item[]) => {
    if (!list.every((i) => i.movable)) return say(t("You can’t delete what someone else shares with you."));
    const whose = list[0].owner;
    const ids = list.map((i) => i.id);
    setSel([]);
    run(store.trash(ids), () => say(list.length > 1 ? t`${list.length} items moved to the trash${whose ? t` of ${whose}` : ""}` : t`“${list[0].name}” moved to the trash${whose ? t` of ${whose}` : ""}`, () => run(store.restore(ids))));
  };
  const copyTo = async (what: string[], to: string | null) => {
    setSel([]);
    const made = await store.copy(what, to);
    say(t`Copied to “${byId(all, to)?.name ?? t("My files")}”`, () => run(store.trash(made.map((i) => i.id))));
  };
  const moveTo = async (what: string[], to: string | null) => {
    const kind = dropKind(all, what, to);
    if (kind === "copy") return copyTo(what, to);
    if (!kind) return;
    const moving = what.map((id) => byId(all, id)!).filter((i) => i.parentId !== to);
    const choices = await askEach(moving.flatMap((i) => {
      const old = live(all, to, i.name, i.kind === "folder");
      return old ? [{ key: i.id, old, file: i.kind === "folder" ? undefined : { size: i.size, lastModified: Date.parse(i.modified) } }] : [];
    }), true);
    const before = moving.filter((i) => choices && choices.get(i.id) !== "skip");
    if (!before.length) return;
    const replaced = [...new Set(before.filter((i) => choices!.get(i.id) === "replace").map((i) => live(all, to, i.name, false)!.id))];
    setSel([]);
    await store.move(before.map((i) => i.id), to, replaced);
    say(t`Moved to “${byId(all, to)?.name ?? t("My files")}”`, () => run(store.putBack(before, replaced)));
  };
  const restore = async (list: Item[]) => {
    setSel([]);
    const now = await store.restore(list.map((i) => i.id));
    if (now.length > 1) return say(t`${now.length} items restored`);
    const [was, is] = [list[0], now[0]];
    // Say where to find it when that is not exactly where it was.
    say(t`“${was.name}” restored${is.name !== was.name ? t` as “${is.name}”` : ""}${is.parentId !== was.parentId ? t(" to My files: its folder no longer exists") : ""}`);
  };

  const actionsFor = (list: Item[]): Action[] => {
    const one = list.length === 1 ? list[0] : null;
    const ids = list.map((i) => i.id);
    if (inTrash) return [
      { label: t("Restore"), icon: RotateCcw, run: () => run(restore(list)) },
      { label: t("Delete permanently"), icon: Trash2, danger: true, run: () => setDialog({ t: "destroy", ids }) },
    ];
    const starred = list.every((i) => i.starred);
    const movable = list.every((i) => i.movable);
    return [
      ...(one ? [
        { label: t("Open"), icon: one.kind === "folder" ? FolderOpen : Eye, run: () => open(one) },
        ...(writable(one) && one.role !== "read" ? [{ label: t("Edit text"), icon: PenLine, run: () => setDialog({ t: "edit", item: one }) }] : []),
        ...(one.role === "owner" ? [{ label: t("Share"), icon: Share2, run: () => setDialog({ t: "share", id: one.id }) }] : []),
        ...(movable ? [{ label: t("Rename"), icon: Pencil, run: () => setDialog({ t: "rename", item: one }) }] : []),
      ] : []),
      { label: t("Download"), icon: Download, run: () => store.download(list, say) },
      ...(movable ? [{ label: t("Move"), icon: FolderInput, run: () => setDialog({ t: "move", ids, copy: false }) }] : []),
      { label: t("Copy"), icon: Copy, run: () => setDialog({ t: "move", ids, copy: true }) },
      { label: starred ? t("Remove from favourites") : t("Add to favourites"), icon: Star, run: () => run(store.star(ids, !starred)) },
      ...(one && one.kind !== "folder" && one.role !== "read" ? [{ label: t("Versions"), icon: History, run: () => setDialog({ t: "versions", id: one.id }) }] : []),
      ...(one ? [{ label: t("View details"), icon: Info, run: () => { setSel(ids); setPanel(true); } }] : []),
      ...forFiles(extensions, "actions", list).map((on) => ({ label: on.c.title, icon: Puzzle, run: () => setDialog({ t: "run", on, files: list }) })),
      ...(one?.parentId === SHARED ? [{ label: t("Remove from my shares"), icon: UserMinus, danger: true, run: () => run(store.leave(one), () => say(t`“${one.name}” removed. ${one.owner} can share it with you again.`)) }] : []),
      ...(movable ? [{ label: t("Move to trash"), icon: Trash2, danger: true, run: () => toTrash(list) }] : []),
    ];
  };
  const openMenu = (i: Item, at: { x: number; y: number }) => {
    const group = sel.includes(i.id) ? chosen : [i];
    if (!sel.includes(i.id)) setSel([i.id]);
    setMenu({ at, actions: actionsFor(group) });
  };

  // ---------- Adding files ----------
  const target = view === "files" ? folder : null;
  const readOnly = (id: string | null) => byId(all, id)?.role === "read";
  const locked = readOnly(target);
  const sayLocked = () => say(t("This folder is shared with you as read-only: you can’t add anything to it."));
  /** Shows the place where the files arrive, with no filter or search to hide them. */
  const reveal = () => { setQuery(""); setFilter(noFilter); if (view !== "files" || gone) go("files"); };
  const dropFiles = (e: DragEvent, to: string | null) => run(sendDrop(e.dataTransfer, to));
  const freeFolder = (name: string) => {
    if (childrenOf(all, target).some((i) => !i.trashedAt && i.name === name.normalize("NFC"))) throw new Error(t`“${name}” already exists here.`);
    return store.createFolder(name, target);
  };
  const newText = async (typed: string) => {
    const name = (/\.[a-z0-9]{1,5}$/i.test(typed) ? typed : `${typed}.txt`).normalize("NFC");
    if (childrenOf(all, target).some((i) => !i.trashedAt && i.name === name)) throw new Error(t`“${name}” already exists here.`);
    const item = await store.upload(new File([""], name), target);
    reveal();
    if (writable(item)) setDialog({ t: "edit", item });
  };
  const hasFiles = (e: DragEvent) => e.dataTransfer.types.includes("Files");

  const select = (e: MouseEvent, i: Item) => {
    if (e.detail < 2) clicked.current = i.id;
    // By touch: tapping opens, unless a selection has been started with the checkboxes.
    if (matchMedia("(hover: none)").matches && !inTrash) {
      if (!sel.length) return open(i);
      return setSel((s) => (s.includes(i.id) ? s.filter((x) => x !== i.id) : [...s, i.id]));
    }
    if (e.metaKey || e.ctrlKey) setSel((s) => (s.includes(i.id) ? s.filter((x) => x !== i.id) : [...s, i.id]));
    else if (e.shiftKey && sel.length) {
      const [a, b] = [rows.findIndex((r) => r.id === sel[0]), rows.indexOf(i)].sort((x, y) => x - y);
      const range = rows.slice(a, b + 1).map((r) => r.id);
      setSel([sel[0], ...range.filter((x) => x !== sel[0])]);
    } else setSel([i.id]);
  };
  const dropZone = (id: string | null) => ({
    onDragOver: (e: DragEvent) => { if (hasFiles(e) || dropKind(all, dragged.current, id)) { e.preventDefault(); e.stopPropagation(); setDropOver(id ?? "root"); setFilesOver(false); } },
    onDragLeave: () => setDropOver(null),
    onDrop: (e: DragEvent) => {
      e.preventDefault(); e.stopPropagation(); setDropOver(null); setFilesOver(false);
      if (hasFiles(e)) { if (readOnly(id)) sayLocked(); else dropFiles(e, id); } else run(moveTo(dragged.current, id));
    },
  });
  const trashZone = {
    onDragOver: (e: DragEvent) => { if (!hasFiles(e) && dragged.current.length) { e.preventDefault(); setDropOver("trash"); } },
    onDragLeave: () => setDropOver(null),
    onDrop: (e: DragEvent) => { if (hasFiles(e)) return; e.preventDefault(); setDropOver(null); toTrash(dragged.current.map((id) => byId(all, id)!)); },
  };
  const itemProps = (i: Item) => ({
    "data-id": i.id,
    className: `${picked.has(i.id) ? "on" : ""} ${dropOver === i.id ? "over" : ""}`,
    onClick: (e: MouseEvent) => select(e, i),
    // The second click may land on the screen that the first one has just opened.
    onDoubleClick: () => { if (clicked.current === i.id) open(i); },
    onContextMenu: (e: MouseEvent) => { e.preventDefault(); openMenu(i, { x: e.clientX, y: e.clientY }); },
    draggable: !inTrash,
    onDragStart: (e: DragEvent) => { dragged.current = sel.includes(i.id) ? ids : [i.id]; e.dataTransfer.setData("text/plain", i.name); e.dataTransfer.effectAllowed = "move"; },
    onDragEnd: () => { dragged.current = []; setDropOver(null); },
    ...(i.kind === "folder" && !inTrash ? dropZone(i.id) : {}),
  });
  /** Photos per row, depending on the width. */
  const perRow = () => getComputedStyle(document.querySelector(".photos")!).gridTemplateColumns.split(" ").length;
  // Keyboard shortcuts
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && (pop || bell)) { setPop(null); return setBell(false); }
      if (dialog || menu || question || (e.target as HTMLElement).matches("input:not([type=checkbox]), select, textarea")) return;
      if (e.key === "/") { e.preventDefault(); search.current?.focus(); }
      if (e.key === "Escape") setSel([]);
      if (!isList) return;
      if ((photos ? ["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"] : ["ArrowDown", "ArrowUp"]).includes(e.key) && rows.length) {
        e.preventDefault();
        const at = rows.findIndex((r) => r.id === sel.at(-1));
        const n = Math.max(0, Math.min(rows.length - 1, at < 0 ? 0 : at + (/Down|Right/.test(e.key) ? 1 : -1) * (photos && /Up|Down/.test(e.key) ? perRow() : 1)));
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

  const crumbs = pathOf(all, folder);
  const filtered = Object.values(filter).some(Boolean);
  const none = gone && !q ? [t("This folder is gone"), t("It was deleted, or is no longer shared with you.")] : filtered ? [t("No files match the filters"), t("Widen or clear the filters.")]
    : q ? [t("No files found"), t("Check the spelling or try a shorter word.")] : empty[view];
  const nothing = <Nothing title={none?.[0] ?? ""} hint={none?.[1] ?? ""} />;
  /** Shows an item where it is stored, selected. */
  const reach = (i: Item) => {
    seek.current = true;
    if (isList && rows.some((r) => r.id === i.id)) return setSel([i.id]);
    const [v, f] = i.parentId === SHARED ? (["shared", null] as const) : (["files", i.parentId] as const);
    setQuery(""); setFilter(noFilter);
    if (view === v && folder === f) return setSel([i.id]);
    pickNext.current = i.id;
    go(v, f);
  };
  useEffect(() => onShowItem(reach));
  const seek = useRef(false);
  useEffect(() => { if (seek.current && sel[0]) { seek.current = false; document.querySelector(`[data-id="${sel[0]}"]`)?.scrollIntoView({ block: "center" }); } }, [sel]);
  const accountMenu = (e: MouseEvent) => {
    const b = e.currentTarget.getBoundingClientRect();
    setMenu({ at: { x: b.right - 220, y: b.bottom + 6 }, actions: [
      { label: t("My account"), icon: CircleUser, run: () => go("settings", "account") },
      { label: t("Settings"), icon: Settings, run: () => go("settings") },
      { label: t("Sign out"), icon: LogOut, run: () => { if (uploading()) say(t("An upload is in progress. Wait for it to finish, or cancel it.")); else store.signOut().catch((x: Error) => say(x.message)); } },
    ] });
  };
  const newMenu = (e: MouseEvent) => {
    if (locked) return sayLocked();
    const b = e.currentTarget.getBoundingClientRect();
    setMenu({ at: { x: b.left, y: b.bottom + 6 }, actions: [
      { label: t("New folder"), icon: FolderPlus, run: () => setDialog({ t: "folder" }) },
      { label: t("New text file"), icon: FilePlus2, run: () => setDialog({ t: "text" }) },
      { label: t("Upload files"), icon: Upload, run: () => input.current?.click() },
      { label: t("Upload a folder"), icon: FolderUp, run: () => folderInput.current?.click() },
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
      onDrop={(e) => { if (hasFiles(e)) { e.preventDefault(); setFilesOver(false); if (locked) sayLocked(); else if (isList && !inTrash) { dropFiles(e, target); reveal(); } else say(t("Open “My files” to drop files there.")); } }}>

      <header className="top">
        <button className="icon burger" aria-label={t("Open menu")} onClick={() => setDrawer(true)}><MenuIcon size={22} /></button>
        <a className="brand" href="#/files" onClick={() => setQuery("")}><Logo /></a>
        <label className="search"><Search size={20} aria-hidden /><input ref={search} type="search" placeholder={t("Search")} aria-label={t("Search for a file")} value={query}
          onChange={(e) => { setQuery(e.target.value); setSel([]); if (!isList) { keepQuery.current = true; go("files"); } }} /></label>
        <div className="right">
        {topbar(extensions).length > 0 && <div className="tools">{topbar(extensions).map((on) => (
          <button key={`${on.ext.id}/${on.c.id}`} className="icon" title={on.c.title} aria-expanded={pop?.c === on.c} aria-label={badges[on.ext.id] ? `${on.c.title}, ${badges[on.ext.id]}` : on.c.title} onClick={() => setPop(on)}>
            <ExtIcon ext={on.ext.id} icon={on.c.icon} size={19} />{badges[on.ext.id] > 0 && <b className="badge">{badges[on.ext.id] > 99 ? "99+" : badges[on.ext.id]}</b>}</button>))}</div>}
        <Bell open={bell} setOpen={setBell} onOpen={open} onNeighbor={(id) => go("neighbor", id)} onComment={(i) => { setPanel(true); reach(i); }} />
        <a className="icon" href="#/settings" aria-label={t("Settings")} title={t("Settings")} aria-current={view === "settings" ? "page" : undefined}><Settings size={19} /></a>
        <button className="btn primary add" onClick={newMenu}><Plus size={18} aria-hidden />{t("Add")}</button>
        <button className="avatar" aria-haspopup="menu" aria-label={t`${user}’s account`} title={user ?? undefined} onClick={accountMenu}>{[...(user ?? "")][0]?.toUpperCase()}</button>
        </div>
      </header>

      {drawer && <div className="veil" onClick={() => setDrawer(false)} />}
      <Sidebar view={view} folder={folder} page={page} extPages={extPages} open={drawer} dropOver={dropOver} dropZone={dropZone} trashZone={trashZone}
        onNavigate={() => { setQuery(""); setDrawer(false); }} />

      <main>
        {!online && <p className="offline" role="alert">{t("The server has stopped responding. Your changes won’t be saved until it is back.")}</p>}
        <div className={chosen.length > 0 && isList ? "head busy" : "head"}>
          <h1>{q ? (inTrash ? t("Search in trash") : t("Search results")) : view === "settings" ? t("Settings") : view === "extension" ? extPage?.c.title ?? t("Extension")
            : view === "neighbor" ? "" : view !== "files" ? nav.find((n) => n.view === view)?.label
            : <>{crumbs[0]?.owner ? <a href="#/shared">{t("Shared")}</a> : crumbs.length ? <a href="#/files" {...dropZone(null)}>{t("My files")}</a> : t("My files")}
              {crumbs.map((c, k) => <span key={c.id}><ChevronRight size={18} aria-hidden />{k < crumbs.length - 1 ? <a href={`#/files/${c.id}`} {...dropZone(c.id)}>{c.name}</a> : c.name}</span>)}</>}</h1>
          {/* In the header: above the list, it would shift it between the two clicks of a double-click. */}
          {chosen.length > 0 && isList ? (
              <div className="picking" role="toolbar" aria-label={t("Actions on the selection")}>
                <button className="icon" aria-label={t("Clear selection")} title={t("Clear selection")} onClick={() => setSel([])}><X size={18} /></button>
                <span>{chosen.length}<i>{plural(chosen.length, "item selected", "items selected").replace(/^\d+/, "")}</i></span>
                {actionsFor(chosen).filter((a) => ![t("Open"), t("Copy"), t("Versions")].includes(a.label)).map((a) =>
                  <button key={a.label} className="icon" aria-label={a.label} title={a.label} onClick={a.run}><a.icon size={18} /></button>)}
              </div>
          ) : isList && <>
            {!photos && <>
            <button className="btn quiet" aria-expanded={showFilters || filtered} onClick={() => { setShowFilters(!(showFilters || filtered)); if (filtered) setFilter(noFilter); }}><ListFilter size={16} aria-hidden /><span>{t("Filter")}</span></button>
            <div className="views" role="group" aria-label={t("View")}>
              <button aria-label={t("List")} title={t("List")} aria-pressed={!grid} onClick={() => setLook({ grid: false })}><List size={18} /></button>
              <button aria-label={t("Grid")} title={t("Grid")} aria-pressed={grid} onClick={() => setLook({ grid: true })}><LayoutGrid size={18} /></button></div></>}
            <button className="icon" aria-label={t("Details")} title={t("Details")} aria-pressed={panel} onClick={() => setPanel(!panel)}><Info size={20} /></button></>}
        </div>

        {view === "settings" ? <SettingsPage section={page} look={look} setLook={setLook} say={say} onShare={(i) => setDialog({ t: "share", id: i.id })}
            onOpen={(i) => { if (isTrashed(all, i)) go("trash"); else setDialog({ t: "preview", item: i }); }} />
          : view === "activity" ? <div className="page activity"><Activity onOpen={(i) => { if (isTrashed(all, i)) go("trash"); else open(i); }} /></div>
          : view === "neighbor" ? <NeighborPage key={page} id={page} say={say} />
          : view === "extension" ? (extPage ? <ExtensionFrame key={page} {...extPage} type="page" files={[]} say={say} onClose={() => go("files")} /> : <p className="page">{t("This extension is not turned on.")}</p>) : <>
          {(showFilters || filtered || (inTrash && rows.length > 0)) && (
            <div className="bar">
              {(showFilters || filtered) && <>{chip("kind", t("Type"), (Object.keys(kindLabel) as Kind[]).map((k) => [k, kindLabel[k]]))}
              {chip("days", t("Modified"), [["1", t("Since yesterday")], ["7", t("Last 7 days")], ["30", t("Last 30 days")], ["365", t("Last year")]])}</>}
              {filtered && <button className="linkish" onClick={() => setFilter(noFilter)}>{t("Clear filters")}</button>}
              {inTrash && rows.length > 0 && <span className="muted">{t("Permanently deleted after 30 days.")}</span>}
              {inTrash && rows.length > 0 && !q && !filtered && <button className="linkish push" onClick={() => setDialog({ t: "destroy", ids: rows.map((r) => r.id) })}>{t("Empty trash")}</button>}
            </div>
          )}
          <div className={filesOver ? "content receiving" : "content"} onClick={(e) => { if (e.target === e.currentTarget) setSel([]); }}>
            {photos && rows.length > 0 ? <Photos rows={rows} sel={sel} setSel={setSel} itemProps={itemProps} onOpen={open} /> : rows.length === 0 ? (!theirs && nothing) : (
              <FileList key={`${view}/${folder}/${q}`} all={all} rows={rows} grid={grid} inTrash={inTrash} showPath={!!q || view !== "files"} sel={sel} setSel={setSel}
                byArrival={view === "recents" && !q} sort={view === "recents" && !q ? undefined : sort} setSort={setSort} itemProps={itemProps} onOpen={open} onMenu={openMenu} />
            )}
            {theirs && <Neighbors say={say} empty={rows.length === 0 && nothing} />}
          </div></>}
      </main>
      {isList && !inTrash && !chosen.length && <button className="fab" aria-label={t("New")} onClick={newMenu}><Plus size={26} /></button>}

      {pop && <div className="pop-veil" onMouseDown={() => setPop(null)}><div className="pop" role="dialog" aria-label={pop.c.title} onMouseDown={(e) => e.stopPropagation()}>
        <ExtensionFrame {...pop} type="topbar" files={[]} say={say} onClose={() => setPop(null)} /></div></div>}
      {panel && isList && <Details say={say} onTag={(t) => { setSel([]); setQuery(`#${t}`); if (inTrash) { keepQuery.current = true; go("files"); } }} onShare={(i) => setDialog({ t: "share", id: i.id })} onVersions={(i) => setDialog({ t: "versions", id: i.id })} item={chosen.length === 1 ? chosen[0] : byId(all, folder)} onClose={() => setPanel(false)} onStar={(i) => run(store.star([i.id], !i.starred))} />}

      <input ref={input} type="file" multiple hidden onChange={(e) => { run(send([...(e.target.files ?? [])], target)); e.target.value = ""; reveal(); }} />
      <input ref={folderInput} type="file" hidden {...{ webkitdirectory: "" }} onChange={(e) => { run(sendFolder([...(e.target.files ?? [])], target)); e.target.value = ""; reveal(); }} />
      <UploadTray />
      {toast && <div className="toast" role="status">{toast.text}{toast.undo && <button onClick={() => { toast.undo!(); setToast(null); }}>{t("Cancel")}</button>}</div>}
      {menu && <Menu {...menu} onClose={() => setMenu(null)} />}

      {question && <ConflictDialog key={question.old.id} q={question} />}
      {dialog?.t === "run" && <Modal title={dialog.on.c.title} onClose={() => setDialog(null)} wide><div className="stage"><ExtensionFrame {...dialog.on} type="action" files={dialog.files} say={say} onClose={() => setDialog(null)} /></div></Modal>}
      {dialog?.t === "folder" && <NameDialog title={t("New folder")} initial={t("Untitled")} action={t("Create")} onClose={() => setDialog(null)}
        onSubmit={async (name) => { await freeFolder(name); say(t`Folder “${name}” created`); reveal(); }} />}
      {dialog?.t === "text" && <NameDialog title={t("New text file")} initial={t("Untitled.txt")} action={t("Create")} onClose={() => setDialog((d) => (d?.t === "text" ? null : d))} onSubmit={newText} />}
      {dialog?.t === "edit" && <Editor key={dialog.item.id} item={dialog.item} onClose={() => setDialog(null)} />}
      {dialog?.t === "rename" && <NameDialog title={t("Rename")} initial={dialog.item.name} action={t("Rename")} onClose={() => setDialog(null)}
        onSubmit={(name) => store.rename(dialog.item.id, name.normalize("NFC"))} />}
      {dialog?.t === "move" && <MoveDialog ids={dialog.ids} copy={dialog.copy} onClose={() => setDialog(null)} onMove={(to, copy) => { run(copy ? copyTo(dialog.ids, to) : moveTo(dialog.ids, to)); setDialog(null); }} />}
      {dialog?.t === "share" && byId(all, dialog.id) && <ShareDialog item={byId(all, dialog.id)!} say={say} onClose={() => setDialog(null)} onPeople={() => { setDialog(null); location.hash = "/settings/people"; }} />}
      {dialog?.t === "versions" && byId(all, dialog.id) && <VersionsDialog item={byId(all, dialog.id)!} say={say} onClose={() => setDialog(null)} />}
      {dialog?.t === "destroy" && <DestroyDialog count={dialog.ids.length} onClose={() => setDialog(null)} onConfirm={() => { setDialog(null); setSel([]); run(store.destroy(dialog.ids), () => say(t("Permanently deleted"))); }} />}
      {dialog?.t === "preview" && <Preview key="p" say={say} item={dialog.item} siblings={rows.filter((r) => r.kind !== "folder")} onEdit={() => setDialog({ t: "edit", item: dialog.item })} onGo={(item) => setDialog({ t: "preview", item })} onClose={() => setDialog(null)} onDownload={() => store.download([dialog.item], say)} />}
    </div>
  );
}
