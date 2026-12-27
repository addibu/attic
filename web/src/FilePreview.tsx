import { t } from "./i18n";
import { useEffect, useRef, useState } from "react";
import { cells } from "./format";
import { fileUrl, thumbUrl } from "./store";
import type { Item } from "./types";
import { KindIcon } from "./ui";

/** Files written as text: they open in the editor. */
export const writable = (i: Item) => /\.(txt|md|csv|log|json|xml|ya?ml|toml|ini|srt|tex|html?|css|jsx?|tsx?|rs|py|sh)$/i.test(i.name) && i.kind !== "folder" && !i.remote && i.size <= 2e6;
const isText = (i: Item) => i.size > 0 && /\.(txt|md|csv|log|json|xml|ya?ml|toml|ini|srt|tex|html?|css|jsx?|tsx?|rs|py|sh)$/i.test(i.name);

function Text({ item, bytes }: { item: Item; bytes: number }) {
  const [text, setText] = useState("");
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const stop = new AbortController();
    // Only reads the file when it comes close to the screen.
    const seen = new IntersectionObserver(([e]) => {
      if (!e.isIntersecting) return;
      seen.disconnect();
      fetch(fileUrl(item), { headers: { Range: `bytes=0-${bytes - 1}` }, signal: stop.signal })
        .then((r) => (r.ok ? r.text() : "")).then(setText, () => {});
    });
    seen.observe(box.current!);
    return () => { seen.disconnect(); stop.abort(); };
  }, [item.id, item.content, bytes]); // eslint-disable-line react-hooks/exhaustive-deps
  const large = bytes > 10_000, partial = item.size > bytes;
  const rest = large && partial && t("\n\n[The rest is not shown: download the file to read it all.]");
  if (/\.csv$/i.test(item.name)) {
    // Partly read, the text stops in the middle of a line: that line is left out.
    const [head, ...rows] = cells(partial ? text.slice(0, text.lastIndexOf("\n") + 1) : text, large ? 1000 : 16);
    const line = (r: string[]) => (large ? r : r.slice(0, 4));
    // A column of numbers is aligned right; the first value decides.
    const side = (k: number) => (/^\s*[-+]?[\d\s\u00a0\u202f.,]*\d\s*[%€$£]?\s*$/.test(rows.find((r) => r[k]?.trim())?.[k] ?? "") ? "num" : undefined);
    return <div ref={box} className={large ? "paper table" : "paper table small"}>{head && <table className="sheet">
      <thead><tr>{line(head).map((c, k) => <th key={k} className={side(k)}>{c}</th>)}</tr></thead>
      <tbody>{rows.map((r, n) => <tr key={n}>{line(r).map((c, k) => <td key={k} className={side(k)}>{c}</td>)}</tr>)}</tbody></table>}{rest}</div>;
  }
  // A short first line followed by a blank one is a title.
  const title = /^(?:#{1,6} )?([^\n]{1,80})\r?\n\s*\n/.exec(/\.(txt|md)$/i.test(item.name) ? text : "");
  return <div ref={box} className="paper">{title && <strong>{title[1]}</strong>}{title ? text.slice(title[0].length) : text}{rest}</div>;
}

/** Nothing to show: the type's icon, on a background of its colour. */
const Blank = ({ item }: { item: Item }) => <span className={`blank k-${item.kind}`}><KindIcon kind={item.kind} size={52} /></span>;

/** Small preview of the content, or the type's icon when there is nothing to show. */
export function FilePreview({ item }: { item: Item }) {
  // The server's thumbnail, or else the original (SVG, AVIF, HEIC on Safari), or else the icon.
  const url = fileUrl(item);
  const sources = /\.svg$/i.test(item.name) ? [url] : [thumbUrl(item), url];
  const [failed, setFailed] = useState(0);
  if (item.kind === "image" && failed < sources.length) return <img src={sources[failed]} alt="" loading="lazy" draggable={false} onError={() => setFailed(failed + 1)} />;
  if (isText(item)) return <Text item={item} bytes={2000} />;
  return <Blank item={item} />;
}

/** The file at full size, in the preview window. */
export function FileView({ item }: { item: Item }) {
  const [broken, setBroken] = useState(false);
  const url = fileUrl(item), fail = () => setBroken(true);
  if (!broken) {
    if (item.kind === "image") return <img src={url} alt={item.name} onError={fail} />;
    if (item.kind === "video") return <video src={url} controls onError={fail} />;
    if (item.kind === "audio") return <audio src={url} controls onError={fail} />;
    if (item.kind === "pdf") return <iframe src={url} title={item.name} />;
    if (isText(item)) return <Text item={item} bytes={200_000} />;
  }
  return <div className="no-preview"><KindIcon kind={item.kind} size={64} /><p>{t("No preview for this type of file. Download it to open it.")}</p></div>;
}
