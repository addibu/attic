import assert from "node:assert/strict";
import { test } from "node:test";
import { clash, freeName, landing } from "../src/incoming.ts";
import type { Item } from "../src/types.ts";

const item = (id: string, parentId: string | null, name: string, folder = false, trashedAt: string | null = null): Item =>
  ({ id, parentId, name, kind: folder ? "folder" : "document", size: 1, modified: "2026-01-01T00:00:00.000Z", added: "2026-01-01T00:00:00.000Z", role: "owner" as const, movable: true, owner: null, shared: false, versions: 0, content: null, url: "", starred: false, trashedAt });
const all = [
  item("v", null, "Holidays", true), item("p", "v", "Beach", true), item("n", "p", "café.txt"),
  item("a", null, "a.txt"), item("a2", null, "a (2).txt"), item("x", null, "x.txt", false, "2026-01-02T00:00:00.000Z"),
];
const file = (name: string) => new File(["1"], name);

test("finds the file with the same name in the same place", () => {
  assert.equal(clash(all, null, { dirs: [], file: file("a.txt") })?.id, "a");
  assert.equal(clash(all, null, { dirs: ["Holidays", "Beach"], file: file("café.txt".normalize("NFD")) })?.id, "n");
  assert.equal(clash(all, "v", { dirs: [], file: file("a.txt") }), undefined, "another folder");
  assert.equal(clash(all, null, { dirs: ["New"], file: file("a.txt") }), undefined, "folder to be created");
});
test("the trash and folders do not count", () => {
  assert.equal(clash(all, null, { dirs: [], file: file("x.txt") }), undefined);
  assert.equal(clash(all, null, { dirs: [], file: file("Holidays") }), undefined);
});
test("destination and free name", () => {
  assert.equal(landing(all, null, ["Holidays", "Beach"]), "p");
  assert.equal(landing(all, null, ["Holidays", "Neige"]), undefined);
  assert.equal(freeName(all, all[3]), "a (3).txt");
});
