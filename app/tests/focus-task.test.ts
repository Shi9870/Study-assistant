import assert from "node:assert/strict";
import { test } from "node:test";
import {
  type LatestFocus,
  type PickerSnapshot,
  LOCKED_REASON,
  focusHeld,
  focusTaskErrorText,
  lastRoundText,
  pickerState,
  profileHint,
  roundTime,
} from "../src/focus-task-model.ts";
import { progressText } from "../src/progress-model.ts";

const snap = (
  state: PickerSnapshot["state"],
  phase: PickerSnapshot["phase"] = null,
  back?: "idle" | "focus" | "awaitingStart",
): PickerSnapshot => ({ state, phase, away: back ? { back: { kind: back } } : null });

test("the picker is fixed while a focus round is on, and only then", () => {
  const cases: [string, PickerSnapshot, string, boolean][] = [
    ["idle", snap("idle"), "任務", false],
    ["focus running", snap("running", "focus"), "這一輪", true],
    ["paused", snap("paused", "focus"), "這一輪", true],
    ["away holding focus", snap("away", null, "focus"), "這一輪", true],
    ["away from idle", snap("away", null, "idle"), "下一輪", false],
    ["away from the wait", snap("away", null, "awaitingStart"), "下一輪", false],
    ["short break", snap("running", "shortBreak"), "下一輪", false],
    ["long break", snap("running", "longBreak"), "下一輪", false],
    ["waiting to start", snap("awaitingStart"), "下一輪", false],
  ];
  for (const [what, s, label, locked] of cases) {
    assert.equal(focusHeld(s), locked, what);
    assert.deepEqual(pickerState(s), { label, locked: locked ? LOCKED_REASON : null }, what);
  }
});

test("a profile hint only when the task wants another profile", () => {
  const profiles = [
    { id: 1, name: "一般" },
    { id: 2, name: "深度專注" },
  ];
  const task = (profileId: number | null) => ({ id: 7, title: "讀論文", profileId });
  assert.equal(profileHint(null, 1, profiles), null);
  assert.equal(profileHint(task(null), 1, profiles), null);
  assert.equal(profileHint(task(1), 1, profiles), null);
  assert.equal(profileHint(task(2), 1, profiles), "這個任務設定的是「深度專注」，目前使用「一般」");
  assert.equal(profileHint(task(9), 1, profiles), null); // gone: nothing to say
  assert.equal(
    profileHint(task(2), null, profiles),
    "這個任務設定的是「深度專注」，目前使用「其他設定檔」",
  );
});

test("names are shown as typed, markup included", () => {
  const evil = `<img src=x onerror="alert(1)"><script>alert(2)</script> &amp;`;
  const hint = profileHint({ id: 1, title: evil, profileId: 2 }, 1, [
    { id: 1, name: "a" },
    { id: 2, name: evil },
  ]);
  assert.equal(hint, `這個任務設定的是「${evil}」，目前使用「a」`);
  const last = lastRoundText(
    { id: 1, atMs: 0, kind: "focusCompleted", focusedMs: 1, taskId: 1, taskTitle: evil },
    0,
  );
  assert.ok(last.text.endsWith(`記在：${evil}`));
});

const at = (y: number, m: number, d: number, h: number, min: number) =>
  new Date(y, m - 1, d, h, min).getTime();

test("the round's time carries its date when it was not today", () => {
  const now = at(2026, 12, 13, 20, 0);
  assert.equal(roundTime(at(2026, 12, 13, 14, 5), now), "14:05");
  assert.equal(roundTime(at(2026, 12, 13, 0, 0), now), "00:00");
  assert.equal(roundTime(at(2026, 12, 12, 23, 59), now), "12/12 23:59");
  assert.equal(roundTime(at(2025, 12, 13, 9, 0), now), "12/13 09:00");
});

test("the last round says how it ended and where it is recorded", () => {
  const now = at(2026, 12, 13, 20, 0);
  const round = (kind: LatestFocus["kind"], taskId: number | null, taskTitle: string | null) => ({
    id: 3,
    atMs: at(2026, 12, 13, 14, 5),
    kind,
    focusedMs: 1_500_000,
    taskId,
    taskTitle,
  });
  assert.deepEqual(lastRoundText(round("focusCompleted", 1, "讀論文"), now), {
    text: "上一輪（14:05 完成）記在：讀論文",
    note: null,
  });
  assert.deepEqual(lastRoundText(round("focusEndedEarly", 1, "讀論文"), now), {
    text: "上一輪（14:05 提前結束）記在：讀論文",
    note: "提前結束和中斷的輪不算進任務進度",
  });
  assert.equal(
    lastRoundText(round("focusInterrupted", null, null), now).text,
    "上一輪（14:05 中斷）記在：（未指定任務）",
  );
});

test("refusals read as sentences", () => {
  assert.equal(focusTaskErrorText({ type: "inFocus" }), LOCKED_REASON);
  assert.equal(focusTaskErrorText({ type: "notLatest" }), "已經有更新的一輪，只能修改最新的那一輪");
  assert.equal(focusTaskErrorText({ type: "taskDone" }), "這個任務已經完成，不能再記到它");
  assert.equal(focusTaskErrorText({ type: "unknownTask" }), "找不到這個任務，可能已經刪除");
  assert.equal(focusTaskErrorText({ type: "storage", message: "x" }), "存檔失敗，請再試一次");
});

test("progress against the estimate", () => {
  assert.equal(progressText(0, 6), "已完成 0／6 輪");
  assert.equal(progressText(6, 6), "已完成 6／6 輪");
  assert.equal(progressText(7, 6), "已完成 7／6 輪（超過預估）");
});
