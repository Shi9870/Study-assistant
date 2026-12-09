// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { describeDay, moveEnd, shift } from "../src/hours-editor.ts";

const DAY = 1440;

test("dragging the end to the top of the dial means 24:00", () => {
  assert.deepEqual(moveEnd({ startMin: 18 * 60, endMin: 22 * 60 }, "end", 0), { startMin: 1080, endMin: DAY });
  assert.deepEqual(moveEnd({ startMin: 18 * 60, endMin: 22 * 60 }, "end", DAY), { startMin: 1080, endMin: DAY });
});

test("dragging the start to the top of the dial means 00:00", () => {
  assert.deepEqual(moveEnd({ startMin: 60, endMin: 120 }, "start", DAY), { startMin: 0, endMin: 120 });
});

test("start and end may not meet", () => {
  assert.equal(moveEnd({ startMin: 60, endMin: 120 }, "end", 60), null);
  assert.equal(moveEnd({ startMin: 0, endMin: 120 }, "start", 120 + DAY), null);
  // 24:00 and 00:00 are the same point on the dial.
  assert.equal(moveEnd({ startMin: 0, endMin: DAY }, "start", 0 - DAY), null);
});

test("keyboard steps wrap around midnight", () => {
  assert.deepEqual(moveEnd({ startMin: 0, endMin: 120 }, "start", -5), { startMin: 1435, endMin: 120 });
  assert.deepEqual(moveEnd({ startMin: 60, endMin: DAY }, "end", DAY + 5), { startMin: 60, endMin: 5 });
});

test("moving a window keeps its length and can cross midnight", () => {
  assert.deepEqual(shift({ startMin: 18 * 60, endMin: DAY }, 60), { startMin: 19 * 60, endMin: 60 });
  assert.deepEqual(shift({ startMin: 23 * 60, endMin: 60 }, 60), { startMin: 0, endMin: 120 });
  assert.deepEqual(shift({ startMin: 23 * 60, endMin: 60 }, -60), { startMin: 22 * 60, endMin: DAY });
});

test("results always pass the backend's rules", () => {
  const ok = (w: { startMin: number; endMin: number }) =>
    w.startMin >= 0 && w.startMin < DAY && w.endMin > 0 && w.endMin <= DAY && w.startMin !== w.endMin;
  for (let s = 0; s < DAY; s += 45) {
    for (let d = -DAY; d <= DAY; d += 35) {
      assert.ok(ok(shift({ startMin: s, endMin: wrapEnd(s + 90) }, d)));
      const m = moveEnd({ startMin: s, endMin: wrapEnd(s + 90) }, "end", s + d);
      if (m) assert.ok(ok(m));
    }
  }
});

function wrapEnd(m: number) {
  const w = m % DAY;
  return w === 0 ? DAY : w;
}

test("describes a day for the intercept window", () => {
  assert.equal(describeDay({ kind: "unrestricted" }), "不限時段");
  assert.equal(describeDay({ kind: "windows", windows: [] }), "整天不開放");
  assert.equal(
    describeDay({ kind: "windows", windows: [{ startMin: 1080, endMin: 120 }, { startMin: 720, endMin: 780 }] }),
    "18:00–02:00（到隔天）、12:00–13:00",
  );
});
