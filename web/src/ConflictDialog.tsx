import { t } from "./i18n";
import { useState } from "react";
import { date, size } from "./format";
import type { Question } from "./uploads";
import { Modal } from "./ui";

/** A file or folder with the same name already exists: what should happen to the new one? */
export function ConflictDialog({ q }: { q: Question }) {
  const [all, setAll] = useState(false);
  const folder = !q.file;
  const onlyBoth = folder && q.move;
  const same = q.file && q.file.size === q.old.size && Math.abs(q.file.lastModified - Date.parse(q.old.modified)) < 2000;
  return (
    <Modal title={folder ? t("This folder already exists") : t("This file already exists")} onClose={() => q.answer(null)}>
      <p><strong>{q.old.name}</strong>{t` is already in “${q.where}”.${same && t(" The two look identical.")}`}</p>
      {q.file && <table className="plain"><tbody>
        <tr><td>{t("Already there")}</td><td>{date(q.old.modified)}</td><td className="num">{size(q.old.size)}</td></tr>
        <tr><td>{t("New")}</td><td>{date(new Date(q.file.lastModified).toISOString())}</td><td className="num">{size(q.file.size)}</td></tr>
      </tbody></table>}
      <p className="muted">{t`${onlyBoth ? "" : folder ? t("Merging adds the content to the existing folder. ") : q.move ? t("Replacing moves the old one to the trash. ") : t("Replacing keeps the old one in the file’s history. ")}Keeping both names the new one “${q.both}”.`}</p>
      {q.left > 0 && <label className="check"><input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} />{t`Do the same for ${q.left > 1 ? folder ? t`the ${q.left} other folders already there` : t`the ${q.left} other files already there` : folder ? t("the other folder already there") : t("the other file already there")}`}</label>}
      <footer className="wrap">
        <button className="btn" onClick={() => q.answer({ choice: "skip", all })}>{q.move ? t("Don’t move") : t("Don’t upload")}</button>
        <button className={onlyBoth ? "btn primary" : "btn"} onClick={() => q.answer({ choice: "both", all })}>{t("Keep both")}</button>
        {!onlyBoth && <button className="btn primary" onClick={() => q.answer({ choice: "replace", all })}>{folder ? t("Merge") : t("Replace")}</button>}
      </footer>
    </Modal>
  );
}
