// Settings kept in this app's localStorage and handed to the Rust side, shared
// by the timer window (which applies them on startup) and the settings window.
import { invoke } from "@tauri-apps/api/core";

const MIN = 60_000;

/** "mm:ss", rounding up to the second. */
export function fmt(ms: number): string {
  const s = Math.ceil(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/** "25" -> 25 min, "25:30" -> 25 min 30 s. Allowed range 0:05 to 240:00. */
export function parseDuration(text: string): number {
  const m = /^(\d{1,3})(?::([0-5]\d))?$/.exec(text.trim());
  if (!m) throw new Error("bad duration");
  const ms = Number(m[1]) * MIN + Number(m[2] ?? 0) * 1000;
  if (ms < 5000 || ms > 240 * MIN) throw new Error("duration out of range");
  return ms;
}

// Keep the PC from sleeping while away (default on). Applied by the Rust side.
const KEEP_AWAKE_KEY = "keep-awake";
export const loadKeepAwake = () => localStorage.getItem(KEEP_AWAKE_KEY) !== "false";
export async function saveKeepAwake(enabled: boolean) {
  localStorage.setItem(KEEP_AWAKE_KEY, String(enabled));
  await invoke("set_keep_awake", { enabled });
}

// What happens when time is up: raise the window / show a Windows notification
// (both default on). Applied by the Rust side; the UI stores the choices and
// tells the backend on startup.
export type AlertPrefs = { raise: boolean; toast: boolean };
const ALERT_KEY = "alert-prefs";
export function loadAlerts(): AlertPrefs {
  try {
    const p = JSON.parse(localStorage.getItem(ALERT_KEY) ?? "");
    if (typeof p.raise === "boolean" && typeof p.toast === "boolean") return p;
  } catch {
    /* defaults */
  }
  return { raise: true, toast: true };
}
export async function saveAlerts(p: AlertPrefs) {
  localStorage.setItem(ALERT_KEY, JSON.stringify(p));
  await invoke("set_alert_prefs", { raise: p.raise, toast: p.toast });
}
