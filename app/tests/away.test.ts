// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { type AwaySnapshot, awayDigits, awayLabel, parseMinutes, returnNote } from "../src/away.ts";

const fmt = (ms: number) => {
  const s = Math.ceil(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
};
const away = (overtimeMs: number): AwaySnapshot => ({
  reason: "bathroom",
  untilMs: 0,
  overtimeMs,
  back: { kind: "idle" },
});

test("the label says why, and when the time is up", () => {
  assert.equal(awayLabel(away(0)), "離開中 · 上廁所");
  assert.equal(awayLabel(away(1)), "時間到了 · 上廁所");
  assert.equal(awayLabel({ ...away(0), reason: "other" }), "離開中 · 離開");
});

test("the clock counts down, then up with a plus", () => {
  assert.equal(awayDigits(125_000, fmt), "02:05");
  assert.equal(awayDigits(0, fmt), "00:00");
  assert.equal(awayDigits(-61_000, fmt), "+01:01");
});

test("the note says where coming back leads", () => {
  assert.match(returnNote({ kind: "focus", remaining: 23 * 60_000 }, fmt), /23:00/);
  assert.match(returnNote({ kind: "awaitingStart" }, fmt), /下一輪/);
  assert.equal(returnNote({ kind: "idle" }, fmt), "");
});

test("custom minutes are whole numbers from 1 to 180", () => {
  assert.equal(parseMinutes("15"), 15);
  assert.equal(parseMinutes(" 180 "), 180);
  for (const bad of ["0", "181", "1.5", "", "abc", "-3"]) assert.equal(parseMinutes(bad), null, bad);
});
