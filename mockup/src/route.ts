import { useSyncExternalStore } from "react";
import type { View } from "./types";

const views: View[] = ["files", "recents", "favourites", "shared", "trash", "places", "import"];
const read = () => location.hash;
export const go = (view: View, folder?: string | null) => { location.hash = `/${view}${folder ? `/${folder}` : ""}`; };

export function useRoute(): { view: View; folder: string | null } {
  const h = useSyncExternalStore((l) => { addEventListener("hashchange", l); return () => removeEventListener("hashchange", l); }, read);
  const [, v, folder] = h.split("/");
  const view = views.find((x) => x === v) ?? "files";
  return { view, folder: view === "files" && folder ? folder : null };
}
