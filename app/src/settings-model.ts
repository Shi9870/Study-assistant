// The settings window's categories, its form values, and the checks done
// before saving. No DOM here, so it is tested on its own.
import { parseIdleMinutes } from "./away.ts";
import { fmt, parseDuration } from "./local-prefs.ts";
import type { TimerConfig } from "./profiles-ui.ts";

export type CategoryId =
  "timer" | "alerts" | "idle" | "hotkeys" | "blocking" | "phone" | "sprite" | "privacy";

/** Left-hand list, in order. `instant`: its switches apply at once, no 套用. */
export const CATEGORIES: { id: CategoryId; label: string; instant: boolean }[] = [
  { id: "timer", label: "計時", instant: false },
  { id: "alerts", label: "提醒", instant: false },
  { id: "idle", label: "離開與閒置", instant: false },
  { id: "hotkeys", label: "快捷鍵", instant: true },
  { id: "blocking", label: "封鎖", instant: true },
  { id: "phone", label: "手機提醒", instant: true },
  { id: "sprite", label: "桌面小精靈", instant: true },
  { id: "privacy", label: "隱私權限", instant: true },
];

/** What the 計時, 提醒 and 離開與閒置 pages hold, as typed. */
export type Values = {
  focus: string;
  short: string;
  long: string;
  every: string;
  auto: boolean;
  raise: boolean;
  toast: boolean;
  sound: boolean;
  volume: string;
  idle: string;
  keepAwake: boolean;
};

export const TIMER_FIELDS = ["focus", "short", "long", "every", "auto"] as const;

export function timerValues(t: TimerConfig): Pick<Values, (typeof TIMER_FIELDS)[number]> {
  return {
    focus: fmt(t.focusMs),
    short: fmt(t.shortBreakMs),
    long: fmt(t.longBreakMs),
    every: String(t.longBreakEvery),
    auto: t.autoStartFocus,
  };
}

/** Fields that differ from what was last saved. */
export function changedFields(saved: Values, now: Values): (keyof Values)[] {
  return (Object.keys(saved) as (keyof Values)[]).filter((k) => saved[k] !== now[k]);
}

export type Checked =
  | { ok: true; timer: TimerConfig; idle: number; volume: number }
  | { ok: false; page: CategoryId; message: string };

/** Checks every page before saving; on a problem, names the page to show. */
export function check(v: Values): Checked {
  let timer: TimerConfig;
  try {
    timer = {
      focusMs: parseDuration(v.focus),
      shortBreakMs: parseDuration(v.short),
      longBreakMs: parseDuration(v.long),
      longBreakEvery: Number(v.every),
      autoStartFocus: v.auto,
    };
  } catch {
    return { ok: false, page: "timer", message: "請用「分:秒」輸入時間，範圍為 0:05 到 240:00。" };
  }
  if (!/^\d{1,2}$/.test(v.every.trim()) || timer.longBreakEvery < 1 || timer.longBreakEvery > 12) {
    return { ok: false, page: "timer", message: "長休息間隔請填 1 到 12 輪。" };
  }
  const idle = parseIdleMinutes(v.idle);
  if (idle === null) return { ok: false, page: "idle", message: "閒置時間請填 1 到 60 分鐘。" };
  const volume = Math.min(1, Math.max(0, Number(v.volume) || 0));
  return { ok: true, timer, idle, volume };
}
