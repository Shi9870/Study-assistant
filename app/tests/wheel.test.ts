// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { dragSteps, visibleIndices, wrapIndex } from "../src/wheel.ts";

test("the wheel has no end: after the last value comes the first", () => {
  assert.equal(wrapIndex(24, 24), 0);
  assert.equal(wrapIndex(-1, 24), 23);
  assert.equal(wrapIndex(-25, 24), 23);
});

test("the neighbours shown wrap around too", () => {
  assert.deepEqual(visibleIndices(0, 24, 1), [23, 0, 1]);
  assert.deepEqual(visibleIndices(23, 24, 2), [21, 22, 23, 0, 1]);
});

test("dragging down shows earlier values, one per row height", () => {
  assert.equal(dragSteps(0, 28), 0);
  assert.equal(dragSteps(27, 28), 0);
  assert.equal(dragSteps(56, 28), -2);
  assert.equal(dragSteps(-30, 28), 1);
});
