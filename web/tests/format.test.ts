import assert from "node:assert/strict";
import { test } from "node:test";
import { cells } from "../src/format.ts";

test("reads a CSV file: separator, quotes, line breaks", () => {
  assert.deepEqual(cells("a,b\r\n1,2\r\n", 10), [["a", "b"], ["1", "2"]]);
  assert.deepEqual(cells('name;price\n"Milk; whole";1,20\n"called ""organic""\nhere";3', 10), [["name", "price"], ["Milk; whole", "1,20"], ['called "organic"\nhere', "3"]]);
  assert.deepEqual(cells("a\nb\nc", 2), [["a"], ["b"]]);
  assert.deepEqual(cells("", 5), []);
});
