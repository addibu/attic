export type Kind =
  | "folder" | "document" | "spreadsheet" | "presentation"
  | "pdf" | "image" | "video" | "audio" | "archive";

export interface Item {
  id: string;
  parentId: string | null;
  name: string;
  kind: Kind;
  /** Bytes. Always 0 for a folder: its size is computed. */
  size: number;
  modified: string;
  /** Arrival in Attic. */
  added: string;
  starred: boolean;
  trashedAt: string | null;
  /** What the signed-in person can do with it. */
  role: "owner" | "edit" | "read";
  /** Can be renamed, moved and put in the trash. */
  movable: boolean;
  /** Owner's name when it is someone else. */
  owner: string | null;
  /** It has been shared, with an account or through a link. */
  shared: boolean;
  /** Number of previous versions. */
  versions: number;
  /** Changes with each new content; `null` for a folder. */
  content: string | null;
  /** Extension that keeps its content somewhere other than Attic. */
  remote: string | null;
  tags: string[];
  /** Comments written on it. */
  comments: number;
  /** Date taken, in the camera's time: to be read as universal time. */
  taken?: number;
  /** Address of the content. */
  url: string;
  /** To be added to the address, for a file from another Attic. */
  query?: string;
}

export type View = "files" | "recents" | "photos" | "activity" | "neighbor" | "favourites" | "shared" | "trash" | "settings" | "extension";
