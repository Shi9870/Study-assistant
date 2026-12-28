import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  type Progress,
  MAX_REASON,
  adjustPayload,
  adjustPreview,
  adjustmentLine,
  adjustmentTime,
  belowZeroText,
  breakdownText,
  completedAfter,
  confirmText,
  deficit,
  deficitNote,
  progressErrorText,
  signed,
} from "../src/progress-model.ts";
import { taskMeta, type Task } from "../src/plan-model.ts";

const p = (focusRounds: number, manualRounds: number): Progress => ({
  taskId: 1,
  focusRounds,
  manualRounds,
  completed: Math.max(0, focusRounds + manualRounds),
});

const form = (direction: "add" | "remove", rounds: string, reason = "補記") => ({
  direction,
  rounds,
  reason,
});

test("the breakdown says where the rounds come from", () => {
  assert.equal(breakdownText(p(3, 0)), "專注 3 輪");
  assert.equal(breakdownText(p(3, 1)), "專注 3 輪，手動調整 +1");
  assert.equal(breakdownText(p(3, -2)), "專注 3 輪，手動調整 −2");
  assert.equal(signed(0), "0");
});

test("a stored total below zero is explained, otherwise nothing is said", () => {
  assert.equal(deficit(p(1, -1)), 0);
  assert.equal(deficitNote(p(1, -1)), null);
  assert.equal(deficitNote(p(4, 2)), null);
  assert.equal(deficit(p(0, -1)), 1);
  assert.equal(
    deficitNote(p(0, -1)),
    "手動調整合計 −1，但目前記在這個任務的專注輪只有 0 輪（有輪改記到別的任務），所以已完成顯示為 0。之後增加的輪數會先抵銷這 1 輪的差額。",
  );
  assert.equal(deficit(p(1, -3)), 2);
});

test("the form is checked the way the app checks it", () => {
  assert.deepEqual(adjustPayload(form("add", "2"), p(3, 0)), {
    ok: { deltaRounds: 2, reason: "補記" },
  });
  assert.deepEqual(adjustPayload(form("remove", "3"), p(3, 0)), {
    ok: { deltaRounds: -3, reason: "補記" },
  });
  for (const rounds of ["0", "101", "1.5", "", " ", "-1", "abc"]) {
    assert.deepEqual(
      adjustPayload(form("add", rounds), p(0, 0)),
      { error: "輪數請填 1 到 100" },
      rounds,
    );
  }
  assert.deepEqual(adjustPayload(form("add", "100"), p(0, 0)), {
    ok: { deltaRounds: 100, reason: "補記" },
  });
  // Below zero: the same line the app's refusal gets.
  assert.deepEqual(adjustPayload(form("remove", "4"), p(3, 0)), {
    error: "目前已完成 3 輪，最多只能減少 3 輪",
  });
  assert.deepEqual(adjustPayload(form("remove", "1"), p(0, -1)), {
    error: "目前已完成 0 輪，不能再減少",
  });
  assert.equal(progressErrorText({ type: "belowZero", completed: 3 }), belowZeroText(3));
});

test("reasons: cleaned, required, at most 200 code points", () => {
  const reason = (r: string) => adjustPayload(form("add", "1", r), p(0, 0));
  assert.deepEqual(reason(""), { error: "請填寫原因" });
  assert.deepEqual(reason(" \n\u{202E}\t"), { error: "請填寫原因" });
  assert.deepEqual(reason("  補\n記\u{2066}  "), { ok: { deltaRounds: 1, reason: "補記" } });
  assert.ok("ok" in reason("🍅".repeat(MAX_REASON)));
  assert.deepEqual(reason("🍅".repeat(MAX_REASON + 1)), { error: "原因最多 200 字" });
  assert.ok("ok" in reason("👍🏽".repeat(100)));
  assert.deepEqual(reason("👍🏽".repeat(100) + "a"), { error: "原因最多 200 字" });
});

test("markup in a reason goes through as typed", () => {
  const evil = `<script>alert(1)</script><img src=x onerror="alert(2)"> &amp; "q"`;
  assert.deepEqual(adjustPayload(form("add", "1", evil), p(0, 0)), {
    ok: { deltaRounds: 1, reason: evil },
  });
  const line = adjustmentLine({ id: 1, taskId: 1, deltaRounds: 1, reason: evil, createdMs: 0 }, 0);
  assert.equal(line.reason, evil);
  assert.ok(confirmText(evil, p(0, 0), 1).title.includes(`「${evil}」`));
});

test("the preview shows what the change will show", () => {
  assert.equal(adjustPreview(p(3, 0), 6, 2), "調整後：已完成 5／6 輪");
  assert.equal(adjustPreview(p(3, 0), 6, -3), "調整後：已完成 0／6 輪");
  assert.equal(adjustPreview(p(5, 0), 6, 3), "調整後：已完成 8／6 輪（超過預估）");
  // A stored total of −1: +1 only evens it out.
  assert.equal(adjustPreview(p(0, -1), 6, 1), "這次 +1 會先抵銷差額，已完成仍是 0 輪");
  assert.equal(adjustPreview(p(0, -1), 6, 3), "調整後：已完成 2／6 輪（其中 1 輪先抵銷差額）");
  assert.equal(completedAfter(p(0, -2), 1), 0);
});

test("the confirmation names the task and the change", () => {
  assert.deepEqual(confirmText("讀論文", p(4, 0), 2), {
    title: "將「讀論文」的已完成輪數增加 2 輪（4 → 6）？",
    text: "調整紀錄送出後不能修改或刪除；要改回來，請再加一筆相反的調整。",
  });
  assert.equal(
    confirmText("讀論文", p(4, 0), -1).title,
    "將「讀論文」的已完成輪數減少 1 輪（4 → 3）？",
  );
});

test("history lines: the change, when, and the reason", () => {
  const now = new Date(2026, 11, 13, 20, 0).getTime();
  const at = new Date(2026, 11, 13, 14, 5).getTime();
  assert.equal(adjustmentTime(at, now), "12/13 14:05");
  assert.equal(adjustmentTime(new Date(2025, 0, 2, 9, 0).getTime(), now), "2025/1/2 09:00");
  assert.deepEqual(
    adjustmentLine({ id: 2, taskId: 1, deltaRounds: -1, reason: "多算了", createdMs: at }, now),
    { head: "−1 輪・12/13 14:05", reason: "多算了" },
  );
});

test("refusals read as sentences", () => {
  assert.equal(progressErrorText({ type: "invalidDelta", max: 100 }), "輪數請填 1 到 100");
  assert.equal(progressErrorText({ type: "invalidReason", max: 200 }), "請填寫原因（最多 200 字）");
  assert.equal(progressErrorText({ type: "unknownTask" }), "找不到這個任務，可能已經刪除");
  assert.equal(progressErrorText({ type: "storage", message: "x" }), "存檔失敗，請再試一次");
});

test("the task list shows progress against the estimate", () => {
  const t: Task = {
    id: 1,
    title: "讀論文",
    rounds: 6,
    priority: "high",
    deadlineDate: null,
    deadlineTime: null,
    profileId: null,
    preferred: null,
    createdMs: 0,
    doneMs: null,
  };
  const none = () => null;
  assert.equal(taskMeta(t, none, 0, 4), "已完成 4／6 輪・高優先");
  assert.equal(taskMeta(t, none, 0, 7), "已完成 7／6 輪（超過預估）・高優先");
  assert.equal(taskMeta(t, none, 0), "6 輪・高優先");
});

test("the reason box never stops a reason the app would take", () => {
  const html = readFileSync(new URL("../calendar.html", import.meta.url), "utf8");
  const m = /id="progress-reason"[^>]*maxlength="(\d+)"/.exec(html);
  assert.equal(Number(m?.[1]), 2 * MAX_REASON);
});
