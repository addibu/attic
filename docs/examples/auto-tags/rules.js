// Loaded by both the page and the background task: the rules apply the same way everywhere.
const plain = (t) => t.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** Gives each file the tags of the rules whose word is in its name. Returns the number of files changed. */
async function apply(files) {
  const rules = (await attic.storage.get("rules")) ?? [];
  let count = 0;
  for (const f of files) {
    if (f.kind === "folder" || !f.editable) continue;
    const add = rules.filter((r) => plain(f.name).includes(plain(r.word)) && !f.tags.includes(r.tag)).map((r) => r.tag);
    if (!add.length) continue;
    await attic.files.tag([f.id], { add });
    count++;
  }
  return count;
}

// `attic.background` only exists in the background task.
if (attic.background) attic.background((event) => apply(event.files));
