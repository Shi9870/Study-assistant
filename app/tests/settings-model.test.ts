// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  CATEGORIES,
  type Values,
  changedFields,
  check,
  timerValues,
} from "../src/settings-model.ts";

const values = (over: Partial<Values> = {}): Values => ({
  focus: "50:00",
  short: "10:00",
  long: "30:00",
  every: "4",
  auto: false,
  raise: true,
  toast: true,
  sound: true,
  volume: "0.6",
  idle: "5",
  keepAwake: true,
  ...over,
});

test("the categories are the agreed ones, in order", () => {
  assert.deepEqual(
    CATEGORIES.map((c) => c.label),
    ["計時", "提醒", "離開與閒置", "快捷鍵", "封鎖", "手機提醒", "桌面小精靈", "隱私權限"],
  );
  assert.ok(CATEGORIES.find((c) => c.id === "sprite")?.instant, "its switch applies at once");
});

test("a profile's timer fills the 計時 page", () => {
  const t = {
    focusMs: 25 * 60_000,
    shortBreakMs: 5 * 60_000,
    longBreakMs: 15 * 60_000,
    longBreakEvery: 4,
    autoStartFocus: true,
  };
  assert.deepEqual(timerValues(t), {
    focus: "25:00",
    short: "05:00",
    long: "15:00",
    every: "4",
    auto: true,
  });
});

test("only fields that differ count as unsaved", () => {
  assert.deepEqual(changedFields(values(), values()), []);
  assert.deepEqual(changedFields(values(), values({ focus: "45", sound: false })), [
    "focus",
    "sound",
  ]);
});

test("good values pass and come back parsed", () => {
  const r = check(values({ focus: "25", idle: "10" }));
  assert.ok(r.ok);
  if (r.ok) {
    assert.equal(r.timer.focusMs, 25 * 60_000);
    assert.equal(r.idle, 10);
    assert.equal(r.volume, 0.6);
  }
});

test("a problem names the page it is on", () => {
  assert.deepEqual(check(values({ short: "0:01" })), {
    ok: false,
    page: "timer",
    message: "請用「分:秒」輸入時間，範圍為 0:05 到 240:00。",
  });
  assert.equal((check(values({ every: "0" })) as { page: string }).page, "timer");
  assert.equal((check(values({ every: "13" })) as { page: string }).page, "timer");
  assert.equal((check(values({ idle: "61" })) as { page: string }).page, "idle");
});
