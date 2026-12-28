import { test } from "node:test";
import assert from "node:assert/strict";
import {
  type ShownEvent,
  addDays,
  allDayBars,
  errorText,
  formFor,
  hourRange,
  isoDate,
  mondayOf,
  ownPayload,
  parseIsoDate,
  ruleText,
  skippedText,
  timedSegments,
  weekLabel,
} from "../src/calendar-model.ts";

// Everything is local time, like the app.
const at = (y: number, m: number, d: number, h = 0, min = 0) =>
  new Date(y, m - 1, d, h, min).getTime();
const MONDAY = new Date(2027, 0, 11); // Monday 11 January 2027

function timed(
  id: number,
  start: number,
  end: number,
  extra: Partial<ShownEvent> = {},
): ShownEvent {
  return {
    id,
    calendarId: 1,
    title: `e${id}`,
    location: "",
    category: "busy",
    takesTime: true,
    editable: false,
    allDay: false,
    startMs: start,
    endMs: end,
    startDate: null,
    endDate: null,
    ...extra,
  };
}

function allDay(id: number, start: string, end: string): ShownEvent {
  return {
    ...timed(id, 0, 0),
    allDay: true,
    startMs: null,
    endMs: null,
    startDate: start,
    endDate: end,
    category: "holiday",
    takesTime: false,
  };
}

test("weeks start on Monday at local midnight", () => {
  assert.equal(isoDate(mondayOf(new Date(2027, 0, 11, 15))), "2027-01-11");
  assert.equal(isoDate(mondayOf(new Date(2027, 0, 17, 23, 59))), "2027-01-11");
  assert.equal(isoDate(mondayOf(new Date(2027, 0, 18))), "2027-01-18");
  assert.equal(isoDate(addDays(MONDAY, 7)), "2027-01-18");
  assert.equal(weekLabel(MONDAY), "2027/1/11 – 1/17");
  assert.equal(weekLabel(new Date(2026, 11, 28)), "2026/12/28 – 2027/1/3");
});

test("dates are parsed strictly", () => {
  assert.equal(parseIsoDate("2027-01-11")?.getDate(), 11);
  assert.equal(parseIsoDate("2027-02-30"), null);
  assert.equal(parseIsoDate("2027/01/11"), null);
  assert.equal(parseIsoDate(""), null);
});

test("timed events are cut per day and clipped to the week", () => {
  const segs = timedSegments(
    [
      timed(1, at(2027, 1, 11, 8), at(2027, 1, 11, 10)),
      // Overnight from Tuesday into Wednesday: two pieces.
      timed(2, at(2027, 1, 12, 22), at(2027, 1, 13, 2)),
      // Started the Sunday before: only Monday's part.
      timed(3, at(2027, 1, 10, 23), at(2027, 1, 11, 1)),
      // Next week: none.
      timed(4, at(2027, 1, 18, 8), at(2027, 1, 18, 9)),
    ],
    MONDAY,
  );
  const got = segs.map((s) => [s.event.id, s.day, s.startMin, s.endMin]);
  assert.deepEqual(got, [
    [3, 0, 0, 60],
    [1, 0, 480, 600],
    [2, 1, 1320, 1440],
    [2, 2, 0, 120],
  ]);
});

test("a deadline is a marker on its day", () => {
  const segs = timedSegments(
    [timed(1, at(2027, 1, 15, 23, 59), at(2027, 1, 15, 23, 59), { category: "deadline" })],
    MONDAY,
  );
  assert.equal(segs.length, 1);
  assert.equal(segs[0].point, true);
  assert.equal(segs[0].day, 4);
  assert.equal(segs[0].startMin, 23 * 60 + 59);
});

test("overlapping events share the width, separate ones keep it", () => {
  const segs = timedSegments(
    [
      timed(1, at(2027, 1, 11, 9), at(2027, 1, 11, 11)),
      timed(2, at(2027, 1, 11, 10), at(2027, 1, 11, 12)),
      timed(3, at(2027, 1, 11, 11), at(2027, 1, 11, 12)),
      timed(4, at(2027, 1, 11, 14), at(2027, 1, 11, 15)),
    ],
    MONDAY,
  );
  const byId = new Map(segs.map((s) => [s.event.id, s]));
  assert.deepEqual([byId.get(1)!.lane, byId.get(1)!.lanes], [0, 2]);
  assert.deepEqual([byId.get(2)!.lane, byId.get(2)!.lanes], [1, 2]);
  // Starts when 1 ends: reuses its lane.
  assert.deepEqual([byId.get(3)!.lane, byId.get(3)!.lanes], [0, 2]);
  assert.deepEqual([byId.get(4)!.lane, byId.get(4)!.lanes], [0, 1]);
});

test("the hours shown widen to fit the events", () => {
  assert.deepEqual(hourRange([]), [8, 22]);
  const segs = timedSegments(
    [
      timed(1, at(2027, 1, 11, 6, 30), at(2027, 1, 11, 7)),
      timed(2, at(2027, 1, 12, 22), at(2027, 1, 13, 1)),
    ],
    MONDAY,
  );
  assert.deepEqual(hourRange(segs), [0, 24]);
  const early = timedSegments([timed(1, at(2027, 1, 11, 7, 15), at(2027, 1, 11, 8))], MONDAY);
  assert.deepEqual(hourRange(early), [7, 22]);
});

test("all-day events become bars, stacked when they overlap", () => {
  const bars = allDayBars(
    [
      allDay(1, "2027-01-04", "2027-01-13"), // from last week to Tuesday
      allDay(2, "2027-01-12", "2027-01-13"), // Tuesday only
      allDay(3, "2027-01-15", "2027-01-25"), // Friday into next week
      allDay(4, "2027-01-18", "2027-01-19"), // next week: none
    ],
    MONDAY,
  );
  const got = bars.map((b) => [
    b.event.id,
    b.startCol,
    b.endCol,
    b.row,
    b.continuesBefore,
    b.continuesAfter,
  ]);
  assert.deepEqual(got, [
    [1, 0, 2, 0, true, false],
    [2, 1, 2, 1, false, false],
    [3, 4, 7, 0, false, true],
  ]);
});

const form = {
  title: " Trip ",
  location: "",
  category: "busy" as const,
  allDay: false,
  date: "2027-01-12",
  startTime: "18:00",
  endTime: "22:00",
  endDate: "2027-01-12",
};

test("the form becomes a timed event", () => {
  const r = ownPayload(form);
  assert.ok("ok" in r);
  assert.equal(r.ok.title, "Trip");
  assert.equal(r.ok.startMs, at(2027, 1, 12, 18));
  assert.equal(r.ok.endMs, at(2027, 1, 12, 22));
  assert.equal(r.overnight, false);
});

test("an end time not after the start means the next day", () => {
  const r = ownPayload({ ...form, startTime: "22:00", endTime: "02:00" });
  assert.ok("ok" in r);
  assert.equal(r.ok.endMs, at(2027, 1, 13, 2));
  assert.equal(r.overnight, true);
});

test("a deadline is a single instant", () => {
  const r = ownPayload({ ...form, category: "deadline", startTime: "23:59" });
  assert.ok("ok" in r);
  assert.equal(r.ok.startMs, at(2027, 1, 12, 23, 59));
  assert.equal(r.ok.endMs, r.ok.startMs);
});

test("all-day: the last day is inclusive in the form, exclusive when stored", () => {
  const r = ownPayload({ ...form, allDay: true, endDate: "2027-01-14" });
  assert.ok("ok" in r);
  assert.equal(r.ok.startDate, "2027-01-12");
  assert.equal(r.ok.endDate, "2027-01-15");
  assert.equal(r.ok.startMs, undefined);
});

test("the form says what is missing or wrong", () => {
  assert.deepEqual(ownPayload({ ...form, title: "  " }), { error: "請輸入標題" });
  assert.deepEqual(ownPayload({ ...form, date: "" }), { error: "請選擇日期" });
  assert.deepEqual(ownPayload({ ...form, startTime: "25:00" }), { error: "請選擇開始時間" });
  assert.deepEqual(ownPayload({ ...form, endTime: "" }), { error: "請選擇結束時間" });
  assert.deepEqual(ownPayload({ ...form, allDay: true, endDate: "2027-01-10" }), {
    error: "結束日期不能早於開始日期",
  });
});

test("editing fills the form back the same way", () => {
  const e = timed(1, at(2027, 1, 12, 18, 30), at(2027, 1, 12, 21), {
    title: "Gym",
    editable: true,
  });
  const f = formFor(e, MONDAY);
  assert.deepEqual(
    [f.date, f.startTime, f.endTime, f.allDay],
    ["2027-01-12", "18:30", "21:00", false],
  );
  const d = formFor(allDay(2, "2027-01-12", "2027-01-15"), MONDAY);
  assert.deepEqual([d.date, d.endDate, d.allDay], ["2027-01-12", "2027-01-14", true]);
  const fresh = formFor(null, MONDAY, 23);
  assert.deepEqual([fresh.startTime, fresh.endTime], ["22:00", "23:00"]);
});

test("skipped events are explained, nothing when none", () => {
  assert.equal(skippedText({ recurring: 0, timeZone: 0, cancelled: 0, invalid: 0 }), "");
  assert.equal(
    skippedText({ recurring: 2, timeZone: 0, cancelled: 1, invalid: 0 }),
    "略過 3 筆（每週重複等重複規則 2 筆、已取消 1 筆）",
  );
});

test("errors from the app read as sentences", () => {
  assert.equal(errorText({ type: "tooLarge", maxMb: 5 }), "檔案太大，上限 5 MB");
  assert.equal(errorText({ type: "emptyKeyword", index: 0 }), "第 1 條規則還沒有關鍵字");
  assert.equal(
    errorText({ type: "invalidTime", maxDays: 14 }),
    "時間不對：結束要晚於開始，最長 14 天",
  );
  assert.equal(errorText("boom"), "boom");
  assert.equal(errorText(null), "發生錯誤，請再試一次");
  assert.equal(
    ruleText({ title: "", allDay: false, count: 1, category: "busy", rule: null }),
    "沒有命中規則（預設）",
  );
  assert.equal(
    ruleText({ title: "", allDay: false, count: 1, category: "exam", rule: 1 }),
    "依第 2 條規則",
  );
});

test("titles and places count code points, cleaned as the app does", () => {
  const ok = (r: ReturnType<typeof ownPayload>) => {
    assert.ok("ok" in r, JSON.stringify(r));
    return r.ok;
  };
  assert.equal(ok(ownPayload({ ...form, title: "🍅".repeat(100) })).title, "🍅".repeat(100));
  assert.deepEqual(ownPayload({ ...form, title: "🍅".repeat(101) }), { error: "標題最多 100 字" });
  assert.equal(ok(ownPayload({ ...form, title: "期末\u{202E}考\n" })).title, "期末考");
  assert.deepEqual(ownPayload({ ...form, title: "\u{2066}\t" }), { error: "請輸入標題" });
  assert.equal(ok(ownPayload({ ...form, location: " 🍅".repeat(50) })).location.length, 149);
  assert.deepEqual(ownPayload({ ...form, location: "🍅".repeat(101) }), {
    error: "地點最多 100 字",
  });
  assert.equal(ok(ownPayload({ ...form, location: "Room \u{2066}A\u{2069}" })).location, "Room A");
});
