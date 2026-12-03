import assert from "node:assert/strict";
import { apply, compose, transformX, transformCursor, type Op } from "../src/ot";

function converges(text: string, a: Op, b: Op) {
  const [a2, b2] = transformX(a, b);
  const left = apply(apply(text, a), b2);
  const right = apply(apply(text, b), a2);
  assert.equal(left, right, `diverged for ${JSON.stringify(a)} vs ${JSON.stringify(b)} on ${JSON.stringify(text)}`);
  return left;
}

assert.equal(apply("hello", [{ p: 5, i: " world" }]), "hello world");
assert.equal(apply("hello world", [{ p: 0, d: "hello " }, { p: 5, i: "!" }]), "world!");
assert.throws(() => apply("abc", [{ p: 0, d: "x" }]));

assert.equal(converges("abc", [{ p: 1, i: "X" }], [{ p: 1, i: "Y" }]), "aXYbc");
assert.equal(converges("abcdef", [{ p: 1, d: "bcd" }], [{ p: 2, d: "cde" }]), "af");
assert.equal(converges("abcdef", [{ p: 2, d: "cd" }], [{ p: 3, i: "Z" }]), "abZef");
assert.equal(converges("abcdef", [{ p: 0, i: "A" }, { p: 4, d: "de" }], [{ p: 1, d: "bc" }, { p: 1, i: "Q" }]), "AaQf");

assert.deepEqual(compose([{ p: 0, i: "ab" }], [{ p: 2, i: "c" }]), [{ p: 0, i: "abc" }]);
assert.deepEqual(compose([{ p: 3, d: "d" }], [{ p: 2, d: "c" }]), [{ p: 2, d: "cd" }]);

assert.equal(transformCursor(5, [{ p: 2, i: "xyz" }]), 8);
assert.equal(transformCursor(5, [{ p: 2, d: "abcdef" }]), 2);

const alphabet = ["a", "b", "\n", "é", "😀", "f"];
let state = 42;
const seed = () => (state = (state * 1103515245 + 12345) % 2 ** 31) / 2 ** 31;

function randomOp(text: string): Op {
  const op: Op = [];
  let current = text;
  for (let n = 1 + Math.floor(seed() * 3); n > 0; n--) {
    const p = Math.floor(seed() * (current.length + 1));
    const c =
      seed() < 0.5 && p < current.length
        ? { p, d: current.slice(p, p + 1 + Math.floor(seed() * Math.min(4, current.length - p))) }
        : { p, i: alphabet[Math.floor(seed() * alphabet.length)] + "x" };
    op.push(c);
    current = apply(current, [c]);
  }
  return op;
}

for (let round = 0; round < 5000; round++) {
  const text = "The quick brown fox jumps\nover the lazy dog".slice(0, 5 + Math.floor(seed() * 40));
  converges(text, randomOp(text), randomOp(text));
}
console.log("ot: all tests passed");
