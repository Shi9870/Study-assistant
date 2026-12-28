import { test } from "node:test";
import assert from "node:assert/strict";
import {
  type ProposalView,
  type ProposedBlock,
  blockTime,
  groupByDay,
  planItem,
  plannedText,
  proposalErrorText,
  reasonTexts,
  BLOCK_ENDED,
  DELETE_BLOCK,
  deleteRefusal,
  shortfallText,
  titleLookup,
} from "../src/proposal-model.ts";
import { timedSegments } from "../src/calendar-model.ts";

/** Local time on a day in January 2027 (the 11th is a Monday). */
const at = (day: number, h: number, m = 0) => new Date(2027, 0, day, h, m).getTime();

const block = (startMs: number, endMs: number, over: Partial<ProposedBlock> = {}) => ({
  taskId: 1,
  startMs,
  endMs,
  rounds: 2,
  reasons: [],
  ...over,
});

const view: ProposalView = {
  blocks: [],
  shortfalls: [],
  tasks: [
    { id: 1, title: "讀論文" },
    { id: 2, title: "寫報告" },
    { id: 3, title: "<b>背單字</b>" },
  ],
};
const title = titleLookup(view);

test("blocks are grouped by the day they start on, keeping their index", () => {
  const groups = groupByDay([
    block(at(11, 19), at(11, 20)),
    block(at(11, 20, 10), at(11, 21)),
    block(at(13, 9), at(13, 10)),
  ]);
  assert.deepEqual(
    groups.map((g) => [g.date, g.label, g.items.map((i) => i.index)]),
    [
      ["2027-01-11", "1/11（一）", [0, 1]],
      ["2027-01-13", "1/13（三）", [2]],
    ],
  );
  assert.deepEqual(groupByDay([]), []);
});

test("a block's time notes when it ends the next day", () => {
  assert.equal(blockTime(block(at(11, 19), at(11, 20, 55))), "19:00–20:55");
  assert.equal(blockTime(block(at(11, 23), at(12, 0))), "23:00–00:00");
  assert.equal(blockTime(block(at(11, 23), at(12, 0, 30))), "23:00–00:30（到隔天）");
});

test("reasons are put into words", () => {
  const b = block(at(11, 19), at(11, 20), {
    reasons: [
      { type: "priority", priority: "high" },
      { type: "deadline", deadlineMs: at(14, 0) },
      { type: "preferred", preferred: "evening" },
    ],
  });
  assert.deepEqual(reasonTexts(b, title), [
    "高優先",
    "截止：1/13（三）當天結束前",
    "排在偏好的晚上",
  ]);

  const moved = block(at(11, 9), at(11, 10), {
    reasons: [
      { type: "deadline", deadlineMs: at(12, 9, 30) },
      { type: "preferredFull", preferred: "afternoon" },
      { type: "aheadForDeadline", passed: [2, 3, 9] },
    ],
  });
  assert.deepEqual(reasonTexts(moved, title), [
    "截止：1/12（二） 09:30 前",
    "偏好的下午排不下，改排這個時段",
    "為了趕上截止，排在「寫報告」、「<b>背單字</b>」、「已刪除的任務」前面",
  ]);
});

test("a protected time that moved a block is named with its range", () => {
  const moved = block(at(11, 12, 10), at(11, 14, 5), {
    reasons: [
      { type: "protected", name: "<b>午餐</b>", startMin: 690, endMin: 810, keepMin: 40 },
      { type: "protected", name: "", startMin: 720, endMin: 780, keepMin: 60 },
    ],
  });
  assert.deepEqual(reasonTexts(moved, title), [
    "為了保留「<b>午餐</b>」（11:30–13:30 至少留 40 分鐘），改從 12:10 開始",
    "為了保留時間（12:00–13:00 整段不排），改從 12:10 開始",
  ]);
});

test("shortfalls say what is missing and why", () => {
  assert.equal(
    shortfallText({ taskId: 1, placed: 3, missing: 2, byDeadline: true }, title),
    "「讀論文」截止前有 2 輪排不下（已排 3 輪）",
  );
  assert.equal(
    shortfallText({ taskId: 2, placed: 0, missing: 5, byDeadline: false }, title),
    "「寫報告」未來 14 天內有 5 輪排不下",
  );
});

test("proposal errors have their own words; others fall back", () => {
  assert.match(proposalErrorText({ type: "stale" }), /重新排/);
  assert.match(proposalErrorText({ type: "noProposal" }), /失效/);
  assert.equal(proposalErrorText({ type: "invalidSelection" }), "請至少勾選一個時段。");
  assert.equal(proposalErrorText({ type: "storage", message: "x" }), "存檔失敗，請再試一次");
});

test("a confirmed block reads as the plan, noting a finished task", () => {
  const p = {
    id: 1,
    taskId: 1,
    title: "讀論文",
    startMs: at(11, 19),
    endMs: at(11, 20, 55),
    rounds: 2,
    taskDone: false,
  };
  assert.equal(plannedText(p), "讀論文\n1/11（一） 19:00–20:55・2 輪\n已確認的計畫");
  assert.equal(
    plannedText({ ...p, taskDone: true, endMs: at(12, 0, 30) }),
    "讀論文\n1/11（一） 19:00–00:30（到隔天）・2 輪\n已確認的計畫（任務已完成）",
  );
});

test("confirmed blocks share the week's lanes with events", () => {
  const monday = new Date(2027, 0, 11);
  const event = { allDay: false, startMs: at(11, 19), endMs: at(11, 21), title: "上課" };
  const plan = planItem({
    id: 1,
    taskId: 1,
    title: "讀論文",
    startMs: at(11, 20),
    endMs: at(11, 22),
    rounds: 2,
    taskDone: false,
  });
  const segs = timedSegments<typeof event | typeof plan>([event, plan], monday);
  assert.deepEqual(
    segs.map((s) => ["plan" in s.event, s.day, s.lane, s.lanes]),
    [
      [false, 0, 0, 2],
      [true, 0, 1, 2],
    ],
  );
});

test("a confirmed block can be deleted until it ends", () => {
  const b = { endMs: at(11, 20, 0) };
  assert.equal(deleteRefusal(b, at(11, 19, 0)), null); // still to come or under way
  assert.equal(deleteRefusal(b, at(11, 20, 0) - 1), null);
  assert.equal(deleteRefusal(b, at(11, 20, 0)), BLOCK_ENDED);
  assert.equal(BLOCK_ENDED, "已經結束的時段不能刪除。");
  assert.equal(proposalErrorText({ type: "blockEnded" }), BLOCK_ENDED);
  assert.equal(proposalErrorText({ type: "unknownBlock" }), "找不到這個時段，可能已經刪除。");
  // The question says what stays and what happens to the rounds.
  assert.equal(DELETE_BLOCK.title, "刪除這個計畫時段？");
  assert.match(DELETE_BLOCK.text, /任務和進度不變/);
  assert.match(DELETE_BLOCK.text, /幫我排.*重新安排這段的輪數/);
});
