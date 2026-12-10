// 週統計: seven bars (time focused per day, Monday first), the week's totals,
// and ← → to look at earlier weeks. Everything is drawn with textContent.

import { invoke } from "@tauri-apps/api/core";
import { setBlocked } from "./blocked.ts";

export type DayStats = {
  date: string;
  focusMs: number;
  completed: number;
  endedEarly: number;
  untimed: number;
  interceptions: number;
  unlocks: number;
};
export type Week = { start: string; days: DayStats[] };

const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

/** "1 小時 20 分", "45 分", "0 分". */
export function formatDuration(ms: number): string {
  const minutes = Math.floor(ms / 60_000);
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  if (h === 0) return `${m} 分`;
  return m === 0 ? `${h} 小時` : `${h} 小時 ${m} 分`;
}

/** "12/7" from "2026-12-07". */
export function shortDate(date: string): string {
  const [, m, d] = date.split("-");
  return `${Number(m)}/${Number(d)}`;
}

export function weekTitle(week: Week): string {
  const days = week.days;
  if (days.length === 0) return "";
  return `${shortDate(days[0].date)} – ${shortDate(days[days.length - 1].date)}`;
}

/** Bar heights in percent of the busiest day; all 0 when nothing was focused. */
export function barHeights(days: DayStats[]): number[] {
  const max = Math.max(0, ...days.map((d) => d.focusMs));
  return days.map((d) => (max === 0 ? 0 : (d.focusMs / max) * 100));
}

export function totals(days: DayStats[]) {
  const sum = (f: (d: DayStats) => number) => days.reduce((n, d) => n + f(d), 0);
  return {
    focusMs: sum((d) => d.focusMs),
    completed: sum((d) => d.completed),
    endedEarly: sum((d) => d.endedEarly),
    untimed: sum((d) => d.untimed),
    interceptions: sum((d) => d.interceptions),
    unlocks: sum((d) => d.unlocks),
  };
}

/** The line under the chart for one day (hover, focus, or the default). */
export function dayLine(day: DayStats, index: number): string {
  const parts = [`週${WEEKDAYS[index]} ${shortDate(day.date)}`, formatDuration(day.focusMs)];
  parts.push(`完成 ${day.completed} 輪`);
  if (day.endedEarly > 0) parts.push(`提早結束 ${day.endedEarly} 輪`);
  return parts.join(" · ");
}

export function untimedNote(untimed: number): string {
  return untimed > 0 ? `其中 ${untimed} 輪是較早的紀錄，當時還沒記下時間，只算進輪數。` : "";
}

/** Today as YYYY-MM-DD in local time. */
function todayDate(): string {
  const t = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `${t.getFullYear()}-${p(t.getMonth() + 1)}-${p(t.getDate())}`;
}

const el = (id: string) => document.getElementById(id) as HTMLElement;

function renderChart(week: Week) {
  const chart = el("stats-chart");
  const line = el("stats-day");
  chart.replaceChildren();
  const heights = barHeights(week.days);
  const today = todayDate();
  const todayIndex = week.days.findIndex((d) => d.date === today);
  const resting = todayIndex >= 0 ? todayIndex : week.days.length - 1;
  const show = (i: number) => (line.textContent = dayLine(week.days[i], i));
  week.days.forEach((day, i) => {
    const col = document.createElement("div");
    col.className = "stats-col";
    col.tabIndex = 0;
    col.setAttribute("role", "img");
    col.setAttribute("aria-label", dayLine(day, i));
    if (day.date === today) col.classList.add("today");
    const plot = document.createElement("div");
    plot.className = "stats-plot";
    const bar = document.createElement("div");
    bar.className = "stats-bar";
    bar.style.height = `${heights[i]}%`;
    // The day's total, shown above the bar on hover or keyboard focus.
    const tip = document.createElement("span");
    tip.className = "stats-tip";
    tip.textContent = formatDuration(day.focusMs);
    bar.append(tip);
    plot.append(bar);
    const label = document.createElement("span");
    label.className = "stats-label";
    label.textContent = WEEKDAYS[i];
    col.append(plot, label);
    col.addEventListener("mouseenter", () => show(i));
    col.addEventListener("focus", () => show(i));
    col.addEventListener("mouseleave", () => show(resting));
    col.addEventListener("blur", () => show(resting));
    chart.append(col);
  });
  if (week.days.length > 0) show(resting);
}

function renderTotals(week: Week) {
  const t = totals(week.days);
  const rows: [string, string][] = [
    ["專注時間", formatDuration(t.focusMs)],
    ["完成", `${t.completed} 輪`],
    ["提早結束", `${t.endedEarly} 輪`],
    ["攔下程式", `${t.interceptions} 次`],
    ["解鎖", `${t.unlocks} 次`],
  ];
  const list = el("stats-totals");
  list.replaceChildren(
    ...rows.map(([name, value]) => {
      const dt = document.createElement("dt");
      dt.textContent = name;
      const dd = document.createElement("dd");
      dd.textContent = value;
      return [dt, dd];
    }).flat(),
  );
  el("stats-note").textContent = untimedNote(t.untimed);
}

let weeksAgo = 0;

async function load() {
  const msg = el("stats-msg");
  msg.textContent = "";
  setBlocked(el("stats-next"), weeksAgo === 0 ? "已經是本週，沒有下一週可以看" : null, (r) => (msg.textContent = r));
  try {
    const week = await invoke<Week>("stats_week", { weeksAgo });
    el("stats-title").textContent = weeksAgo === 0 ? `本週 ${weekTitle(week)}` : weekTitle(week);
    renderChart(week);
    renderTotals(week);
  } catch {
    msg.textContent = "讀不到統計資料";
  }
}

export function mountStats() {
  const dialog = el("stats-dialog") as HTMLDialogElement;
  el("btn-stats").addEventListener("click", () => {
    weeksAgo = 0;
    void load();
    dialog.showModal();
  });
  el("stats-prev").addEventListener("click", () => {
    weeksAgo += 1;
    void load();
  });
  el("stats-next").addEventListener("click", () => {
    if (weeksAgo === 0) return;
    weeksAgo -= 1;
    void load();
  });
  el("stats-close").addEventListener("click", () => dialog.close());
}
