// Pure helpers for planning in the calendar window: tasks, the planning
// settings and their messages. No DOM and no Tauri, so they run under
// node --test. The app checks everything again.

import { DAY_NAMES, errorText, parseIsoDate } from "./calendar-model.ts";
import { cleanText, requiredText } from "./text-model.ts";
import { progressText } from "./progress-model.ts";

export type Priority = "low" | "medium" | "high";
export type Preferred = "morning" | "afternoon" | "evening";

export const PRIORITY_LABEL: Record<Priority, string> = { low: "低", medium: "中", high: "高" };
export const PRIORITIES: Priority[] = ["high", "medium", "low"];
export const PREFERRED_LABEL: Record<Preferred, string> = {
  morning: "上午（12:00 前）",
  afternoon: "下午（12:00–18:00）",
  evening: "晚上（18:00 後）",
};
export const PREFERREDS: Preferred[] = ["morning", "afternoon", "evening"];
export const MAX_TITLE = 100;
export const MAX_ROUNDS = 100;

export type Task = {
  id: number;
  title: string;
  rounds: number;
  priority: Priority;
  deadlineDate: string | null;
  deadlineTime: string | null;
  profileId: number | null;
  preferred: Preferred | null;
  createdMs: number;
  doneMs: number | null;
};

export type TaskInput = {
  title: string;
  rounds: number;
  priority: Priority;
  deadlineDate: string | null;
  deadlineTime: string | null;
  profileId: number | null;
  preferred: Preferred | null;
};

/** The task dialog's fields, as the inputs hold them. */
export type TaskForm = {
  title: string;
  rounds: string;
  priority: Priority;
  /** YYYY-MM-DD or "". */
  deadlineDate: string;
  /** HH:MM or "". */
  deadlineTime: string;
  /** A profile id, or "" for none. */
  profileId: string;
  preferred: Preferred | "";
};

export function formForTask(t: Task | null): TaskForm {
  return {
    title: t?.title ?? "",
    rounds: String(t?.rounds ?? 2),
    priority: t?.priority ?? "medium",
    deadlineDate: t?.deadlineDate ?? "",
    deadlineTime: t?.deadlineTime ?? "",
    profileId: t?.profileId === null || t?.profileId === undefined ? "" : String(t.profileId),
    preferred: t?.preferred ?? "",
  };
}

export function taskPayload(f: TaskForm): { ok: TaskInput } | { error: string } {
  const checked = requiredText(f.title, MAX_TITLE);
  if ("error" in checked) {
    return { error: checked.error === "empty" ? "請輸入標題" : `標題最多 ${MAX_TITLE} 字` };
  }
  const title = checked.ok;
  const rounds = Number(f.rounds);
  if (!Number.isInteger(rounds) || rounds < 1 || rounds > MAX_ROUNDS) {
    return { error: `預估輪數請填 1 到 ${MAX_ROUNDS}` };
  }
  const date = f.deadlineDate.trim();
  const time = f.deadlineTime.trim();
  if (date && !parseIsoDate(date)) return { error: "請輸入有效的截止日期" };
  if (time && !date) return { error: "有填截止時間時，請一併填寫日期" };
  if (time && !/^([01]\d|2[0-3]):[0-5]\d$/.test(time))
    return { error: "請輸入有效的截止時間（如 18:30）" };
  return {
    ok: {
      title,
      rounds,
      priority: f.priority,
      deadlineDate: date || null,
      deadlineTime: date && time ? time : null,
      profileId: f.profileId === "" ? null : Number(f.profileId),
      preferred: f.preferred === "" ? null : f.preferred,
    },
  };
}

/** "1/20（三）" */
export function shortDate(iso: string): string {
  const d = parseIsoDate(iso);
  return d ? `${d.getMonth() + 1}/${d.getDate()}（${DAY_NAMES[(d.getDay() + 6) % 7]}）` : iso;
}

/** The deadline as an instant: the end of the day when no time is given. */
function deadlineMs(t: Task): number | null {
  const d = t.deadlineDate ? parseIsoDate(t.deadlineDate) : null;
  if (!d) return null;
  if (!t.deadlineTime) return d.getTime() + 24 * 3_600_000 - 1;
  const [h, m] = t.deadlineTime.split(":").map(Number);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate(), h, m).getTime();
}

/**
 * "已完成 1／3 輪・高・截止 1/20（三）23:59・晚上・考試週", noting a missed
 * deadline; "3 輪・…" when the progress is not known.
 */
export function taskMeta(
  t: Task,
  profileName: (id: number) => string | null,
  nowMs: number,
  completed?: number,
) {
  const rounds = completed === undefined ? `${t.rounds} 輪` : progressText(completed, t.rounds);
  const parts = [rounds, `${PRIORITY_LABEL[t.priority]}優先`];
  if (t.deadlineDate) {
    const due = deadlineMs(t);
    const late = t.doneMs === null && due !== null && due < nowMs;
    const when = `${shortDate(t.deadlineDate)}${t.deadlineTime ? ` ${t.deadlineTime}` : ""}`;
    parts.push(late ? `已過截止 ${when}` : `截止 ${when}`);
  }
  if (t.preferred) parts.push(PREFERRED_LABEL[t.preferred].replace(/（.*）/, ""));
  if (t.profileId !== null) {
    const name = profileName(t.profileId);
    if (name) parts.push(name);
  }
  return parts.join("・");
}

// ---- planning settings ----

export type TimeWindow = { startMin: number; endMin: number };
export type Availability = { weekday: TimeWindow[]; dayOff: TimeWindow[] };
export type Prefs = {
  dailyMaxRounds: number;
  gapMin: number;
  /** Minutes kept free before and after a calendar event that takes time. */
  eventBufferMin: number;
  blockMaxRounds: number;
  minFreeMin: number;
  /** The shortest block in minutes, its breaks included; 0 is no minimum. */
  minBlockMin: number;
};
export type Exception = { date: string; windows: TimeWindow[] };
export type ProtectedDays = "every" | "weekday" | "dayOff";
/** Time kept for something else, such as lunch: at least `keepMin` minutes
 * in one piece within the range are left unplanned. */
export type Protected = {
  name: string;
  days: ProtectedDays;
  startMin: number;
  endMin: number;
  keepMin: number;
};
export type PlanSettings = {
  availability: Availability;
  prefs: Prefs;
  protected: Protected[];
  exceptions: Exception[];
};

export type PrefField = { key: keyof Prefs; label: string; unit: string; min: number; max: number };

/** The same ranges the app checks. */
export const PREF_FIELDS: PrefField[] = [
  { key: "dailyMaxRounds", label: "每天最多", unit: "輪", min: 1, max: 24 },
  { key: "gapMin", label: "讀書時段之間至少間隔", unit: "分鐘", min: 0, max: 120 },
  { key: "eventBufferMin", label: "行程前後緩衝", unit: "分鐘", min: 0, max: 120 },
  { key: "blockMaxRounds", label: "連續最多", unit: "輪", min: 1, max: 12 },
  { key: "minFreeMin", label: "每天至少保留自由時間", unit: "分鐘", min: 0, max: 720 },
  { key: "minBlockMin", label: "每段至少", unit: "分鐘", min: 0, max: 240 },
];

/** Whether two sets of preferences differ in any field. */
export function prefsDiffer(a: Prefs, b: Prefs): boolean {
  return PREF_FIELDS.some((f) => a[f.key] !== b[f.key]);
}

export function prefsPayload(
  values: Record<keyof Prefs, string>,
): { ok: Prefs } | { error: string } {
  const out = {} as Prefs;
  for (const f of PREF_FIELDS) {
    const raw = values[f.key].trim();
    const n = Number(raw);
    if (raw === "" || !Number.isInteger(n) || n < f.min || n > f.max) {
      return { error: `「${f.label}」請填 ${f.min} 到 ${f.max} ${f.unit}` };
    }
    out[f.key] = n;
  }
  return { ok: out };
}

const pad = (n: number) => String(n).padStart(2, "0");
const clock = (m: number) => `${pad(Math.floor(m / 60))}:${pad(m % 60)}`;

// ---- protected time ----

/** The same limits the app checks. */
export const MAX_PROTECTED = 6;
export const MAX_PROTECTED_NAME = 20;
export const MIN_KEEP_MIN = 5;

export const PROTECTED_DAYS_LABEL: Record<ProtectedDays, string> = {
  every: "每天",
  weekday: "平日",
  dayOff: "假日",
};

/** The example the 加入午餐範例 button adds. */
export const LUNCH_EXAMPLE: Protected = {
  name: "午餐",
  days: "every",
  startMin: 11 * 60 + 30,
  endMin: 13 * 60 + 30,
  keepMin: 40,
};

/** "11:30–13:30 至少留 40 分鐘", or "12:00–13:00 整段不排". */
export function keptText(p: Pick<Protected, "startMin" | "endMin" | "keepMin">): string {
  const range = `${clock(p.startMin)}–${clock(p.endMin)}`;
  return p.keepMin === p.endMin - p.startMin
    ? `${range} 整段不排`
    : `${range} 至少留 ${p.keepMin} 分鐘`;
}

/** "午餐：每天 11:30–13:30 至少留 40 分鐘"; no name, no prefix. */
export function protectedText(p: Protected): string {
  const rule = `${PROTECTED_DAYS_LABEL[p.days]} ${keptText(p)}`;
  return p.name ? `${p.name}：${rule}` : rule;
}

export type ProtectedForm = {
  name: string;
  days: string;
  /** HH:MM from a time box; an end of 00:00 is midnight at the day's end. */
  start: string;
  end: string;
  keep: string;
};

const minutesOf = (hhmm: string): number | null => {
  const m = /^(\d{2}):(\d{2})$/.exec(hhmm.trim());
  if (!m) return null;
  const h = Number(m[1]);
  const min = Number(m[2]);
  return h < 24 && min < 60 ? h * 60 + min : null;
};

/** One protected time from the form, checked as the app checks it. */
export function protectedPayload(f: ProtectedForm): { ok: Protected } | { error: string } {
  const name = cleanText(f.name, MAX_PROTECTED_NAME);
  if (name === null) return { error: `名稱最多 ${MAX_PROTECTED_NAME} 字` };
  if (!Object.keys(PROTECTED_DAYS_LABEL).includes(f.days)) return { error: "請選擇適用的日子" };
  const startMin = minutesOf(f.start);
  const end = minutesOf(f.end);
  if (startMin === null || end === null) return { error: "請填開始和結束時間" };
  const endMin = end === 0 ? 24 * 60 : end;
  if (endMin <= startMin) return { error: "結束要晚於開始，不能跨過午夜" };
  const length = endMin - startMin;
  const keep = f.keep.trim();
  const keepMin = Number(keep);
  if (keep === "" || !Number.isInteger(keepMin) || keepMin < MIN_KEEP_MIN || keepMin > length) {
    return { error: `至少留的時間請填 ${MIN_KEEP_MIN} 到 ${length} 分鐘` };
  }
  return { ok: { name, days: f.days as ProtectedDays, startMin, endMin, keepMin } };
}

/** The form's values for a protected time. */
export function protectedForm(p: Protected): ProtectedForm {
  return {
    name: p.name,
    days: p.days,
    start: clock(p.startMin),
    end: clock(p.endMin % (24 * 60)),
    keep: String(p.keepMin),
  };
}

/** "1/20（三）這天不排" or "1/21（四）10:00–12:00、22:00–01:00（到隔天）" */
export function exceptionText(e: Exception): string {
  if (!e.windows.length) return `${shortDate(e.date)}這天不排`;
  const ws = e.windows.map(
    (w) => `${clock(w.startMin)}–${clock(w.endMin)}${w.endMin <= w.startMin ? "（到隔天）" : ""}`,
  );
  return `${shortDate(e.date)}${ws.join("、")}`;
}

type AppError = { type?: string; [k: string]: unknown };

const PREF_LABEL = Object.fromEntries(PREF_FIELDS.map((f) => [f.key, f.label]));

export function planErrorText(err: unknown): string {
  const e = (err ?? {}) as AppError;
  switch (e.type) {
    case "invalidRounds":
      return `預估輪數請填 1 到 ${e.max}`;
    case "invalidDeadline":
      return "請檢查截止日期和時間";
    case "unknownProfile":
      return "找不到這個專注設定檔，可能已經刪除";
    case "unknownTask":
      return "找不到這個任務，可能已經刪除";
    case "invalidWindows":
      return "開始和結束時間不能相同。同一天的時段不能重疊";
    case "tooManyWindows":
      return `一天最多 ${e.max} 個時段`;
    case "outOfRange":
      return `「${PREF_LABEL[String(e.field)] ?? String(e.field)}」請填 ${e.min} 到 ${e.max}`;
    case "tooManyProtected":
      return `保留時間最多 ${e.max} 條`;
    case "invalidProtected":
      return `保留時間不能跨午夜。結束須晚於開始，請在這段時間內至少留 ${e.minKeep} 分鐘`;
    case "protectedNameTooLong":
      return `保留時間的名稱最多 ${e.max} 字`;
    case "invalidDate":
      return typeof e.maxDays === "number"
        ? `日期要在今天到 ${e.maxDays} 天後之間`
        : errorText(err);
    default:
      return errorText(err);
  }
}
