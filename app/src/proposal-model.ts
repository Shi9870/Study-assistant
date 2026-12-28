// Pure helpers for the schedule proposal: grouping its blocks by day and
// putting the planner's reasons into words. No DOM and no Tauri, so they
// run under node --test. Task titles come from the user; the window shows
// these strings with textContent.

import { addDays, clockTime, isoDate } from "./calendar-model.ts";
import {
  type Preferred,
  type Priority,
  type Protected,
  type Task,
  PREFERRED_LABEL,
  PRIORITY_LABEL,
  keptText,
  planErrorText,
  shortDate,
} from "./plan-model.ts";
import { type Progress, breakdownText, progressText } from "./progress-model.ts";

export type Reason =
  | { type: "priority"; priority: Priority }
  | { type: "deadline"; deadlineMs: number }
  | { type: "preferred"; preferred: Preferred }
  | { type: "preferredFull"; preferred: Preferred }
  | { type: "aheadForDeadline"; passed: number[] }
  | ({ type: "protected" } & Omit<Protected, "days">);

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
      case "protected": {
        const what = r.name ? `保留「${r.name}」` : "保留時間";
        return `為了${what}（${keptText(r)}），改從 ${clockTime(b.startMs)} 開始`;
      }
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
    case "unknownBlock":
      return "找不到這個時段，可能已經刪除。";
    case "blockEnded":
      return BLOCK_ENDED;
    default:
      return planErrorText(err);
  }
}

export const BLOCK_ENDED = "已經結束的時段不能刪除。";

/** Why a confirmed block cannot be deleted at `nowMs`, or null if it can. */
export function deleteRefusal(b: Pick<PlannedView, "endMs">, nowMs: number): string | null {
  return b.endMs <= nowMs ? BLOCK_ENDED : null;
}

export const DELETE_BLOCK = {
  title: "刪除這個計畫時段？",
  text: "任務和進度不受影響，這段的輪數會回到待排的輪數，下次「幫我排」時重新安排。",
  yes: "刪除",
};

// ---- the confirmed plan in the week view ----

export type PlannedView = {
  id: number;
  taskId: number;
  title: string;
  startMs: number;
  endMs: number;
  rounds: number;
  taskDone: boolean;
  /** As stored when it was confirmed; empty if they did not read back. */
  reasons: Reason[];
};

/** A confirmed block as the week grid lays it out. */
export type PlanItem = PlannedView & { allDay: false; plan: true };

export const planItem = (p: PlannedView): PlanItem => ({ ...p, allDay: false, plan: true });

/** "讀論文\n1/11（一）19:00–20:55・2 輪\n已確認的計畫" */
export function plannedText(p: PlannedView): string {
  const day = shortDate(isoDate(new Date(p.startMs)));
  const when = `${day} ${blockTime(p)}・${p.rounds} 輪`;
  return [p.title, when, p.taskDone ? "已確認的計畫（任務已完成）" : "已確認的計畫"].join("\n");
}

// ---- a confirmed block's details ----

/** A profile as far as the details need it. */
export type TimedProfile = {
  id: number | null;
  name: string;
  timer: { focusMs: number; shortBreakMs: number };
};

/**
 * The profile a task's rounds are timed with, as the planner picks it: the
 * task's own if it has one that still exists, else the active one.
 */
export function profileFor(
  task: Pick<Task, "profileId"> | null,
  profiles: TimedProfile[],
  activeId: number | null,
): { profile: TimedProfile; own: boolean } | null {
  const own = task?.profileId == null ? undefined : profiles.find((p) => p.id === task.profileId);
  if (own) return { profile: own, own: true };
  const active = profiles.find((p) => p.id === activeId);
  return active ? { profile: active, own: false } : null;
}

/** "1 小時 55 分", "25 分", "30 秒". */
export function lengthText(ms: number): string {
  const s = Math.round(ms / 1000);
  const parts = [
    s >= 3600 ? `${Math.floor(s / 3600)} 小時` : "",
    s % 3600 >= 60 ? `${Math.floor((s % 3600) / 60)} 分` : "",
    s % 60 ? `${s % 60} 秒` : "",
  ].filter(Boolean);
  return parts.length ? parts.join(" ") : "0 秒";
}

/**
 * The block's length in focus and short breaks, the way the planner made
 * it (rounds × focus + one short break between rounds). Only when that
 * gives the block's length to the millisecond; otherwise the length, the
 * rounds and why it cannot be split.
 */
export function timeBreakdown(
  b: Pick<PlannedView, "startMs" | "endMs" | "rounds">,
  found: { profile: TimedProfile } | null,
): string {
  const total = b.endMs - b.startMs;
  const plain = `共 ${lengthText(total)}・${b.rounds} 輪`;
  if (!found) return `${plain}（找不到這個任務的專注設定，無法拆解）`;
  const { focusMs, shortBreakMs } = found.profile.timer;
  const breaks = b.rounds - 1;
  const expected = b.rounds * focusMs + breaks * shortBreakMs;
  if (expected !== total) {
    return (
      `${plain}（依「${found.profile.name}」現在的設定，${b.rounds} 輪應為 ${lengthText(expected)}，` +
      "和這個時段不符，可能是設定檔在確認後改過，所以無法拆解）"
    );
  }
  const focus = `${b.rounds} 輪專注 × ${lengthText(focusMs)}`;
  const rest = breaks > 0 ? ` + ${breaks} 次短休息 × ${lengthText(shortBreakMs)}` : "";
  return `${focus}${rest} = 共 ${lengthText(total)}`;
}

export const NO_REASONS = "沒有紀錄排程理由。";

export type PlanDetail = {
  title: string;
  /** Set when the task is done. */
  status: string | null;
  when: string;
  rounds: string;
  breakdown: string;
  /** Which profile the breakdown used and why. */
  profile: string;
  /** One line per reason; empty when none were kept. */
  reasons: string[];
  progress: string;
};

/** Everything the block's details show, in words. */
export function planDetail(
  b: PlannedView,
  task: Pick<Task, "title" | "rounds" | "profileId" | "doneMs">,
  profiles: TimedProfile[],
  activeId: number | null,
  progress: Progress | null,
  title: TitleOf,
): PlanDetail {
  const found = profileFor(task, profiles, activeId);
  const p = progress ?? { taskId: b.taskId, focusRounds: 0, manualRounds: 0, completed: 0 };
  return {
    title: task.title,
    status: task.doneMs !== null ? "任務已完成" : null,
    when: `${shortDate(isoDate(new Date(b.startMs)))} ${blockTime(b)}`,
    rounds: `${b.rounds} 輪`,
    breakdown: timeBreakdown(b, found),
    profile: found
      ? `「${found.profile.name}」（${found.own ? "任務指定" : "任務沒有指定，用目前使用的設定檔"}）`
      : "找不到",
    reasons: reasonTexts(b, title),
    progress: `${progressText(p.completed, task.rounds)}（${breakdownText(p)}）`,
  };
}
