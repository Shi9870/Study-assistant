// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { fmt, parseDuration } from "../src/local-prefs.ts";

test("durations format as mm:ss, rounding up", () => {
  assert.equal(fmt(50 * 60_000), "50:00");
  assert.equal(fmt(61_001), "01:02");
});

test("durations parse from minutes or minutes:seconds within range", () => {
  assert.equal(parseDuration("25"), 25 * 60_000);
  assert.equal(parseDuration(" 25:30 "), 25 * 60_000 + 30_000);
  assert.throws(() => parseDuration("0:04"));
  assert.throws(() => parseDuration("241"));
  assert.throws(() => parseDuration("10:60"));
  assert.throws(() => parseDuration("abc"));
});
