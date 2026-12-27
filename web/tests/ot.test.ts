import assert from "node:assert/strict";
import { test } from "node:test";
import { apply, diff, Draft, follow, transform, type Op } from "../src/ot.ts";

/** A sequence of numbers that is always the same, to replay a failure. */
let seed = 7;
const roll = (below: number) => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % below; };
const edit = (text: string) => { const c = [...text], at = roll(c.length + 1); c.splice(at, roll(4), ...["a", "é", "👋", "\n", ""][roll(5)]); return c.join(""); };

test("two changes at the same time give the same text", () => {
  for (let n = 0; n < 3000; n++) {
    const text = edit(edit(edit("abcdef")));
    const a = diff(text, edit(edit(text))), b = diff(text, edit(text));
    const [a2, b2] = transform(a, b);
    assert.equal(apply(apply(text, a), b2), apply(apply(text, b), a2));
  }
});

test("three people end up with the same text, even with delays", () => {
  for (let round = 0; round < 500; round++) {
    // A fake server, like editor.rs: it adjusts each upload to those that arrived before it.
    let text = "hi\nfour 👋";
    const log: { from: number; op: Op }[] = [];
    const all = [0, 1, 2].map(() => ({ d: new Draft(text, 0), post: null as { rev: number; op: Op } | null }));
    const step = (who: number) => {
      const p = all[who];
      const what = roll(4);
      if (what === 0) p.d.text = edit(p.d.text);
      else if (what === 1) { const op = p.d.next(); if (op) p.post = { rev: p.d.rev, op }; }
      else if (what === 2 && p.post) {
        let { op } = p.post;
        for (const l of log.slice(p.post.rev)) op = transform(l.op, op)[1];
        text = apply(text, op); log.push({ from: who, op }); p.post = null;
      } else if (p.d.rev < log.length) { const l = log[p.d.rev]; if (l.from === who) p.d.accepted(p.d.rev + 1); else p.d.receive(l.op, p.d.rev + 1); }
    };
    for (let n = 0; n < 60; n++) step(roll(3));
    // Nobody is writing any more: everything that was sent arrives.
    for (let n = 0; n < 8; n++) for (const [who, p] of all.entries()) {
      const op = p.d.next(); if (op) p.post = { rev: p.d.rev, op };
      if (p.post) { let o = p.post.op; for (const l of log.slice(p.post.rev)) o = transform(l.op, o)[1]; text = apply(text, o); log.push({ from: who, op: o }); p.post = null; }
      while (p.d.rev < log.length) { const l = log[p.d.rev]; if (l.from === who) p.d.accepted(p.d.rev + 1); else p.d.receive(l.op, p.d.rev + 1); }
    }
    for (const p of all) assert.equal(p.d.text, text);
  }
});

test("the cursor stays in place", () => {
  assert.equal(follow(3, [1, "xx", 5]), 5);
  assert.equal(follow(3, [3, "xx", 5]), 3);
  assert.equal(follow(3, [1, -4, 5]), 1);
  assert.equal(follow(3, [4, -2]), 3);
  assert.equal(follow(0, ["x", 4]), 0);
});

test("reopening keeps what had not been sent, without duplicating anything", () => {
  const d = new Draft("a", 4);
  d.text = "ab"; d.next(); d.text = "abc";
  d.reopen("ab", 0);
  assert.equal(d.text, "abc");
  const e = new Draft("a", 4);
  e.text = "ab"; e.next();
  e.reopen("Xa", 0);
  assert.deepEqual([e.text, e.next()], ["Xab", [2, "b"]]);
  const f = new Draft("a", 0);
  f.text = "ab"; f.next();
  f.reopen("ab", 1);
  assert.ok(f.clean);
});
