// Upload queue: three files at a time, folders included. Asks what to do when a name is already taken.
import { t } from "./i18n";
import { useSyncExternalStore } from "react";
import { clash, existingFolder, freeName, landing, type Incoming } from "./incoming";
import { byId } from "./listing";
import { createFolder, currentItems, dropUpload, pendingUploads, refresh, samePending, upload, uploadUrl, type Pending } from "./store";
import type { Item } from "./types";

export interface Sending { id: number; name: string; pct: number; state: "waiting" | "sending" | "interrupted" | "done" | "failed"; error?: string }
interface Job { id: number; file: File; parent: string | null; replace?: string; /** Address of the upload already started. */ url?: string }

let rows: Sending[] = [];
/** Uploads interrupted by closing the page: the file must be chosen again to continue. */
let left: Pending[] = [];
let next = 0;
/** Keeps each file until it has arrived, so that we can try again. */
const jobs = new Map<number, Job>();
const running = new Map<number, AbortController>();
/** Increases with each cancellation: also stops the folders being gone through. */
let round = 0;

const listeners = new Set<() => void>();
const set = (r: Sending[]) => { rows = r; listeners.forEach((l) => l()); };
const patch = (id: number, p: Partial<Sending>) => set(rows.map((r) => (r.id === id ? { ...r, ...p } : r)));
const drop = (id: number) => { jobs.delete(id); set(rows.filter((r) => r.id !== id)); };
export const useUploads = () => useSyncExternalStore((l) => { listeners.add(l); return () => { listeners.delete(l); }; }, () => rows);

addEventListener("beforeunload", (e) => { if (running.size) e.preventDefault(); });

const setLeft = (l: Pending[]) => { left = l; listeners.forEach((f) => f()); };
export const useLeft = () => useSyncExternalStore((l) => { listeners.add(l); return () => { listeners.delete(l); }; }, () => left);
let owner = "";
/** When a session opens: finds the uploads to resume, and forgets those of someone else. */
export async function resumeFor(user: string) {
  if (owner && owner !== user) { cancelUploads(); clearUploads(); }
  owner = user;
  const mine = new Set([...jobs.values()].map((j) => j.url));
  setLeft((await pendingUploads()).filter((p) => !p.active && !mine.has(uploadUrl(p))));
}
/** Returns false if it is not the same file. */
export function resume(p: Pending, file: File): boolean {
  if (!samePending(p, file, p.parentId)) return false;
  setLeft(left.filter((x) => x.id !== p.id));
  enqueue([{ file, parent: p.parentId, url: uploadUrl(p) }]);
  return true;
}
export async function abandon(p: Pending) {
  await dropUpload(uploadUrl(p));
  setLeft(left.filter((x) => x.id !== p.id));
}

async function one(job: Job) {
  const { id, file, parent, replace } = job;
  const stop = new AbortController();
  running.set(id, stop);
  patch(id, { state: "sending", pct: 0, error: undefined });
  try {
    await upload(file, parent, {
      replace, signal: stop.signal, resume: job.url, started: (url) => { job.url = url; },
      progress: (pct) => patch(id, { pct }), waiting: (on) => patch(id, { state: on ? "interrupted" : "sending" }),
    });
    jobs.delete(id);
    patch(id, { state: "done", pct: 100 });
  } catch (e) {
    if (stop.signal.aborted) { drop(id); if (job.url) dropUpload(job.url).catch(() => {}); }
    else patch(id, { state: "failed", error: (e as Error).message });
  }
  running.delete(id);
  pump();
}
function pump() {
  for (const r of rows) {
    if (running.size >= 3) return;
    if (r.state === "waiting") void one(jobs.get(r.id)!);
  }
  if (running.size) return;
  refresh().catch(() => {});
  setTimeout(() => { if (!running.size) set(rows.filter((r) => r.state !== "done")); }, 2500);
}

export const uploading = () => running.size > 0;
export function cancelUploads() {
  round++;
  rows.filter((r) => r.state === "waiting").forEach((r) => jobs.delete(r.id));
  set(rows.filter((r) => r.state !== "waiting"));
  running.forEach((stop) => stop.abort());
}
export function retryUploads() { set(rows.map((r) => (r.state === "failed" ? { ...r, state: "waiting" } : r))); pump(); }
export function clearUploads() {
  rows.forEach((r) => { const url = jobs.get(r.id)?.url; jobs.delete(r.id); if (url) dropUpload(url).catch(() => {}); });
  left = [];
  set([]);
}

function enqueue(added: Omit<Job, "id">[]) {
  if (!added.length) return;
  const fresh = added.map((j): Job => ({ ...j, id: next++ }));
  fresh.forEach((j) => jobs.set(j.id, j));
  set([...rows, ...fresh.map((j): Sending => ({ id: j.id, name: j.file.name, pct: 0, state: "waiting" }))]);
  pump();
}

// ---------- Names already taken ----------
export interface Answer { choice: "replace" | "both" | "skip"; all: boolean }
export interface Question {
  old: Item;
  /** Absent when it is a folder. */
  file?: Pick<File, "size" | "lastModified">;
  where: string;
  /** Name of the new one if both are kept. */
  both: string;
  /** How many others are in the same situation. */
  left: number;
  /** A move rather than an upload. */
  move?: boolean;
  /** `null`: everything is called off. */
  answer: (a: Answer | null) => void;
}
let question: Question | null = null;
export const useQuestion = () => useSyncExternalStore((l) => { listeners.add(l); return () => { listeners.delete(l); }; }, () => question);

/** Asks the question for each one, or only once if the answer applies to all. */
export async function askEach<T>(list: { key: T; old: Item; file?: Question["file"] }[], move = false): Promise<Map<T, Answer["choice"]> | null> {
  const all = currentItems();
  const choices = new Map<T, Answer["choice"]>();
  let last: Answer | null = null;
  for (const [n, { key, old, file }] of list.entries()) {
    if (!last?.all) {
      last = await new Promise<Answer | null>((answer) => {
        question = { old, file, where: byId(all, old.parentId)?.name ?? t("My files"), both: freeName(all, old), left: list.length - n - 1, move, answer };
        listeners.forEach((l) => l());
      });
      question = null;
      listeners.forEach((l) => l());
      if (!last) return null;
    }
    choices.set(key, last.choice);
  }
  return choices;
}

async function add(list: Incoming[], parent: string | null) {
  const mine = round;
  await refresh().catch(() => {});
  const all = currentItems();
  let entries = list.filter((e) => e.file?.name !== ".DS_Store").map((e) => ({ ...e, dirs: e.dirs.map((d) => d.normalize("NFC")) }));
  // A file whose upload had been interrupted resumes without asking anything.
  if (left.length) entries = entries.filter((e) => {
    const at = e.file && landing(all, parent, e.dirs);
    const p = e.file && left.find((x) => samePending(x, e.file!, at ?? null));
    return !(at !== undefined && p && resume(p, e.file!));
  });

  // Ask everything before creating anything: giving up leaves nothing behind.
  const tops = [...new Set(entries.flatMap((e) => e.dirs.slice(0, 1)))];
  const folders = await askEach(tops.flatMap((key) => { const old = existingFolder(all, parent, key); return old ? [{ key, old }] : []; }));
  if (!folders) return;
  entries = entries.filter((e) => folders.get(e.dirs[0]) !== "skip");
  const apart = (e: Incoming) => folders.get(e.dirs[0]) === "both";
  const old = new Map(entries.flatMap((e) => { const o = apart(e) ? undefined : clash(all, parent, e); return o ? [[e, o] as const] : []; }));
  const files = await askEach([...old].map(([key, o]) => ({ key, old: o, file: key.file })));
  if (!files || mine !== round) return;
  entries = entries.filter((e) => files.get(e) !== "skip");

  // Destination folders, found or created only once each.
  const made = new Map<string, Promise<string | null>>([["", Promise.resolve(parent)]]);
  const folder = (dirs: string[], fresh: boolean): Promise<string | null> => {
    const path = dirs.join("/"), name = dirs[dirs.length - 1];
    const known = made.get(path) ?? folder(dirs.slice(0, -1), fresh).then(async (up) =>
      (fresh ? undefined : existingFolder(all, up, name)?.id) ?? (await createFolder(name, up)).id);
    made.set(path, known);
    return known;
  };
  const ready: Omit<Job, "id">[] = [];
  for (const e of entries) {
    const to = await folder(e.dirs, apart(e));
    if (mine !== round) return;
    if (e.file) ready.push({ file: e.file, parent: to, replace: files.get(e) === "replace" ? old.get(e)!.id : undefined });
  }
  enqueue(ready);
}
/** One upload at a time asks its questions; the next ones wait for their turn. */
let turn: Promise<unknown> = Promise.resolve();
const queue = (list: Incoming[], parent: string | null) => {
  const run = turn.then(() => add(list, parent));
  turn = run.catch(() => {});
  return run;
};

/** Replaces the content of a specific file, whatever the name of the one chosen. */
export const sendVersion = (old: Item, file: File) =>
  enqueue([{ file: new File([file], old.name, { lastModified: file.lastModified }), parent: old.owner ? null : old.parentId, replace: old.id }]);

export const send = (files: File[], parent: string | null) => queue(files.map((file) => ({ dirs: [], file })), parent);

/** Files chosen with "Upload a folder". */
export const sendFolder = (files: File[], parent: string | null) =>
  queue(files.map((file) => ({ dirs: file.webkitRelativePath.split("/").slice(0, -1), file })), parent);

async function walk(entry: FileSystemEntry, dirs: string[]): Promise<Incoming[]> {
  if (entry.isFile) return [{ dirs, file: await new Promise<File>((ok, no) => (entry as FileSystemFileEntry).file(ok, no)) }];
  const inside = [...dirs, entry.name];
  const found: Incoming[] = [{ dirs: inside }];
  const reader = (entry as FileSystemDirectoryEntry).createReader();
  for (;;) {
    // The browser returns the contents in batches, up to an empty one.
    const batch = await new Promise<FileSystemEntry[]>((ok, no) => reader.readEntries(ok, no));
    if (!batch.length) return found;
    for (const e of batch) found.push(...await walk(e, inside));
  }
}
/** Files and folders dropped from the desktop. */
export async function sendDrop(data: DataTransfer, parent: string | null) {
  // To be read right away: the browser empties `data` as soon as the event is over.
  const files = [...data.files];
  const entries = [...data.items].map((i) => i.webkitGetAsEntry?.()).filter((e) => !!e);
  if (!entries.some((e) => e.isDirectory)) return send(files, parent);
  const found: Incoming[] = [];
  for (const e of entries) found.push(...await walk(e, []));
  return queue(found, parent);
}
