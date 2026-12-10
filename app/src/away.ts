// Stepping away (bathroom, shower, meal): the pure parts of the main window's
// away view, kept free of the DOM so they can be tested.

export type AwayReason = "bathroom" | "shower" | "meal" | "other";
export type AwayReturn =
  | { kind: "idle" }
  | { kind: "focus"; remaining: number }
  | { kind: "awaitingStart" };
export type AwaySnapshot = { reason: AwayReason; untilMs: number; overtimeMs: number; back: AwayReturn };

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
export const EXTEND_MINUTES = 5;

/** "離開中 · 上廁所", or "時間到了 · 上廁所" once the time is up. */
export function awayLabel(a: AwaySnapshot): string {
  return `${a.overtimeMs > 0 ? "時間到了" : "離開中"} · ${REASON_LABEL[a.reason]}`;
}

/** What "我回來了" leads to. */
export function returnNote(back: AwayReturn, fmt: (ms: number) => string): string {
  switch (back.kind) {
    case "focus":
      return `回來後這一輪專注會接著剩下的 ${fmt(back.remaining)}（先暫停，按「繼續」開始）`;
    case "awaitingStart":
      return "回來後從下一輪專注開始";
    default:
      return "";
  }
}

/** Counts down, then up past zero with a "+" in front. */
export function awayDigits(signedRemainingMs: number, fmt: (ms: number) => string): string {
  return signedRemainingMs >= 0 ? fmt(signedRemainingMs) : `+${fmt(-signedRemainingMs)}`;
}

/** Whole minutes from 1 to 180, or null. */
export function parseMinutes(text: string): number | null {
  if (!/^\d{1,3}$/.test(text.trim())) return null;
  const n = Number(text.trim());
  return n >= 1 && n <= MAX_MINUTES ? n : null;
}
