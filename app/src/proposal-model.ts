// Pure helpers for the schedule proposal: grouping its blocks by day and
// putting the planner's reasons into words. No DOM and no Tauri, so they
// run under node --test. Task titles come from the user; the window shows
// these strings with textContent.

import { addDays, clockTime, isoDate } from "./calendar-model.ts";
import {
  type Preferred,
  type Priority,
  PREFERRED_LABEL,
  PRIORITY_LABEL,
  planErrorText,
  shortDate,
} from "./plan-model.ts";

export type Reason =
  | { type: "priority"; priority: Priority }
  | { type: "deadline"; deadlineMs: number }
  | { type: "preferred"; preferred: Preferred }
  | { type: "preferredFull"; preferred: Preferred }
  | { type: "aheadForDeadline"; passed: number[] };

export type ProposedBlock = {
  taskId: number;
  startMs: number;
  endMs: number;
  rounds: number;
  reasons: Reason[];
};

export type Shortfall = { taskId: number; placed: number; missing: number; byDeadline: boolean };

export type ProposalView = {
  /** In time order; accepted by their index here. */
  blocks: ProposedBlock[];
  shortfalls: Shortfall[];
  tasks: { id: number; title: string }[];
};

export type DayGroup = {
  /** YYYY-MM-DD of the local day the blocks start on. */
  date: string;
  label: string;
  items: { index: number; block: ProposedBlock }[];
};

/** Blocks by the local day they start on, in time order. */
export function groupByDay(blocks: ProposedBlock[]): DayGroup[] {
  const out: DayGroup[] = [];
  blocks.forEach((block, index) => {
    const date = isoDate(new Date(block.startMs));
    let g = out[out.length - 1];
    if (!g || g.date !== date) {
      g = { date, label: shortDate(date), items: [] };
      out.push(g);
    }
    g.items.push({ index, block });
  });
  return out;
}

/** "19:00–20:55", noting when it ends on the next day. */
export function blockTime(b: ProposedBlock): string {
  const nextDay = isoDate(new Date(b.endMs - 1)) !== isoDate(new Date(b.startMs));
  return `${clockTime(b.startMs)}–${clockTime(b.endMs)}${nextDay ? "（到隔天）" : ""}`;
}

/** The deadline in words: a date alone means the end of that day. */
function deadlineText(ms: number): string {
  const d = new Date(ms);
  const midnight = d.getHours() === 0 && d.getMinutes() === 0;
  if (midnight) return `${shortDate(isoDate(addDays(d, -1)))}當天結束前`;
  return `${shortDate(isoDate(d))} ${clockTime(ms)} 前`;
}

const preferredName = (p: Preferred) => PREFERRED_LABEL[p].replace(/（.*）/, "");

export type TitleOf = (taskId: number) => string;

/** Why a block is where it is, one line per reason. */
export function reasonTexts(b: ProposedBlock, title: TitleOf): string[] {
  return b.reasons.map((r) => {
    switch (r.type) {
      case "priority":
        return `${PRIORITY_LABEL[r.priority]}優先`;
      case "deadline":
        return `截止：${deadlineText(r.deadlineMs)}`;
      case "preferred":
        return `排在偏好的${preferredName(r.preferred)}`;
      case "preferredFull":
        return `偏好的${preferredName(r.preferred)}排不下，改排這個時段`;
      case "aheadForDeadline":
        return `為了趕上截止，排在${r.passed.map((id) => `「${title(id)}」`).join("、")}前面`;
    }
  });
}

/** "「讀論文」截止前還差 2 輪（已排 3 輪）" */
export function shortfallText(s: Shortfall, title: TitleOf): string {
  const where = s.byDeadline ? "截止前" : "未來 14 天內";
  const placed = s.placed ? `（已排 ${s.placed} 輪）` : "";
  return `「${title(s.taskId)}」${where}還差 ${s.missing} 輪排不下${placed}`;
}

export function titleLookup(view: ProposalView): TitleOf {
  const titles = new Map(view.tasks.map((t) => [t.id, t.title]));
  return (id) => titles.get(id) ?? "已刪除的任務";
}

export function proposalErrorText(err: unknown): string {
  const type = (err as { type?: string } | null)?.type;
  switch (type) {
    case "stale":
      return "提案之後，任務、行事曆或排程設定有變動，或有時段已經開始。請重新排一次。";
    case "noProposal":
      return "這份提案已經失效，請重新排一次。";
    case "invalidSelection":
      return "請至少勾選一個時段。";
    default:
      return planErrorText(err);
  }
}

// ---- the confirmed plan in the week view ----

export type PlannedView = {
  id: number;
  taskId: number;
  title: string;
  startMs: number;
  endMs: number;
  rounds: number;
  taskDone: boolean;
};

/** A confirmed block as the week grid lays it out. */
export type PlanItem = PlannedView & { allDay: false; plan: true };

export const planItem = (p: PlannedView): PlanItem => ({ ...p, allDay: false, plan: true });

/** "讀論文\n1/11（一）19:00–20:55・2 輪\n已確認的計畫" */
export function plannedText(p: PlannedView): string {
  const day = shortDate(isoDate(new Date(p.startMs)));
  const when = `${day} ${blockTime({ ...p, reasons: [] })}・${p.rounds} 輪`;
  return [p.title, when, p.taskDone ? "已確認的計畫（任務已完成）" : "已確認的計畫"].join("\n");
}
