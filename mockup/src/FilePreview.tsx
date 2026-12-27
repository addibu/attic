import { texts } from "./texts";
import type { Item } from "./types";
import { KindIcon } from "./ui";

export const Sheet = () => (
  <table className="sheet"><thead><tr><th>Item</th><th>Planned</th><th>Actual</th></tr></thead><tbody>
    {[["Housing", "€820", "€820"], ["Groceries", "€450", "€472"], ["Transport", "€90", "€76"], ["Energy", "€110", "€124"], ["Leisure", "€150", "€131"], ["Savings", "€300", "€300"], ["Total", "€1,920", "€1,923"]]
      .map((r) => <tr key={r[0]}>{r.map((c, k) => <td key={k}>{c}</td>)}</tr>)}
  </tbody></table>
);

export const hasPreview = (i: Item) => (i.kind === "image" && !!i.url) || i.kind === "spreadsheet" || !!texts[i.id];

/** The file's real content, or its icon when there is nothing to show. */
export function FilePreview({ item, size = 56 }: { item: Item; size?: number }) {
  if (item.kind === "image" && item.url) return <img src={item.url} alt="" />;
  if (item.kind === "spreadsheet") return <Sheet />;
  if (texts[item.id]) return <div className="paper">{texts[item.id]}</div>;
  return <KindIcon kind={item.kind} size={size} />;
}
