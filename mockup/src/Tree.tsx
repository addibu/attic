import { useEffect, useState, type HTMLAttributes } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { isTrashed, pathOf } from "./store";
import type { Item } from "./types";
import { KindIcon } from "./ui";

/** The folder tree; unfolds the path to the open folder by itself. */
export function Tree({ all, current, over, zone }: {
  all: Item[]; current: string | null; over: string | null; zone: (id: string) => HTMLAttributes<HTMLElement>;
}) {
  const [open, setOpen] = useState<Set<string>>(new Set());
  useEffect(() => {
    setOpen((o) => new Set([...o, ...pathOf(all, current).slice(0, -1).map((p) => p.id)]));
  }, [current]); // eslint-disable-line react-hooks/exhaustive-deps
  const level = (parent: string | null, depth: number) =>
    all.filter((i) => i.parentId === parent && i.kind === "folder" && !isTrashed(all, i))
      .sort((a, b) => a.name.localeCompare(b.name, "en"))
      .map((i) => {
        const has = all.some((c) => c.parentId === i.id && c.kind === "folder" && !isTrashed(all, c));
        const isOpen = open.has(i.id);
        return (
          <li key={i.id}>
            <div className={`branch ${current === i.id ? "here" : ""} ${over === i.id ? "over" : ""}`} style={{ paddingLeft: 8 + depth * 16 }} {...zone(i.id)}>
              {has ? <button aria-label={`${isOpen ? "Collapse" : "Expand"} ${i.name}`} aria-expanded={isOpen}
                onClick={() => setOpen((o) => { const n = new Set(o); if (!n.delete(i.id)) n.add(i.id); return n; })}>
                {isOpen ? <ChevronDown size={14} /> : <ChevronRight size={14} />}</button> : <span className="leaf" />}
              <a href={`#/files/${i.id}`} aria-current={current === i.id ? "page" : undefined}><KindIcon kind="folder" size={16} /><span>{i.name}</span></a>
            </div>
            {has && isOpen && <ul>{level(i.id, depth + 1)}</ul>}
          </li>
        );
      });
  return <ul>{level(null, 1)}</ul>;
}
