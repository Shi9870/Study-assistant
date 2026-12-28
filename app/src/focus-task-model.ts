// Pure helpers for the main window's task picker and the line about the
// last round: no DOM, no Tauri, so they run under node --test. Titles and
// names come back as typed; the window shows them with textContent.

import { errorText } from "./calendar-model.ts";

/**
 * Sent by a window after it changed tasks, progress or where a round is
 * recorded. Only a nudge to read again: no payload is sent, and any that
 * arrives is ignored, so a forged event causes an extra read and nothing else.
 */
export const TASKS_CHANGED = "tasks:changed";

/** The part of the timer snapshot the picker looks at. */
export type PickerSnapshot = {
  state: "idle" | "running" | "paused" | "awaitingStart" | "away";
  phase: "focus" | "shortBreak" | "longBreak" | null;
  away: { back: { kind: "idle" | "focus" | "awaitingStart" } } | null;
};

export type CurrentTask = { id: number; title: string; profileId: number | null };

export type LatestFocus = {
  id: number;
  atMs: number;
  kind: "focusCompleted" | "focusEndedEarly" | "focusInterrupted";
  focusedMs: number | null;
  taskId: number | null;
  taskTitle: string | null;
};

export const LOCKED_REASON = "這一輪專注進行中，任務已固定；這輪結束後就能換";

/**
 * A focus round is on: running, paused, or held while away. The same three
 * the app counts as focus (early_end::in_focus): it refuses a new task then.
 */
export function focusHeld(s: PickerSnapshot): boolean {
  return (
    (s.state === "running" && s.phase === "focus") ||
    s.state === "paused" ||
    (s.state === "away" && s.away?.back.kind === "focus")
  );
}

/** The picker's label, and why it cannot be changed (null when it can). */
export function pickerState(s: PickerSnapshot): { label: string; locked: string | null } {
  if (focusHeld(s)) return { label: "這一輪", locked: LOCKED_REASON };
  if (s.state === "idle") return { label: "任務", locked: null };
  // A break, the wait for the next round, or away from either.
  return { label: "下一輪", locked: null };
}

/** Says the task was set for another profile; never switches it. */
export function profileHint(
  task: CurrentTask | null,
  activeId: number | null,
  profiles: { id: number; name: string }[],
): string | null {
  if (!task || task.profileId === null || task.profileId === activeId) return null;
  const name = (id: number | null) => profiles.find((p) => p.id === id)?.name;
  const wanted = name(task.profileId);
  if (!wanted) return null;
  return `這個任務設定的是「${wanted}」，目前使用「${name(activeId) ?? "其他設定檔"}」`;
}

const KIND_LABEL: Record<LatestFocus["kind"], string> = {
  focusCompleted: "完成",
  focusEndedEarly: "提前結束",
  focusInterrupted: "中斷",
};

const pad = (n: number) => String(n).padStart(2, "0");

/** "14:05", with the date when it was not today: "12/10 14:05". */
export function roundTime(atMs: number, nowMs: number): string {
  const at = new Date(atMs);
  const now = new Date(nowMs);
  const time = `${pad(at.getHours())}:${pad(at.getMinutes())}`;
  const sameDay =
    at.getFullYear() === now.getFullYear() &&
    at.getMonth() === now.getMonth() &&
    at.getDate() === now.getDate();
  return sameDay ? time : `${at.getMonth() + 1}/${at.getDate()} ${time}`;
}

export const NO_TASK = "（未指定任務）";

/** "上一輪（14:05 完成）記在：讀論文", and a note when it does not count. */
export function lastRoundText(
  l: LatestFocus,
  nowMs: number,
): { text: string; note: string | null } {
  const title = l.taskId === null ? NO_TASK : (l.taskTitle ?? NO_TASK);
  return {
    text: `上一輪（${roundTime(l.atMs, nowMs)} ${KIND_LABEL[l.kind]}）記在：${title}`,
    note: l.kind === "focusCompleted" ? null : "提前結束和中斷的輪不算進任務進度",
  };
}

type AppError = { type?: string; [k: string]: unknown };

export function focusTaskErrorText(err: unknown): string {
  switch (((err ?? {}) as AppError).type) {
    case "inFocus":
      return LOCKED_REASON;
    case "unknownTask":
      return "找不到這個任務，可能已經刪除";
    case "taskDone":
      return "這個任務已經完成，不能再記到它";
    case "notLatest":
      return "已經有更新的一輪，只能修改最新的那一輪";
    default:
      return errorText(err);
  }
}
