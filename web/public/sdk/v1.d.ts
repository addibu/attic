// SPDX-License-Identifier: MIT (text: extensions/LICENSE)
/** Attic extension SDK, version 1. */
interface AtticFile {
  id: string;
  /** null: at the root. */
  parentId: string | null;
  name: string;
  kind: "folder" | "document" | "spreadsheet" | "presentation" | "pdf" | "image" | "video" | "audio" | "archive";
  /** Bytes; 0 for a folder. */
  size: number;
  /** ISO date. */
  modified: string;
  starred: boolean;
  /** The owner's name when someone else shares this file; otherwise null. */
  owner: string | null;
  /** False for a read-only share. */
  editable: boolean;
  tags: string[];
}
interface AtticTheme { dark: boolean; colors: Record<"text" | "muted" | "border" | "background" | "surface" | "accent" | "on-accent", string> }
interface AtticContext {
  /** What opened the extension. */
  type: "action" | "viewer" | "page" | "topbar" | "widget" | "public";
  /** The contribution's `id` in the manifest. */
  contribution: string;
  /** The language the person chose in Attic. */
  language: "fr" | "en";
  /** Files the person selected: readable even without the files:read permission. */
  files: AtticFile[];
  /** Public pages only: what `publicPages.create` or `update` received. */
  data?: any;
  theme: AtticTheme;
}
type AtticContent = Blob | string | ArrayBuffer | Uint8Array;

interface AtticStorage {
  /** null if the key does not exist. */
  get(key: string): Promise<any>;
  /** Any JSON value, up to 1 MB; 50 MB in total. */
  set(key: string, value: unknown): Promise<void>;
  remove(key: string): Promise<void>;
  /** Every entry whose key starts with this. */
  list(prefix?: string): Promise<{ key: string; value: any }[]>;
}
interface AtticSpace { id: string; name: string; /** Created by the signed-in person. */ mine: boolean; members: { id: string; name: string }[] }
interface AtticEntry { key: string; value: any; version: number; /** The last person to write it. */ author: string | null }
/** Requires "spaces". */
interface AtticSpaces {
  create(name: string): Promise<AtticSpace>;
  list(): Promise<AtticSpace[]>;
  rename(space: string, name: string): Promise<void>;
  delete(space: string): Promise<void>;
  leave(space: string): Promise<void>;
  get(space: string, key: string): Promise<AtticEntry | null>;
  entries(space: string, prefix?: string): Promise<AtticEntry[]>;
  /** Returns the new version. With `ifVersion`, refused if someone else has written in the meantime (0: only if the key is free). */
  set(space: string, key: string, value: unknown, ifVersion?: number): Promise<number>;
  remove(space: string, key: string, ifVersion?: number): Promise<number>;
}
interface AtticConnection { id: string; kind: string; name: string; url: string }
interface AtticResponse { status: number; ok: boolean; headers: Record<string, string>; text(): Promise<string>; json(): Promise<any>; bytes(): Promise<Uint8Array> }
/** Requires "connections". */
interface AtticConnections {
  list(): Promise<AtticConnection[]>;
  remove(id: string): Promise<void>;
  /** Call made by the server, to the connection's address followed by `path`. 10 MB and 20 seconds at most. */
  fetch(id: string, options?: { path?: string; method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE"; headers?: Record<string, string>; body?: AtticContent | null }): Promise<AtticResponse>;
}
interface AtticPublicPage { token: string; page: string; created: number; expires: number | null; answers: number }
/** Requires "public". */
interface AtticPublicPages<P> {
  /** `page`: an id from contributes.public. `data`: shown to every visitor, 1 MB at most. Without `days`, open until `remove`. */
  create(page: { page: string; data?: unknown; days?: number }): Promise<P>;
  list(): Promise<P[]>;
  update(token: string, data: unknown): Promise<void>;
  /** Closes the page and deletes its answers. */
  remove(token: string): Promise<void>;
  /** `after`: only answers received after this one. Their content comes from a stranger: do not trust it. */
  answers(token: string, after?: number): Promise<{ id: number; value: any; created: number }[]>;
  removeAnswer(token: string, id: number): Promise<void>;
}
interface AtticEndpoint { token: string; /** `/api/points/…/` */ path: string; data: any }
/** Requires "endpoints" and a background task, which provides the responses. */
interface AtticEndpoints<E> {
  /** `data` is passed back on every call, for example to know what the address is for. */
  create(data?: unknown): Promise<E>;
  list(): Promise<E[]>;
  remove(token: string): Promise<void>;
}
interface AtticFiles {
  /** Every file and folder outside the trash. Requires files:read. */
  list(): Promise<AtticFile[]>;
  /** A file's content. Requires files:read, except for a file from the context. */
  readText(id: string): Promise<string>;
  readBytes(id: string): Promise<Uint8Array>;
  /** The following methods require files:write. */
  create(name: string, content: AtticContent, parentId?: string | null): Promise<AtticFile>;
  /** Replaces the content. The old one stays in the version history. */
  write(id: string, content: AtticContent): Promise<AtticFile>;
  createFolder(name: string, parentId?: string | null): Promise<AtticFile>;
  rename(id: string, name: string): Promise<void>;
  move(ids: string[], parentId: string | null): Promise<void>;
  /** Moves to the trash: the person can always restore. */
  trash(ids: string[]): Promise<void>;
  tag(ids: string[], change: { add?: string[]; remove?: string[] }): Promise<void>;
}

/** In a page. */
interface Attic {
  context(): Promise<AtticContext>;
  files: AtticFiles & { read(id: string): Promise<Blob> };
  storage: AtticStorage;
  /** `invite` opens a window where the person chooses the members. */
  spaces: AtticSpaces & { invite(space: string): Promise<void> };
  connections: Omit<AtticConnections, "fetch"> & {
    /** Asks the person for an address. `kind`: an id from `connections` in the manifest. null if they cancel. */
    add(kind: string): Promise<AtticConnection | null>;
    fetch(...a: Parameters<AtticConnections["fetch"]>): Promise<AtticResponse & { blob(): Promise<Blob> }>;
  };
  publicPages: AtticPublicPages<AtticPublicPage & { /** Address to send. */ url: string }>;
  endpoints: AtticEndpoints<AtticEndpoint & { /** Full address. */ url: string }>;
  /** On a public page, this is the only method available besides `context`. */
  visitor: { /** 64 KB at most. */ answer(value: unknown): Promise<void> };
  /** On the setup page only. */
  setup: {
    /** Setup is finished: closes the window and lets the background task start. */
    done(): Promise<void>;
  };
  ui: {
    toast(message: string): Promise<void>;
    /** Number shown on the extension's buttons; 0 clears it. */
    badge(count: number): Promise<void>;
    openFolder(id: string | null): Promise<void>;
    /** Opens the folder that holds this file or folder, and selects it. */
    showFile(id: string): Promise<void>;
    /** Offers to open this site in a new tab. */
    openLink(url: string): Promise<void>;
    /** Closes the window of an action, a viewer, a top bar button or the setup page. */
    close(): Promise<void>;
  };
  /** "files": the list has changed (requires files:read). "spaces": a space has changed. "theme": the appearance has changed. */
  on(event: "files" | "spaces", callback: () => void): void;
  on(event: "theme", callback: (theme: AtticTheme) => void): void;
  /** Absent from a page: lets the same file work on both sides. */
  background?: undefined;
}

/** In a background task, `attic` has this type. Files are limited to 20 MB there. */
interface AtticBackground {
  background(handler: (event: AtticEvent) => unknown): void;
  files: AtticFiles;
  storage: AtticStorage;
  spaces: AtticSpaces;
  connections: AtticConnections;
  publicPages: AtticPublicPages<AtticPublicPage>;
  endpoints: AtticEndpoints<AtticEndpoint>;
  ui: { badge(count: number): Promise<void> };
}
type AtticEvent =
  | { type: "schedule" }
  /** Files that arrived or changed, up to 100 at a time. */
  | { type: "files"; files: AtticFile[] }
  /** Other software is calling an address. Return `{ status?, headers?, body? }`, or nothing for a 204 response. */
  | { type: "request"; token: string; data: any; method: string; path: string; query: string; headers: Record<string, string>; text(): Promise<string>; json(): Promise<any>; bytes(): Promise<Uint8Array> };
declare const attic: Attic;
