import { useSyncExternalStore } from "react";
import type { Item, View } from "./types";

const views: View[] = ["files", "recents", "photos", "activity", "neighbor", "favourites", "shared", "trash", "settings", "extension"];
const read = () => location.hash;
export const go = (view: View, folder?: string | null) => { location.hash = `/${view}${folder ? `/${folder}` : ""}`; };

let reach: ((i: Item) => void) | null = null;
/** The main screen registers here to show an item where it is stored. */
export function onShowItem(f: (i: Item) => void) { reach = f; return () => { if (reach === f) reach = null; }; }
export const showItem = (i: Item) => reach?.(i);

/** `page`: open extension, or part of the settings. */
export function useRoute(): { view: View; folder: string | null; page: string } {
  const h = useSyncExternalStore((l) => { addEventListener("hashchange", l); return () => removeEventListener("hashchange", l); }, read);
  const [, v, folder, page] = h.split("/");
  const view = views.find((x) => x === v) ?? "files";
  return { view, folder: view === "files" && folder ? folder : null, page: view === "extension" ? `${folder}/${page}` : view === "settings" || view === "neighbor" ? folder ?? "" : "" };
}

export type Door = "link" | "invitation" | "page";
/** Pages open without an account: a public link, an invitation or an extension's page. The token follows the "#", so the browser does not send it when requesting the page. */
export function useDoor(): { kind: Door; token: string } | null {
  const h = useSyncExternalStore((l) => { addEventListener("hashchange", l); return () => removeEventListener("hashchange", l); }, read);
  const [, kind, token] = h.split("/");
  return (kind === "link" || kind === "invitation" || kind === "page") && token ? { kind, token } : null;
}
export const doorUrl = (kind: Door, token: string) => `${location.origin}${location.pathname}#/${kind}/${token}`;
