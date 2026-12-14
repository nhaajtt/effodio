// The buffer the map draws its tiles from must hold every tile that is asked for, whatever order things happen in:
// sheets for files still being read can stand before any file is known.
import assert from "node:assert/strict";
import test from "node:test";
import { Instances } from "../src/instances.ts";

test("the fault: an array sized only by the files known so far refuses the sheets drawn before any file is", () => {
  // This is what the map did: the array was sized when the first files arrived, but sheets for files still being read
  // are drawn before that, into an array of length 0.
  assert.throws(() => new Float32Array(0).set([1, 2, 3], 0), { name: "RangeError", message: /offset is out of bounds/ });
});

test("rows put into a buffer that was never sized are kept, not refused", () => {
  const buffer = new Instances(12);
  for (let row = 0; row < 300; row++) buffer.put([row, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
  assert.equal(buffer.rows, 300);
  assert.equal(buffer.data[299 * 12], 299);
  assert.equal(buffer.data[0], 0);
});

test("growing keeps the rows already put, and tells the caller to allocate the graphics buffer again", () => {
  const buffer = new Instances(4);
  let grown = 0;
  buffer.onGrow = () => grown++;
  for (let row = 0; row < 100; row++) buffer.put([row, row, row, row]);
  assert.ok(grown >= 1);
  assert.equal(buffer.data[99 * 4 + 3], 99);
  buffer.reset();
  assert.equal(buffer.rows, 0);
});
