// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  describeDay,
  fromWheels,
  MINUTE_STEP,
  moveEnd,
  segments,
  wheelPos,
  windowText,
} from "../src/hours-editor.ts";

const DAY = 1440;

test("an end at 00:00 means 24:00", () => {
  assert.deepEqual(moveEnd({ startMin: 18 * 60, endMin: 22 * 60 }, "end", 0), {
    startMin: 1080,
    endMin: DAY,
  });
  assert.deepEqual(moveEnd({ startMin: 18 * 60, endMin: 22 * 60 }, "end", DAY), {
    startMin: 1080,
    endMin: DAY,
  });
  assert.deepEqual(moveEnd({ startMin: 60, endMin: 120 }, "start", DAY), {
    startMin: 0,
    endMin: 120,
  });
});

test("start and end may not meet", () => {
  assert.equal(moveEnd({ startMin: 60, endMin: 120 }, "end", 60), null);
  assert.equal(moveEnd({ startMin: 0, endMin: 120 }, "start", 120 + DAY), null);
  // 24:00 and 00:00 are the same time of day.
  assert.equal(moveEnd({ startMin: 0, endMin: DAY }, "start", 0 - DAY), null);
});

test("the wheels show a time as hour and 5-minute step", () => {
  assert.deepEqual(wheelPos(18 * 60 + 35), { hour: 18, minute: 7 });
  assert.deepEqual(wheelPos(DAY), { hour: 0, minute: 0 });
  assert.deepEqual(wheelPos(7), { hour: 0, minute: 1 });
});

test("turning a wheel sets that end, and refuses a window of no length", () => {
  const w = { startMin: 18 * 60, endMin: DAY };
  assert.deepEqual(fromWheels(w, "end", 2, 6), { startMin: 1080, endMin: 150 });
  assert.deepEqual(fromWheels(w, "start", 9, 0), { startMin: 540, endMin: DAY });
  assert.equal(fromWheels(w, "start", 0, 0), null);
  assert.equal(fromWheels({ startMin: 60, endMin: 120 }, "end", 1, 0), null);
});

test("results always pass the backend's rules", () => {
  const ok = (w: { startMin: number; endMin: number }) =>
    w.startMin >= 0 &&
    w.startMin < DAY &&
    w.endMin > 0 &&
    w.endMin <= DAY &&
    w.startMin !== w.endMin;
  for (let h = 0; h < 24; h++) {
    for (let m = 0; m < 12; m++) {
      for (const end of ["start", "end"] as const) {
        const r = fromWheels({ startMin: 600, endMin: 660 }, end, h, m);
        if (r) assert.ok(ok(r), JSON.stringify(r));
      }
    }
  }
});

test("the bar splits a window past midnight in two", () => {
  assert.deepEqual(segments({ startMin: 600, endMin: 660 }), [[600, 660]]);
  assert.deepEqual(segments({ startMin: 1080, endMin: 120 }), [
    [1080, DAY],
    [0, 120],
  ]);
  assert.deepEqual(segments({ startMin: 1080, endMin: DAY }), [[1080, DAY]]);
});

test("a window reads as words", () => {
  assert.equal(windowText({ startMin: 1080, endMin: DAY }), "18:00 到 24:00");
  assert.equal(windowText({ startMin: 1080, endMin: 120 }), "18:00 到 02:00（到隔天）");
});

test("describes a day for the intercept window", () => {
  assert.equal(describeDay({ kind: "unrestricted" }), "不限時段");
  assert.equal(describeDay({ kind: "windows", windows: [] }), "整天不開放");
  assert.equal(
    describeDay({
      kind: "windows",
      windows: [
        { startMin: 1080, endMin: 120 },
        { startMin: 720, endMin: 780 },
      ],
    }),
    "18:00–02:00（到隔天）、12:00–13:00",
  );
});

test("the open-hours hint describes the wheels, with their step", () => {
  const html = readFileSync(new URL("../blocking.html", import.meta.url), "utf8");
  const hint = /<p id="hours-hint"[^>]*>([^<]*)<\/p>/.exec(html)?.[1];
  assert.ok(hint, "the hint is in blocking.html");
  assert.match(html, /即使在開放時段內，專注時仍依設定檔封鎖/);
  assert.match(hint, /滾輪/);
  const steps = [...hint.matchAll(/每格 (\d+) 分鐘/g)].map((m) => Number(m[1]));
  assert.deepEqual(steps, [MINUTE_STEP]);
  // Words left over from the dial the wheels replaced.
  for (const old of ["圓圈", "色帶", "Shift"]) assert.ok(!hint.includes(old), old);
});
