import assert from "node:assert/strict";
import { test } from "node:test";
import { SHARED, placeOf, byId, countIn, dropKind, isTrashed, pathOf, rowsFor, sizeOf } from "../src/listing.ts";
import { biggest, share, soonErased, usage } from "../src/usage.ts";
import { deviceName } from "../src/format.ts";
import type { Item } from "../src/types.ts";

const item = (id: string, parentId: string | null, p: Partial<Item> = {}): Item => ({
  id, parentId, name: id, kind: "folder", size: 0, modified: "2026-01-01T00:00:00.000Z", added: "2026-01-01T00:00:00.000Z", role: "owner" as const, movable: true, owner: null, shared: false, versions: 0, content: null, tags: [], url: "", starred: false, trashedAt: null, ...p,
});
const file = (id: string, parentId: string | null, size: number, p: Partial<Item> = {}) => item(id, parentId, { kind: "document", size, ...p });
const all = [
  item("a", null), item("b", "a"), file("f1", "b", 10), file("f2", "a", 5, { trashedAt: "2026-01-02T00:00:00.000Z" }),
  item("old", null, { trashedAt: "2026-01-02T00:00:00.000Z" }), file("f3", "old", 7), file("café 2", null, 1), file("café 10", null, 2),
];
const want = { view: "files", folder: null, query: "", kind: "", days: "", sort: { key: "name", up: true } } as const;
const ids = (rows: Item[]) => rows.map((r) => r.id);

test("a folder's size leaves out the trash", () => {
  assert.equal(sizeOf(all, byId(all, "a")!), 10);
  assert.equal(countIn(all, "a"), 1);
  assert.equal(sizeOf(all, byId(all, "old")!), 7);
});
test("the contents of a deleted folder are deleted too", () => {
  assert.equal(isTrashed(all, byId(all, "f3")!), true);
  assert.equal(isTrashed(all, byId(all, "f1")!), false);
});
test("a folder goes neither into itself nor into its contents", () => {
  assert.equal(dropKind(all, ["a"], "b"), null);
  assert.equal(dropKind(all, ["a"], "a"), null);
  assert.equal(dropKind(all, ["b"], "a"), null, "already there");
  assert.equal(dropKind(all, ["b"], null), "move");
});
test("full path", () => assert.deepEqual(ids(pathOf(all, "f1")), ["a", "b", "f1"]));
test("folders first, then natural number order", () => {
  assert.deepEqual(ids(rowsFor(all, want)), ["a", "café 2", "café 10"]);
  assert.deepEqual(ids(rowsFor(all, { ...want, sort: { key: "name", up: false } })), ["a", "café 10", "café 2"]);
});
test("search ignores capitals, how accents are encoded, and the trash", () => {
  assert.deepEqual(ids(rowsFor(all, { ...want, query: "CAFÉ 1".normalize("NFD") })), ["café 10"]);
  assert.deepEqual(ids(rowsFor(all, { ...want, query: "f1" })), ["f1"]);
});
test("search works without accents", () => {
  assert.deepEqual(ids(rowsFor(all, { ...want, query: "cafe 1" })), ["café 10"]);
});
test("the trash shows what was put there, not the contents of folders", () => {
  assert.deepEqual(ids(rowsFor(all, { ...want, view: "trash" })), ["old", "f2"]);
});
test("recent: by arrival date, not by file date", () => {
  const list = [file("fresh", null, 1, { modified: "2010-01-01T00:00:00.000Z", added: "2026-02-01T00:00:00.000Z" }), file("old", null, 1)];
  assert.deepEqual(ids(rowsFor(list, { ...want, view: "recents" })), ["fresh", "old"]);
});
test("searching in the trash stays there", () => {
  assert.deepEqual(ids(rowsFor(all, { ...want, view: "trash", query: "f" })), ["f2"]);
});

test("shared: apart from my files, copied from one space to another", () => {
  const lou = { owner: "Lou", role: "edit" as const, movable: true };
  const list = [file("mine", null, 1), file("d", SHARED, 0, { ...lou, kind: "folder", movable: false }), file("inside", "d", 5, lou),
    file("readonly", SHARED, 0, { ...lou, kind: "folder", role: "read", movable: false }), file("given", null, 1, { shared: true }), file("thrown", "d", 1, { ...lou, trashedAt: "2026-01-01T00:00:00.000Z" })];
  assert.deepEqual(ids(rowsFor(list, { ...want, folder: null })), ["given", "mine"]);
  assert.deepEqual(ids(rowsFor(list, { ...want, view: "shared" })), ["d", "readonly", "given"]);
  assert.deepEqual(ids(rowsFor(list, { ...want, view: "trash" })), [], "Lou's trash is not mine");
  assert.equal(sizeOf(list, list[1]), 5);
  assert.equal(placeOf(list, list[2]), "Shared / d");
  assert.equal(dropKind(list, ["mine"], "d"), "copy");
  assert.equal(dropKind(list, ["d"], null), "copy");
  assert.equal(dropKind(list, ["inside"], null), "copy");
  assert.equal(dropKind(list, ["mine"], "readonly"), null, "read only");
});

test("space used: trash and versions apart, nothing of other people's", () => {
  const mb = [file("film", null, 60, { kind: "video" }), file("photo", null, 30, { kind: "image" }), file("d", null, 0, { kind: "folder", trashedAt: "2026-01-01T00:00:00.000Z" }),
    file("inside", "d", 9, { kind: "image" }), file("Lou's", SHARED, 500, { owner: "Lou" })];
  const parts = usage(mb, 1);
  assert.deepEqual(Object.fromEntries(parts.map((p) => [p.id, p.size])), { video: 60, archive: 0, image: 30, document: 0, versions: 1, trash: 9 });
  assert.equal(share(60, 100), "60%");
  assert.equal(share(1, 1000), "less than 1%");
  assert.deepEqual(ids(biggest(mb, 2)), ["film", "photo"]);
  assert.deepEqual(ids(soonErased(mb, Date.parse("2026-01-20"))), []);
  assert.deepEqual(ids(soonErased(mb, Date.parse("2026-01-26"))), ["d"]);
});

test("device names", () => {
  const mac = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko)";
  assert.equal(deviceName(`${mac} Chrome/140.0 Safari/537.36`), "Chrome on Mac");
  assert.equal(deviceName(`${mac} Chrome/140.0 Safari/537.36 Edg/140.0`), "Edge on Mac");
  assert.equal(deviceName("Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 Version/19.0 Mobile Safari/604.1"), "Safari on iPhone");
  assert.equal(deviceName(null), "Unknown device");
});
test("search finds tags too", () => {
  const tagged = [file("photo", null, 1, { tags: ["Café 2026"] }), file("invoice", null, 1), file("scan", null, 1, { tags: ["Invoice"] })];
  const find = (query: string) => ids(rowsFor(tagged, { ...want, query }));
  assert.deepEqual(find("cafe"), ["photo"]);
  assert.deepEqual(find("invoice"), ["invoice", "scan"]);
  assert.deepEqual(find("#invoice"), ["scan"]);
});
