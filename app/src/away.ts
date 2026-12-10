// Stepping away (bathroom, shower, meal): the pure parts of the main window's
// away view, kept free of the DOM so they can be tested.

export type AwayReason = "bathroom" | "shower" | "meal" | "other";
export type AwayReturn =
  | { kind: "idle" }
  | { kind: "focus"; remaining: number }
  | { kind: "awaitingStart" };
export type AwaySnapshot = {
  reason: AwayReason;
  untilMs: number;
  timeUp: boolean;
  extensionsLeft: number;
  back: AwayReturn;
};

export const REASON_LABEL: Record<AwayReason, string> = {
  bathroom: "上廁所",
  shower: "洗澡",
  meal: "吃飯",
  other: "離開",
};

/** The preset buttons: reason and minutes. */
export const PRESETS: { reason: AwayReason; minutes: number }[] = [
  { reason: "bathroom", minutes: 10 },
  { reason: "shower", minutes: 20 },
  { reason: "meal", minutes: 60 },
];

export const MAX_MINUTES = 180;

/** "離開中 · 上廁所", or "時間到了 · 上廁所" once the time is up. */
export function awayLabel(a: AwaySnapshot): string {
  return `${a.timeUp ? "時間到了" : "離開中"} · ${REASON_LABEL[a.reason]}`;
}

/** What "我回來了" leads to. */
export function returnNote(back: AwayReturn, fmt: (ms: number) => string): string {
  switch (back.kind) {
    case "focus":
      return `回來後接著剩下的 ${fmt(back.remaining)} 繼續專注`;
    case "awaitingStart":
      return "回來後從下一輪專注開始";
    default:
      return "";
  }
}

/** The "再 5 分鐘" button: its text, and whether it can still be used. */
/** The button's text, and why it cannot be pressed (null when it can). */
export function extendButton(left: number): { text: string; blocked: string | null } {
  return left > 0
    ? { text: `再 5 分鐘（還能 ${left} 次）`, blocked: null }
    : { text: "已延長 2 次", blocked: "每次離開最多延長 2 次。回來後按「我回來了」。" };
}

/** Whole minutes from 1 to 180, or null. */
export function parseMinutes(text: string): number | null {
  if (!/^\d{1,3}$/.test(text.trim())) return null;
  const n = Number(text.trim());
  return n >= 1 && n <= MAX_MINUTES ? n : null;
}

/** Shown in the away view once idle detection notices the user is back. */
export const WELCOME_NOTE = "歡迎回來！按「我回來了」繼續。";

/** The "還在嗎？" card after an idle pause. */
export function idleText(minutes: number): string {
  return `${minutes} 分鐘沒有操作，這一輪先暫停了，沒在的時間已經補回來。`;
}

/** Minutes without input before an idle pause: whole numbers from 1 to 60. */
export function parseIdleMinutes(text: string): number | null {
  if (!/^\d{1,2}$/.test(text.trim())) return null;
  const n = Number(text.trim());
  return n >= 1 && n <= 60 ? n : null;
}
