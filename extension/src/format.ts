// Text for the blocked page. Pure, tested with Node (`npm test`).
// Same wording as the app's intercept window.

export type TimeWindow = { startMin: number; endMin: number };
export type DayRule = { kind: "unrestricted" } | { kind: "windows"; windows: TimeWindow[] };

const pad = (n: number) => String(n).padStart(2, "0");
export const clock = (d: Date) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;
const hm = (m: number) => `${pad(Math.floor(m / 60))}:${pad(m % 60)}`;

/** "18:00–24:00、12:00–13:00", or a whole-day phrase. */
export function describeDay(rule: DayRule): string {
  if (rule.kind === "unrestricted") return "不限時段";
  if (!rule.windows.length) return "整天不開放";
  return rule.windows
    .map((w) => `${hm(w.startMin)}–${hm(w.endMin)}${w.endMin <= w.startMin ? "（到隔天）" : ""}`)
    .join("、");
}

/** "今天 18:00", "明天 18:00", or "1/6（週一）18:00", relative to `now`. */
export function when(ms: number, now: Date = new Date()): string {
  const d = new Date(ms);
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((day(d) - day(now)) / 86_400_000);
  if (days === 0) return `今天 ${clock(d)}`;
  if (days === 1) return `明天 ${clock(d)}`;
  return `${d.getMonth() + 1}/${d.getDate()}（週${"日一二三四五六"[d.getDay()]}）${clock(d)}`;
}

export function reasonText(focus: boolean, hours: boolean): string {
  if (focus && hours) return "目前正在專注，也不在開放時段。兩項限制都解除後才能開啟。";
  if (focus) return "這個網站在專注時會封鎖。請在這一輪結束後再試。";
  if (hours) return "目前不在開放時段。";
  return "現在可以開啟了。";
}

/** "4:59" or "9 秒". */
export function remaining(ms: number): string {
  const s = Math.ceil(Math.max(0, ms) / 1000);
  return s >= 60 ? `${Math.floor(s / 60)}:${pad(s % 60)}` : `${s} 秒`;
}
