import { t } from "./i18n";
import { useEffect, useMemo, useRef, useState, type HTMLAttributes } from "react";
import { Play } from "lucide-react";
import { FilePreview } from "./FilePreview";
import { monthOf } from "./format";
import { takenAt } from "./listing";
import type { Item } from "./types";

const STEP = 240;

/** Photos and videos from every folder, by the month they were taken. */
export function Photos({ rows, sel, setSel, itemProps, onOpen }: {
  rows: Item[]; sel: string[]; setSel: (f: (s: string[]) => string[]) => void; itemProps: (i: Item) => HTMLAttributes<HTMLElement>; onOpen: (i: Item) => void;
}) {
  const [limit, setLimit] = useState(STEP);
  const end = useRef<HTMLDivElement>(null);
  const shown = Math.max(limit, rows.findIndex((r) => r.id === sel[0]) + 40);
  const more = shown < rows.length;
  useEffect(() => {
    if (!more) return;
    const o = new IntersectionObserver(([e]) => { if (e.isIntersecting) setLimit(shown + STEP); }, { rootMargin: "1200px" });
    o.observe(end.current!);
    return () => o.disconnect();
  }, [more, shown]);
  const months = useMemo(() => {
    const all: [string, Item[]][] = [];
    for (const i of rows.slice(0, shown)) {
      const m = monthOf(takenAt(i));
      if (all.at(-1)?.[0] === m) all.at(-1)![1].push(i); else all.push([m, [i]]);
    }
    return all;
  }, [rows, shown]);
  return <>
    {months.map(([m, list]) => <section key={m}><h2>{m}</h2>
      <ul className="photos">{list.map((i) => (
        <li key={i.id} {...itemProps(i)} title={i.name}>
          <FilePreview item={i} />
          {i.kind === "video" && <Play className="play" size={18} fill="currentColor" aria-hidden />}
          <button className="hit" aria-label={t`Open ${i.name}`} onDoubleClick={(e) => e.stopPropagation()}
            onClick={(e) => { if (e.metaKey || e.ctrlKey || e.shiftKey) return; e.stopPropagation(); if (sel.length) setSel((s) => (s.includes(i.id) ? s.filter((x) => x !== i.id) : [...s, i.id])); else if (e.detail < 2) onOpen(i); }} />
          <input type="checkbox" aria-label={t`Select ${i.name}`} checked={sel.includes(i.id)} onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}
            onChange={() => setSel((s) => (s.includes(i.id) ? s.filter((x) => x !== i.id) : [...s, i.id]))} />
        </li>))}</ul></section>)}
    {more && <div ref={end} className="sentinel" />}
  </>;
}
