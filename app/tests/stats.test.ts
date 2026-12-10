// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { type DayStats, barHeights, dayLine, formatDuration, totals, untimedNote, weekTitle } from "../src/stats-ui.ts";

const MIN = 60_000;
const day = (date: string, focusMin: number, extra: Partial<DayStats> = {}): DayStats => ({
  date,
  focusMs: focusMin * MIN,
  completed: 0,
  endedEarly: 0,
  untimed: 0,
  interceptions: 0,
  unlocks: 0,
  ...extra,
});
const week = ["07", "08", "09", "10", "11", "12", "13"].map((d) => day(`2026-12-${d}`, 0));

test("durations read as hours and minutes", () => {
  assert.equal(formatDuration(0), "0 分");
  assert.equal(formatDuration(45 * MIN + 59_000), "45 分");
  assert.equal(formatDuration(60 * MIN), "1 小時");
  assert.equal(formatDuration(80 * MIN), "1 小時 20 分");
});

test("the title names Monday to Sunday", () => {
  assert.equal(weekTitle({ start: "2026-12-07", days: week }), "12/7 – 12/13");
});

test("bars are scaled to the busiest day, and flat when nothing was focused", () => {
  assert.deepEqual(barHeights(week), [0, 0, 0, 0, 0, 0, 0]);
  const days = [day("2026-12-07", 50), day("2026-12-08", 100), day("2026-12-09", 0)];
  assert.deepEqual(barHeights(days), [50, 100, 0]);
});

test("totals add up every day", () => {
  const days = [
    day("2026-12-07", 70, { completed: 1, endedEarly: 1, interceptions: 2 }),
    day("2026-12-09", 10, { untimed: 1, completed: 1, unlocks: 1 }),
  ];
  assert.deepEqual(totals(days), {
    focusMs: 80 * MIN,
    completed: 2,
    endedEarly: 1,
    untimed: 1,
    interceptions: 2,
    unlocks: 1,
  });
});

test("a day line names the day, its time and rounds", () => {
  assert.equal(dayLine(day("2026-12-09", 80, { completed: 2 }), 2), "週三 12/9 · 1 小時 20 分 · 完成 2 輪");
  assert.equal(
    dayLine(day("2026-12-07", 20, { endedEarly: 1 }), 0),
    "週一 12/7 · 20 分 · 完成 0 輪 · 提早結束 1 輪",
  );
});

test("older rounds without time are explained only when there are some", () => {
  assert.equal(untimedNote(0), "");
  assert.match(untimedNote(3), /3 輪/);
});
