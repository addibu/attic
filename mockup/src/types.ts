// Model shared with the future Rust server: these types will be the API's.

export type Kind =
  | "folder" | "document" | "spreadsheet" | "presentation"
  | "pdf" | "image" | "video" | "audio" | "archive";

export type Role = "read" | "edit";

export interface Share { personId: string; role: Role }

export interface PublicLink {
  token: string;
  /** ISO date, or null if the link does not expire. */
  expires: string | null;
  password: boolean;
}

export interface Item {
  id: string;
  parentId: string | null;
  name: string;
  kind: Kind;
  /** Bytes. Always 0 for a folder: its size is computed. */
  size: number;
  modified: string;
  ownerId: string;
  starred: boolean;
  trashedAt: string | null;
  shares: Share[];
  link: PublicLink | null;
  /** False until the backup has run. */
  backedUp: boolean;
  /** Local preview of a file added during the session. */
  url?: string;
}

export interface Person { id: string; name: string; email: string }

export type View =
  | "files" | "recents" | "favourites" | "shared" | "trash" | "places" | "import";
