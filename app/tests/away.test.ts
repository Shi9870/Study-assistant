// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  type AwaySnapshot,
  awayLabel,
  extendButton,
  idleText,
  parseIdleMinutes,
  parseMinutes,
  returnNote,
} from "../src/away.ts";

const fmt = (ms: number) => {
  const s = Math.ceil(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
};
const away = (timeUp: boolean): AwaySnapshot => ({
  reason: "bathroom",
  untilMs: 0,
  timeUp,
  extensionsLeft: 2,
  back: { kind: "idle" },
});

test("the label says why, and when the time is up", () => {
  assert.equal(awayLabel(away(false)), "離開中 · 上廁所");
  assert.equal(awayLabel(away(true)), "時間到了 · 上廁所");
  assert.equal(awayLabel({ ...away(false), reason: "other" }), "離開中 · 自訂時間");
});

test("the note says where coming back leads", () => {
  assert.equal(
    returnNote({ kind: "focus", remaining: 23 * 60_000 }, fmt),
    "回來後繼續專注，剩下 23:00",
  );
  assert.match(returnNote({ kind: "awaitingStart" }, fmt), /下一輪/);
  assert.equal(returnNote({ kind: "idle" }, fmt), "");
});

test("extending shows how many times are left, then stops", () => {
  assert.deepEqual(extendButton(2), { text: "再 5 分鐘（還能 2 次）", blocked: null });
  assert.deepEqual(extendButton(1), { text: "再 5 分鐘（還能 1 次）", blocked: null });
  assert.match(extendButton(0).blocked ?? "", /最多延長 2 次/);
});

test("custom minutes are whole numbers from 1 to 180", () => {
  assert.equal(parseMinutes("15"), 15);
  assert.equal(parseMinutes(" 180 "), 180);
  for (const bad of ["0", "181", "1.5", "", "abc", "-3"])
    assert.equal(parseMinutes(bad), null, bad);
});

test("the idle card says how long there was no input", () => {
  assert.equal(
    idleText(5),
    "5 分鐘未操作，這段時間已補回倒數。若當時仍在專注，請選「剛才也算專注」恢復原本的倒數。",
  );
});

test("idle minutes are whole numbers from 1 to 60", () => {
  assert.equal(parseIdleMinutes("5"), 5);
  assert.equal(parseIdleMinutes("60"), 60);
  for (const bad of ["0", "61", "2.5", "", "x"]) assert.equal(parseIdleMinutes(bad), null, bad);
});
