// Several people writing, on the browser's side. The same computations as server/src/editor.rs. Tested in tests/ot.test.ts.
/** A sequence of: keep n characters, remove -n, add a text. */
export type Op = (number | string)[];

function add(op: Op, p: number | string) {
  if (p === 0 || p === "") return;
  const last = op.at(-1);
  if (typeof p === "string" && typeof last === "string") op[op.length - 1] = last + p;
  else if (typeof p === "number" && typeof last === "number" && p > 0 === last > 0) op[op.length - 1] = last + p;
  else op.push(p);
}
export function apply(text: string, op: Op): string {
  let out = "", at = 0;
  for (const p of op) {
    if (typeof p === "string") out += p;
    else if (p > 0) { out += text.slice(at, at + p); at += p; }
    else at -= p;
  }
  if (at !== text.length) throw new Error("change made for another text");
  return out;
}
/** Two changes to the same text: each adjusted to apply after the other. At the same place, what `a` adds comes first. */
export function transform(a: Op, b: Op): [Op, Op] {
  const left: Op = [], right: Op = [];
  let i = 0, j = 0, x = a[i++], y = b[j++];
  while (x !== undefined || y !== undefined) {
    if (typeof x === "string") { add(left, x); add(right, x.length); x = a[i++]; continue; }
    if (typeof y === "string") { add(left, y.length); add(right, y); y = b[j++]; continue; }
    if (x === undefined || y === undefined) throw new Error("changes to two different texts");
    const both = Math.min(Math.abs(x), Math.abs(y));
    if (x > 0 && y > 0) { add(left, both); add(right, both); }
    else if (y > 0) add(left, -both);
    else if (x > 0) add(right, -both);
    x = Math.abs(x) > both ? x - Math.sign(x) * both : a[i++];
    y = Math.abs(y) > both ? y - Math.sign(y) * both : b[j++];
  }
  return [left, right];
}
/** What differs between the common start and end, never cutting a character written as two units. */
export function diff(from: string, to: string): Op {
  const short = Math.min(from.length, to.length);
  let start = 0, end = 0;
  while (start < short && from[start] === to[start]) start++;
  if (start && /[\ud800-\udbff]/.test(from[start - 1])) start--;
  while (end < short - start && from[from.length - 1 - end] === to[to.length - 1 - end]) end++;
  if (end && /[\udc00-\udfff]/.test(from[from.length - end])) end--;
  const op: Op = [];
  add(op, start); add(op, -(from.length - start - end)); add(op, to.slice(start, to.length - end)); add(op, end);
  return op;
}
/** Where the cursor ends up. */
export function follow(at: number, op: Op): number {
  let from = 0, to = at;
  for (const p of op) {
    if (from > at || (from === at && typeof p !== "string")) break;
    if (typeof p === "string") { if (from < at) to += p.length; }
    else if (p > 0) from += p;
    else { to -= Math.min(-p, at - from); from -= p; }
  }
  return to;
}

/**
 * A page's text: what the server knows (`base`), what is being sent to it (`sent`) and what is written (`text`).
 * Only one upload at a time; the rest goes once it is acknowledged.
 */
export class Draft {
  base: string; rev: number;
  /** `base` after the upload in progress. */
  private mid: string;
  sent: Op | null = null;
  text: string;
  constructor(text: string, rev: number) { this.base = this.mid = this.text = text; this.rev = rev; }
  get clean() { return !this.sent && this.text === this.base; }
  /** What must be sent now, if there is anything. */
  next(): Op | null {
    if (this.sent || this.text === this.base) return null;
    this.sent = diff(this.base, this.text);
    this.mid = this.text;
    return this.sent;
  }
  /** The server has stored what we sent. */
  accepted(rev: number) { this.base = this.mid; this.sent = null; this.rev = rev; }
  /** Someone else has written. Returns what changes in the displayed text. */
  receive(op: Op, rev: number): Op {
    this.base = apply(this.base, op);
    let other = op;
    if (this.sent) [other, this.sent] = transform(op, this.sent);
    const rest = diff(this.mid, this.text);
    this.mid = apply(this.mid, other);
    const [shown] = transform(other, rest);
    this.text = apply(this.text, shown);
    this.rev = rev;
    return shown;
  }
  /** The text was opened again: keeps what had not been sent yet. */
  reopen(text: string, rev: number): Op {
    const before = this.text;
    // The upload in progress has arrived if the new text already contains it.
    const known = this.sent && text === this.mid ? this.mid : this.base;
    const [shown] = text === before ? [[] as Op] : transform(diff(known, text), diff(known, before));
    this.text = text === before ? before : apply(before, shown);
    this.base = this.mid = text; this.sent = null; this.rev = rev;
    return diff(before, this.text);
  }
}
