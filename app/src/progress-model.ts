// Pure helpers for task progress: completed focus rounds for the task plus
// the user's manual changes, never shown below zero (the app works it out;
// see plan_progress.rs). No DOM, no Tauri. Reasons come back as typed; the
// window shows them with textContent.

import { errorText } from "./calendar-model.ts";
import { requiredText } from "./text-model.ts";

export type Progress = {
  taskId: number;
  /** Completed focus rounds that were for the task. */
  focusRounds: number;
  /** Sum of the manual changes; may be negative. */
  manualRounds: number;
  /** focusRounds + manualRounds, never below 0. */
  completed: number;
};

export type Adjustment = {
  id: number;
  taskId: number;
  deltaRounds: number;
  reason: string;
  createdMs: number;
};

/** The app's limits: rounds per change either way, reason in code points. */
export const MAX_DELTA = 100;
export const MAX_REASON = 200;

/** "已完成 4／6 輪", noting when it went past the estimate. */
export function progressText(completed: number, estimate: number): string {
  const over = completed > estimate ? "（超過預估）" : "";
  return `已完成 ${completed}／${estimate} 輪${over}`;
}

/** "+2" or "−1" (a real minus sign). */
export const signed = (n: number) => (n > 0 ? `+${n}` : n < 0 ? `−${-n}` : "0");

/** "專注 3 輪，手動調整 +1"; just the focus rounds when nothing was changed. */
export function breakdownText(p: Progress): string {
  const focus = `專注 ${p.focusRounds} 輪`;
  return p.manualRounds === 0 ? focus : `${focus}，手動調整 ${signed(p.manualRounds)}`;
}

/**
 * How far the stored total is below zero. It only happens after a round was
 * moved to another task: the changes stay as entered, so they can add up to
 * less than the rounds still recorded here.
 */
export const deficit = (p: Progress) => Math.max(0, -(p.focusRounds + p.manualRounds));

/** Why 0 is shown although the numbers add up below it; null when they do not. */
export function deficitNote(p: Progress): string | null {
  const d = deficit(p);
  if (d === 0) return null;
  return (
    `手動調整合計 ${signed(p.manualRounds)}，但目前記在這個任務的專注輪只有 ${p.focusRounds} 輪` +
    `（有輪改記到別的任務），所以已完成顯示為 0。之後增加的輪數會先抵銷這 ${d} 輪的差額。`
  );
}

/** What is shown, never below zero, after a change of `delta`. */
export const completedAfter = (p: Progress, delta: number) =>
  Math.max(0, p.focusRounds + p.manualRounds + delta);

/** The refusal for taking it below zero: the same line the app's belowZero gets. */
export function belowZeroText(completed: number): string {
  return completed === 0
    ? "目前已完成 0 輪，不能再減少"
    : `目前已完成 ${completed} 輪，最多只能減少 ${completed} 輪`;
}

export type AdjustForm = {
  direction: "add" | "remove";
  /** As typed. */
  rounds: string;
  /** As typed. */
  reason: string;
};

/** Checks the form as the app will; the app checks again. */
export function adjustPayload(
  f: AdjustForm,
  p: Progress,
): { ok: { deltaRounds: number; reason: string } } | { error: string } {
  const n = Number(f.rounds.trim());
  if (f.rounds.trim() === "" || !Number.isInteger(n) || n < 1 || n > MAX_DELTA) {
    return { error: `輪數請填 1 到 ${MAX_DELTA}` };
  }
  const reason = requiredText(f.reason, MAX_REASON);
  if ("error" in reason) {
    return { error: reason.error === "empty" ? "請填寫原因" : `原因最多 ${MAX_REASON} 字` };
  }
  const deltaRounds = f.direction === "add" ? n : -n;
  if (p.focusRounds + p.manualRounds + deltaRounds < 0) {
    return { error: belowZeroText(p.completed) };
  }
  return { ok: { deltaRounds, reason: reason.ok } };
}

/** The line under the form: what the change would show. */
export function adjustPreview(p: Progress, estimate: number, delta: number): string {
  const after = completedAfter(p, delta);
  const absorbed = delta > 0 ? Math.min(delta, deficit(p)) : 0;
  if (absorbed === delta && delta > 0) {
    return `這次 ${signed(delta)} 會先抵銷差額，已完成仍是 ${after} 輪`;
  }
  const note = absorbed > 0 ? `（其中 ${absorbed} 輪先抵銷差額）` : "";
  return `調整後：${progressText(after, estimate)}${note}`;
}

/** The confirmation before a change that cannot be undone. */
export function confirmText(title: string, p: Progress, delta: number) {
  const verb = delta > 0 ? "增加" : "減少";
  return {
    title: `將「${title}」的已完成輪數${verb} ${Math.abs(delta)} 輪（${p.completed} → ${completedAfter(p, delta)}）？`,
    text: "調整紀錄送出後不能修改或刪除；要改回來，請再加一筆相反的調整。",
  };
}

const pad = (n: number) => String(n).padStart(2, "0");

/** "12/13 14:05", with the year when it is not this year. */
export function adjustmentTime(ms: number, nowMs: number): string {
  const d = new Date(ms);
  const year = d.getFullYear() === new Date(nowMs).getFullYear() ? "" : `${d.getFullYear()}/`;
  return `${year}${d.getMonth() + 1}/${d.getDate()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** One history entry: the change and when, and the reason as typed. */
export function adjustmentLine(a: Adjustment, nowMs: number): { head: string; reason: string } {
  return {
    head: `${signed(a.deltaRounds)} 輪・${adjustmentTime(a.createdMs, nowMs)}`,
    reason: a.reason,
  };
}

type AppError = { type?: string; [k: string]: unknown };

export function progressErrorText(err: unknown): string {
  const e = (err ?? {}) as AppError;
  switch (e.type) {
    case "invalidDelta":
      return `輪數請填 1 到 ${e.max}`;
    case "invalidReason":
      return `請填寫原因（最多 ${e.max} 字）`;
    case "belowZero":
      return belowZeroText(Number(e.completed));
    case "unknownTask":
      return "找不到這個任務，可能已經刪除";
    default:
      return errorText(err);
  }
}
