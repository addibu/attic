import { useEffect, useState } from "react";
import { Upload } from "lucide-react";
import { go } from "./route";
import { create } from "./store";

const sources = {
  drive: { service: "Online drive", how: "On your provider's site, request an archive of your files in .zip format.", convert: "214 online documents will become .odt, .ods and .odp files." },
  server: { service: "Another server", how: "In its file list, select your folders, then Download.", convert: "Files keep their format." },
  disk: { service: "External disk", how: "Compress the folder you want to bring over.", convert: "Files keep their format." },
};
type Source = keyof typeof sources;

export function Import() {
  const [src, setSrc] = useState<Source>("drive");
  const [archive, setArchive] = useState<string | null>(null);
  const [progress, setProgress] = useState<number | null>(null);
  const [folder, setFolder] = useState<string | null>(null);
  const s = sources[src];

  useEffect(() => {
    if (progress === null) return;
    if (progress < 100) {
      const t = setTimeout(() => setProgress(Math.min(100, progress + 4)), 90);
      return () => clearTimeout(t);
    }
    const root = create({ name: `${s.service} import`, kind: "folder", parentId: null });
    create({ name: "Meeting notes.odt", kind: "document", parentId: root.id, size: 48e3 });
    create({ name: "Accounts.ods", kind: "spreadsheet", parentId: root.id, size: 92e3 });
    create({ name: "Holidays.zip", kind: "archive", parentId: root.id, size: 14.2e9 });
    setFolder(root.id);
    setProgress(null);
  }, [progress, s.service]);

  if (folder) return (
    <div className="page import">
      <h2>Import complete</h2>
      <p className="muted">Check that nothing is missing before you delete the originals.</p>
      <div className="row"><button className="btn primary" onClick={() => go("files", folder)}>Open the imported folder</button>
        <button className="btn" onClick={() => { setFolder(null); setArchive(null); }}>Import something else</button></div>
    </div>
  );

  return (
    <div className="page import">
      <p className="muted">Nothing is deleted where your files are now.</p>
      <ol className="steps">
        <li><h2>Where do they come from?</h2>
          <div className="seg" role="group" aria-label="Source">
            {(Object.keys(sources) as Source[]).map((k) =>
              <button key={k} aria-pressed={k === src} disabled={progress !== null} onClick={() => { setSrc(k); setArchive(null); }}>{sources[k].service}</button>)}
          </div></li>
        <li><h2>Request your archive</h2><p>{s.how}</p></li>
        <li><h2>Drop it here</h2>
          {archive ? (
            <div className="report">
              <strong>{archive}</strong>
              <ul><li>1,846 files in 97 folders, 14.2 GB</li><li>{s.convert}</li><li>12 shares will have to be set up again: invitations are not in the archive.</li></ul>
              {progress === null
                ? <div className="row"><button className="btn primary" onClick={() => setProgress(0)}>Import 1,846 files</button><button className="btn" onClick={() => setArchive(null)}>Change archive</button></div>
                : <><progress max={100} value={progress} aria-label="Import" /><p className="muted">{Math.round(progress * 18.46).toLocaleString("en-GB")} files out of 1,846</p></>}
            </div>
          ) : (
            <div className="drop" onDragOver={(e) => e.preventDefault()}
              onDrop={(e) => { e.preventDefault(); e.stopPropagation(); const file = e.dataTransfer.files[0]; if (file) setArchive(file.name); }}>
              <Upload size={18} aria-hidden />
              <label className="btn">Choose an archive<input type="file" accept=".zip,.tgz" hidden onChange={(e) => e.target.files?.[0] && setArchive(e.target.files[0].name)} /></label>
              <button className="linkish" onClick={() => setArchive("sample-archive.zip")}>Try with a sample archive</button>
            </div>
          )}</li>
      </ol>
    </div>
  );
}
