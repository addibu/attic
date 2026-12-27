import { plural, size } from "./format";
import { DISK_TOTAL } from "./seed";
import { isTrashed, useItems } from "./store";
import { usage } from "./usage";

export function Places() {
  const all = useItems();
  const u = usage(all);
  const used = u.reduce((n, g) => n + g.size, 0);
  const pending = all.filter((i) => i.kind !== "folder" && !i.backedUp && !isTrashed(all, i));
  const trashed = all.filter((i) => isTrashed(all, i)).reduce((n, i) => n + i.size, 0);
  return (
    <div className="page">
      <h2>Devices</h2>
      <table className="plain">
        <thead><tr><th>Name</th><th>Place</th><th>Contents</th><th>Status</th></tr></thead>
        <tbody>
          <tr><td>Living-room mini PC</td><td>Rennes</td><td>All files</td><td>Online</td></tr>
          <tr><td>Disk at Claire’s</td><td>Nantes</td><td>Encrypted copy, unreadable without your key</td>
            <td>{pending.length ? <strong>{plural(pending.length, "file")} to copy tonight</strong> : "Up to date"}</td></tr>
          <tr><td>Laptop</td><td>With you</td><td>Home, Paperwork</td><td>Seen 12 min ago</td></tr>
        </tbody>
      </table>
      {pending.length > 0 && <>
        <h2>Not copied yet</h2>
        <table className="plain"><tbody>{pending.map((i) => <tr key={i.id}><td>{i.name}</td><td className="num">{size(i.size)}</td></tr>)}</tbody></table>
      </>}
      <h2>Space on the mini PC</h2>
      <table className="plain">
        <tbody>
          {u.map((g) => <tr key={g.id}><td>{g.label}</td><td className="num">{size(g.size)}</td></tr>)}
          <tr className="total"><td>Used, including {size(trashed)} in the trash</td><td className="num">{size(used)}</td></tr>
          <tr><td>Free</td><td className="num">{size(DISK_TOTAL - used)}</td></tr>
        </tbody>
      </table>
    </div>
  );
}
