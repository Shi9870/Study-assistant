// Pure helpers for the calendar window: weeks, laying out events, the own
// event form and messages. No DOM and no Tauri, so they run under node --test.

import { cleanText, requiredText } from "./text-model.ts";

export type Category = "busy" | "exam" | "deadline" | "holiday" | "other" | "hidden";

export const CATEGORY_LABEL: Record<Category, string> = {
  busy: "忙碌",
  exam: "考試",
  deadline: "截止日",
  holiday: "假日",
  other: "其他",
  hidden: "隱藏",
};

/** Categories the user can give their own events ("hidden" is for imports). */
export const OWN_CATEGORIES: Category[] = ["busy", "exam", "deadline", "holiday", "other"];
export const RULE_CATEGORIES: Category[] = [...OWN_CATEGORIES, "hidden"];

export type ShownEvent = {
  id: number;
  calendarId: number;
  title: string;
  location: string;
  category: Category;
  takesTime: boolean;
  editable: boolean;
  allDay: boolean;
  startMs: number | null;
  endMs: number | null;
  startDate: string | null;
  endDate: string | null;
};

export type Calendar = {
  id: number;
  name: string;
  importedMs: number;
  events: number;
  manual: boolean;
};

export type SkippedCounts = {
  recurring: number;
  timeZone: number;
  cancelled: number;
  invalid: number;
};

export type Rule = { keyword: string; category: Category };

export type TitleGroup = {
  title: string;
  allDay: boolean;
  count: number;
  category: Category;
  rule: number | null;
};

export const DAY_NAMES = ["一", "二", "三", "四", "五", "六", "日"];
const MINUTE = 60_000;
const DAY_MINUTES = 24 * 60;

// ---- dates (all local) ----

/** Local midnight of the Monday of the week containing `d`. */
export function mondayOf(d: Date): Date {
  const back = (d.getDay() + 6) % 7;
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() - back);
}

export function addDays(d: Date, n: number): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
}

const pad = (n: number) => String(n).padStart(2, "0");

/** YYYY-MM-DD of a local date. */
export function isoDate(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** Local midnight of a YYYY-MM-DD date; null if it is not one. */
export function parseIsoDate(s: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
  if (!m) return null;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  return isoDate(d) === s ? d : null;
}

/** Whole days from local date `a` to local date `b`, ignoring DST. */
function daysBetween(a: Date, b: Date): number {
  const utc = (d: Date) => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate());
  return Math.round((utc(b) - utc(a)) / 86_400_000);
}

/** "2027/1/11 – 1/17", or with the year again when the week crosses it. */
export function weekLabel(monday: Date): string {
  const sunday = addDays(monday, 6);
  const start = `${monday.getFullYear()}/${monday.getMonth() + 1}/${monday.getDate()}`;
  const end =
    sunday.getFullYear() === monday.getFullYear()
      ? `${sunday.getMonth() + 1}/${sunday.getDate()}`
      : `${sunday.getFullYear()}/${sunday.getMonth() + 1}/${sunday.getDate()}`;
  return `${start} – ${end}`;
}

/** "HH:MM" of an instant, in local time. */
export function clockTime(ms: number): string {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

// ---- timed events in the week grid ----

/** What the week grid lays out: calendar events and planned blocks. */
export type Timed = { allDay: boolean; startMs: number | null; endMs: number | null };

export type Segment<T extends Timed = ShownEvent> = {
  event: T;
  /** 0 = Monday. */
  day: number;
  startMin: number;
  endMin: number;
  /** A single instant (a deadline): drawn as a marker. */
  point: boolean;
  lane: number;
  lanes: number;
};

/** Height given to a marker when laying out, so labels do not overlap. */
const POINT_MINUTES = 20;

/**
 * Cuts timed events into one piece per day of the week starting at
 * `monday`, then puts overlapping pieces side by side.
 */
export function timedSegments<T extends Timed>(events: T[], monday: Date): Segment<T>[] {
  const out: Segment<T>[] = [];
  for (let day = 0; day < 7; day++) {
    const dayStart = addDays(monday, day).getTime();
    const dayEnd = addDays(monday, day + 1).getTime();
    const pieces: Segment<T>[] = [];
    for (const event of events) {
      if (event.allDay || event.startMs === null || event.endMs === null) continue;
      const point = event.endMs <= event.startMs;
      const inDay = point
        ? event.startMs >= dayStart && event.startMs < dayEnd
        : event.startMs < dayEnd && event.endMs > dayStart;
      if (!inDay) continue;
      const startMin = (Math.max(event.startMs, dayStart) - dayStart) / MINUTE;
      const endMin = point
        ? startMin
        : Math.min((Math.min(event.endMs, dayEnd) - dayStart) / MINUTE, DAY_MINUTES);
      pieces.push({ event, day, startMin, endMin, point, lane: 0, lanes: 1 });
    }
    out.push(...layOut(pieces));
  }
  return out;
}

/** Greedy lanes; every piece of an overlapping cluster gets the same width. */
function layOut<T extends Timed>(pieces: Segment<T>[]): Segment<T>[] {
  const end = (s: Segment<T>) => Math.max(s.endMin, s.startMin + (s.point ? POINT_MINUTES : 1));
  pieces.sort((a, b) => a.startMin - b.startMin || end(b) - end(a));
  let cluster: Segment<T>[] = [];
  let laneEnds: number[] = [];
  let clusterEnd = -1;
  const close = () => {
    for (const s of cluster) s.lanes = laneEnds.length;
    cluster = [];
    laneEnds = [];
  };
  for (const s of pieces) {
    if (s.startMin >= clusterEnd) close();
    let lane = laneEnds.findIndex((e) => e <= s.startMin);
    if (lane === -1) {
      lane = laneEnds.length;
      laneEnds.push(0);
    }
    laneEnds[lane] = end(s);
    s.lane = lane;
    cluster.push(s);
    clusterEnd = Math.max(clusterEnd, end(s));
  }
  close();
  return pieces;
}

/** The hours to draw: 8 to 22, widened to fit every piece. */
export function hourRange(segments: Segment<Timed>[], from = 8, to = 22): [number, number] {
  let lo = from;
  let hi = to;
  for (const s of segments) {
    lo = Math.min(lo, Math.floor(s.startMin / 60));
    hi = Math.max(hi, Math.ceil((s.point ? s.startMin + POINT_MINUTES : s.endMin) / 60));
  }
  return [Math.max(0, lo), Math.min(24, hi)];
}

// ---- drawing the pieces ----

/** Pixels per hour in the week grid. */
export const PX_PER_HOUR = 48;

/** The surface left between a block and the next one. */
const GAP_PX = 2;
/** A block too short to see is still drawn this tall, if there is room. */
const SLIVER_PX = 3;

/**
 * What a block shows at its height. The heights match calendar.css:
 * 12px text, 1px padding and a 1px border on each side of a planned block.
 * - tall: title, time and place (three 14.4px lines)
 * - two: title and time (two 14.4px lines)
 * - one: "10:55 title" (one 12px line, no padding)
 * - bar: colour only
 */
export type Fit = "tall" | "two" | "one" | "bar";
export const FIT_MIN_PX: Record<Exclude<Fit, "bar">, number> = { tall: 48, two: 33, one: 14 };

export function fitFor(heightPx: number): Fit {
  if (heightPx >= FIT_MIN_PX.tall) return "tall";
  if (heightPx >= FIT_MIN_PX.two) return "two";
  if (heightPx >= FIT_MIN_PX.one) return "one";
  return "bar";
}

/** Where a piece is drawn. A marker has no height of its own here. */
export type Box = { top: number; height: number | null; fit: Fit | null };

/**
 * Boxes for `segs`, in the same order. Tops follow the clock exactly. A
 * block is as tall as its time less a small gap; a very short one becomes
 * a thin bar, but never reaches anything that starts after it in the same
 * column space, so nothing is drawn over its neighbour. The lanes are the
 * ones timedSegments chose.
 */
export function boxes<T extends Timed>(
  segs: Segment<T>[],
  firstHour: number,
  pxPerHour = PX_PER_HOUR,
): Box[] {
  const px = (min: number) => ((min - firstHour * 60) / 60) * pxPerHour;
  const side = (s: Segment<T>) => [s.lane / s.lanes, (s.lane + 1) / s.lanes];
  return segs.map((s) => {
    const top = px(s.startMin);
    if (s.point) return { top, height: null, fit: null };
    const [lo, hi] = side(s);
    let room = Infinity;
    for (const t of segs) {
      if (t === s || t.day !== s.day || t.startMin < s.startMin) continue;
      const [tlo, thi] = side(t);
      if (tlo < hi && lo < thi) room = Math.min(room, px(t.startMin) - top - 1);
    }
    const real = ((s.endMin - s.startMin) / 60) * pxPerHour;
    const height = Math.max(0, Math.min(Math.max(real - GAP_PX, SLIVER_PX), room));
    return { top, height, fit: fitFor(height) };
  });
}

// ---- all-day events ----

export type AllDayBar = {
  event: ShownEvent;
  /** First column (0 = Monday) and the column after the last. */
  startCol: number;
  endCol: number;
  row: number;
  /** It started before this week, or goes on after it. */
  continuesBefore: boolean;
  continuesAfter: boolean;
};

export function allDayBars(events: ShownEvent[], monday: Date): AllDayBar[] {
  const bars: AllDayBar[] = [];
  for (const event of events) {
    if (!event.allDay || !event.startDate || !event.endDate) continue;
    const start = parseIsoDate(event.startDate);
    const end = parseIsoDate(event.endDate);
    if (!start || !end) continue;
    const s = daysBetween(monday, start);
    const e = daysBetween(monday, end);
    if (e <= 0 || s >= 7) continue;
    bars.push({
      event,
      startCol: Math.max(0, s),
      endCol: Math.min(7, e),
      row: 0,
      continuesBefore: s < 0,
      continuesAfter: e > 7,
    });
  }
  bars.sort((a, b) => a.startCol - b.startCol || b.endCol - a.endCol);
  const rowEnds: number[] = [];
  for (const bar of bars) {
    let row = rowEnds.findIndex((end) => end <= bar.startCol);
    if (row === -1) {
      row = rowEnds.length;
      rowEnds.push(0);
    }
    rowEnds[row] = bar.endCol;
    bar.row = row;
  }
  return bars;
}

// ---- the own event form ----

/** The app's limits, in code points (see text-model.ts). */
export const MAX_EVENT_TITLE = 100;
export const MAX_EVENT_LOCATION = 100;

export type OwnForm = {
  title: string;
  location: string;
  category: Category;
  allDay: boolean;
  /** YYYY-MM-DD */
  date: string;
  /** HH:MM, for timed events. */
  startTime: string;
  endTime: string;
  /** YYYY-MM-DD, inclusive, for all-day events. */
  endDate: string;
};

export type OwnPayload = {
  title: string;
  location: string;
  category: Category;
  allDay: boolean;
  startMs?: number;
  endMs?: number;
  startDate?: string;
  endDate?: string;
};

function atTime(date: Date, time: string): Date | null {
  const m = /^(\d{2}):(\d{2})$/.exec(time);
  if (!m || Number(m[1]) > 23 || Number(m[2]) > 59) return null;
  return new Date(date.getFullYear(), date.getMonth(), date.getDate(), Number(m[1]), Number(m[2]));
}

/**
 * Turns the form into what the app stores. A timed event whose end time is
 * not after its start ends the next day; a deadline is a single instant.
 * The app checks everything again.
 */
export function ownPayload(f: OwnForm): { ok: OwnPayload; overnight: boolean } | { error: string } {
  const checked = requiredText(f.title, MAX_EVENT_TITLE);
  if ("error" in checked) {
    return {
      error: checked.error === "empty" ? "請輸入標題" : `標題最多 ${MAX_EVENT_TITLE} 字`,
    };
  }
  const title = checked.ok;
  const location = cleanText(f.location, MAX_EVENT_LOCATION);
  if (location === null) return { error: `地點最多 ${MAX_EVENT_LOCATION} 字` };
  const date = parseIsoDate(f.date);
  if (!date) return { error: "請選擇日期" };
  const base = { title, location, category: f.category, allDay: f.allDay };
  if (f.allDay) {
    const last = parseIsoDate(f.endDate || f.date);
    if (!last) return { error: "請選擇結束日期" };
    if (last < date) return { error: "結束日期不能早於開始日期" };
    return {
      ok: { ...base, startDate: isoDate(date), endDate: isoDate(addDays(last, 1)) },
      overnight: false,
    };
  }
  const start = atTime(date, f.startTime);
  if (!start) return { error: "請選擇開始時間" };
  if (f.category === "deadline") {
    return { ok: { ...base, startMs: start.getTime(), endMs: start.getTime() }, overnight: false };
  }
  let end = atTime(date, f.endTime);
  if (!end) return { error: "請選擇結束時間" };
  const overnight = end <= start;
  if (overnight) end = atTime(addDays(date, 1), f.endTime)!;
  return { ok: { ...base, startMs: start.getTime(), endMs: end.getTime() }, overnight };
}

/** The form for an existing event, or a new one on `day` at `hour`. */
export function formFor(e: ShownEvent | null, day: Date, hour = 19): OwnForm {
  if (!e) {
    const h = Math.min(Math.max(hour, 0), 22);
    return {
      title: "",
      location: "",
      category: "busy",
      allDay: false,
      date: isoDate(day),
      startTime: `${pad(h)}:00`,
      endTime: `${pad(h + 1)}:00`,
      endDate: isoDate(day),
    };
  }
  if (e.allDay && e.startDate && e.endDate) {
    const end = parseIsoDate(e.endDate);
    return {
      title: e.title,
      location: e.location,
      category: e.category,
      allDay: true,
      date: e.startDate,
      startTime: "19:00",
      endTime: "20:00",
      endDate: end ? isoDate(addDays(end, -1)) : e.startDate,
    };
  }
  const start = new Date(e.startMs ?? 0);
  return {
    title: e.title,
    location: e.location,
    category: e.category,
    allDay: false,
    date: isoDate(start),
    startTime: clockTime(start.getTime()),
    endTime: clockTime(e.endMs ?? start.getTime()),
    endDate: isoDate(start),
  };
}

// ---- messages ----

export function skippedText(s: SkippedCounts): string {
  const parts = [
    [s.recurring, "每週重複等重複規則"],
    [s.timeZone, "指定時區"],
    [s.cancelled, "已取消"],
    [s.invalid, "格式不對"],
  ]
    .filter(([n]) => (n as number) > 0)
    .map(([n, why]) => `${why} ${n} 筆`);
  if (parts.length === 0) return "";
  const total = s.recurring + s.timeZone + s.cancelled + s.invalid;
  return `略過 ${total} 筆（${parts.join("、")}）`;
}

type AppError = { type?: string; [k: string]: unknown };

export function errorText(err: unknown): string {
  const e = (err ?? {}) as AppError;
  switch (e.type) {
    case "tooLarge":
      return `檔案太大，上限 ${e.maxMb} MB`;
    case "notCalendar":
      return "這不是行事曆檔（.ics）";
    case "unreadable":
      return "無法讀取這個檔案";
    case "unknownCalendar":
      return "找不到這個行事曆，可能已經刪除";
    case "invalidDate":
      return "日期格式不對";
    case "invalidTitle":
      return `請輸入標題（最多 ${e.max} 字）`;
    case "locationTooLong":
      return `地點最多 ${e.max} 字`;
    case "invalidTime":
      return `時間不對：結束要晚於開始，最長 ${e.maxDays} 天`;
    case "invalidCategory":
      return "自己的行程不能設成「隱藏」";
    case "notEditable":
      return "匯入的行程不能在這裡修改，請在原本的行事曆改好後重新匯入";
    case "tooMany":
      return `規則最多 ${e.max} 條`;
    case "emptyKeyword":
      return `第 ${Number(e.index) + 1} 條規則還沒有關鍵字`;
    case "keywordTooLong":
      return `第 ${Number(e.index) + 1} 條規則的關鍵字太長（最多 ${e.max} 字）`;
    case "storage":
      return "存檔失敗，請再試一次";
    default:
      return typeof err === "string" ? err : "發生錯誤，請再試一次";
  }
}

/** "依第 2 條規則" or "沒有命中規則（預設）". */
export function ruleText(g: TitleGroup): string {
  return g.rule === null ? "沒有命中規則（預設）" : `依第 ${g.rule + 1} 條規則`;
}
