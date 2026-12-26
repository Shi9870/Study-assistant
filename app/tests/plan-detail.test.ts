// A confirmed block's details: which profile times it, its length in focus
// and breaks (only when that adds up exactly), its reasons and progress.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  type PlannedView,
  type TimedProfile,
  NO_REASONS,
  lengthText,
  planDetail,
  profileFor,
  timeBreakdown,
} from "../src/proposal-model.ts";

const MIN = 60_000;
const at = (d: number, h: number, m = 0) => new Date(2027, 0, d, h, m).getTime();

const POMODORO: TimedProfile = {
  id: 1,
  name: "番茄鐘",
  timer: { focusMs: 25 * MIN, shortBreakMs: 5 * MIN },
};
const DEEP: TimedProfile = {
  id: 2,
  name: "深度工作",
  timer: { focusMs: 50 * MIN, shortBreakMs: 10 * MIN },
};
const PROFILES = [POMODORO, DEEP];

function block(extra: Partial<PlannedView> = {}): PlannedView {
  return {
    id: 7,
    taskId: 3,
    title: "讀論文",
    startMs: at(12, 10, 55),
    endMs: at(12, 12, 50), // 4 × 25 + 3 × 5 = 115 minutes
    rounds: 4,
    taskDone: false,
    reasons: [],
    ...extra,
  };
}

const task = (extra: Partial<{ profileId: number | null; doneMs: number | null }> = {}) => ({
  title: "讀論文",
  rounds: 6,
  profileId: null,
  doneMs: null,
  ...extra,
});

test("the task's own profile, else the active one, as the planner picks it", () => {
  assert.deepEqual(profileFor({ profileId: 2 }, PROFILES, 1), { profile: DEEP, own: true });
  assert.deepEqual(profileFor({ profileId: null }, PROFILES, 2), { profile: DEEP, own: false });
  // Its profile was deleted: the active one, like the planner.
  assert.deepEqual(profileFor({ profileId: 9 }, PROFILES, 1), { profile: POMODORO, own: false });
  assert.equal(profileFor({ profileId: null }, PROFILES, null), null);
  assert.equal(profileFor(null, [], 1), null);
});

test("lengths read naturally", () => {
  assert.equal(lengthText(25 * MIN), "25 分");
  assert.equal(lengthText(115 * MIN), "1 小時 55 分");
  assert.equal(lengthText(60 * MIN), "1 小時");
  assert.equal(lengthText(30_000), "30 秒");
  assert.equal(lengthText(90_000), "1 分 30 秒");
  assert.equal(lengthText(0), "0 秒");
});

test("a block that adds up is split into focus and short breaks", () => {
  assert.equal(
    timeBreakdown(block(), { profile: POMODORO }),
    "4 輪專注 × 25 分 + 3 次短休息 × 5 分 = 共 1 小時 55 分",
  );
  // One round has no break.
  assert.equal(
    timeBreakdown(block({ rounds: 1, endMs: at(12, 11, 45) }), { profile: DEEP }),
    "1 輪專注 × 50 分 = 共 50 分",
  );
  // A 30-second test profile.
  const quick: TimedProfile = {
    id: 3,
    name: "測試",
    timer: { focusMs: 30_000, shortBreakMs: 10 * MIN },
  };
  assert.equal(
    timeBreakdown(block({ rounds: 2, endMs: at(12, 10, 55) + 11 * MIN }), { profile: quick }),
    "2 輪專注 × 30 秒 + 1 次短休息 × 10 分 = 共 11 分",
  );
});

test("a block that does not add up to the millisecond is not split", () => {
  const off = timeBreakdown(block({ endMs: block().endMs + 1 }), { profile: POMODORO });
  assert.ok(off.startsWith("共 1 小時 55 分・4 輪（"), off);
  assert.match(off, /依「番茄鐘」現在的設定，4 輪應為 1 小時 55 分/);
  assert.match(off, /無法分列專注和休息時間/);
  assert.doesNotMatch(off, /短休息 ×/);
  // The profile changed after the block was confirmed.
  const changed = timeBreakdown(block(), { profile: DEEP });
  assert.match(changed, /^共 1 小時 55 分・4 輪（依「深度工作」現在的設定，4 輪應為 3 小時 50 分/);
  // No profile at all.
  assert.equal(
    timeBreakdown(block(), null),
    "共 1 小時 55 分・4 輪（找不到專注設定，無法分列專注和休息時間）",
  );
});

test("the details: what, when, how long, which profile, why and how far", () => {
  const b = block({
    reasons: [
      { type: "priority", priority: "high" },
      { type: "deadline", deadlineMs: at(21, 0) },
      { type: "aheadForDeadline", passed: [5, 99] },
    ],
  });
  const titles = new Map([[5, "寫報告"]]);
  const d = planDetail(
    b,
    task(),
    PROFILES,
    1,
    { taskId: 3, focusRounds: 2, manualRounds: 1, completed: 3 },
    (id) => titles.get(id) ?? "已刪除的任務",
  );
  assert.deepEqual(d, {
    title: "讀論文",
    status: null,
    when: "1/12（二） 10:55–12:50",
    rounds: "4 輪",
    breakdown: "4 輪專注 × 25 分 + 3 次短休息 × 5 分 = 共 1 小時 55 分",
    profile: "「番茄鐘」（任務未指定，沿用目前設定檔）",
    // One line each, never run together.
    reasons: [
      "高優先",
      "截止：1/20（三）當天結束前",
      "為了趕上截止，排在「寫報告」、「已刪除的任務」前面",
    ],
    progress: "已完成 3／6 輪（專注 2 輪，手動調整 +1）",
  });
});

test("a task's own profile and a finished task are said so", () => {
  const d = planDetail(
    block({ endMs: at(12, 10, 55) + 230 * MIN }),
    task({ profileId: 2, doneMs: 1 }),
    PROFILES,
    1,
    null,
    () => "",
  );
  assert.equal(d.status, "任務已完成");
  assert.equal(d.profile, "「深度工作」（任務指定）");
  assert.equal(d.breakdown, "4 輪專注 × 50 分 + 3 次短休息 × 10 分 = 共 3 小時 50 分");
  // No progress read yet counts as nothing done.
  assert.equal(d.progress, "已完成 0／6 輪（專注 0 輪）");
});

test("no kept reasons leave the list empty for the note", () => {
  const d = planDetail(block(), task(), PROFILES, 1, null, () => "");
  assert.deepEqual(d.reasons, []);
  assert.equal(NO_REASONS, "沒有紀錄排程理由。");
});

test("a block running past midnight says so", () => {
  const d = planDetail(
    block({ startMs: at(12, 23, 0), endMs: at(13, 0, 55) }),
    task(),
    PROFILES,
    1,
    null,
    () => "",
  );
  assert.equal(d.when, "1/12（二） 23:00–00:55（到隔天）");
});

test("titles are passed on as typed, for textContent", () => {
  const evil = "<img src=x onerror=alert(1)>";
  const d = planDetail(
    block({ title: evil, reasons: [{ type: "aheadForDeadline", passed: [5] }] }),
    { ...task(), title: evil },
    PROFILES,
    1,
    null,
    () => evil,
  );
  assert.equal(d.title, evil);
  assert.equal(d.reasons[0], `為了趕上截止，排在「${evil}」前面`);
});

test("the dialog has every part the window fills, and blocks open it as buttons", () => {
  const html = readFileSync(new URL("../calendar.html", import.meta.url), "utf8");
  const ui = readFileSync(new URL("../src/plan-detail-ui.ts", import.meta.url), "utf8");
  const ids = new Set([...ui.matchAll(/"(plan-detail-[a-z-]+)"/g)].map((m) => m[1]));
  assert.ok(ids.size >= 10);
  for (const id of ids) assert.match(html, new RegExp(`id="${id}"`), id);
  // Text only: no HTML from titles or reasons.
  assert.doesNotMatch(ui, /innerHTML|insertAdjacentHTML|outerHTML/);
  const calendar = readFileSync(new URL("../src/calendar.ts", import.meta.url), "utf8");
  assert.match(calendar, /el\("button", "ev ev-block plan"\)/);
  assert.match(calendar, /addEventListener\("click", \(\) => openPlanDetail\(p\)\)/);
});
