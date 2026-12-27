// Loaded by both the page and the background task. A background task has no DOMParser, so the XML is read by hand.
const entities = { lt: "<", gt: ">", quot: '"', apos: "'", amp: "&" };
const clean = (t = "") => t.replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, "$1").replace(/&(?:#(x?)([\da-f]+)|(\w+));/gi, (all, hex, n, name) => (n ? String.fromCodePoint(parseInt(n, hex ? 16 : 10)) : entities[name] ?? all))
  .replace(/<[^>]*>/g, "").trim();
const inside = (xml, tag) => clean(new RegExp(`<${tag}\\b[^>]*>([\\s\\S]*?)</${tag}>`, "i").exec(xml)?.[1]);

function parse(xml) {
  return [...xml.matchAll(/<(item|entry)\b[\s\S]*?<\/\1>/gi)].slice(0, 50).map(([x]) => {
    const links = [...x.matchAll(/<link\b([^>]*)>/gi)].map((m) => m[1]).filter((a) => /href=/.test(a));
    const link = inside(x, "link") || clean(/href=["']([^"']*)/.exec(links.find((a) => !/rel=/.test(a) || /rel=["']alternate/.test(a)) ?? "")?.[1]);
    const date = Date.parse(inside(x, "pubDate") || inside(x, "published") || inside(x, "updated") || inside(x, "dc:date"));
    return { id: inside(x, "guid") || inside(x, "id") || link, title: inside(x, "title") || link, link, date: Number.isNaN(date) ? 0 : date };
  }).filter((a) => a.id);
}
/** Reads every feed again and counts what is unread. */
async function refresh() {
  for (const feed of await attic.connections.list()) {
    try {
      const r = await attic.connections.fetch(feed.id);
      if (!r.ok) throw new Error(`The site answers ${r.status}.`);
      await attic.storage.set(`feed:${feed.id}`, { articles: parse(await r.text()) });
    } catch (e) {
      // A site that is down must not erase what we already had.
      const old = await attic.storage.get(`feed:${feed.id}`);
      await attic.storage.set(`feed:${feed.id}`, { articles: old?.articles ?? [], error: e.message });
    }
  }
  await count();
}
async function count() {
  const read = new Set(await attic.storage.get("read"));
  const all = (await attic.storage.list("feed:")).flatMap((f) => f.value.articles);
  await attic.ui.badge(all.filter((a) => !read.has(a.id)).length);
}
if (attic.background) attic.background(refresh);
