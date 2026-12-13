// Pure helpers for task progress: completed focus rounds for the task plus
// the user's manual changes, never shown below zero (the app works it out;
// see plan_progress.rs). No DOM, no Tauri.

export type Progress = {
  taskId: number;
  /** Completed focus rounds that were for the task. */
  focusRounds: number;
  /** Sum of the manual changes; may be negative. */
  manualRounds: number;
  /** focusRounds + manualRounds, never below 0. */
  completed: number;
};

/** "已完成 4／6 輪", noting when it went past the estimate. */
export function progressText(completed: number, estimate: number): string {
  const over = completed > estimate ? "（超過預估）" : "";
  return `已完成 ${completed}／${estimate} 輪${over}`;
}
