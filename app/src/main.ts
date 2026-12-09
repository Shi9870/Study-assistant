import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { type Profile, type TimerConfig, errorText, initProfiles, setPickerLocked } from "./profiles-ui";
import { mountEarlyEnd } from "./early-end-ui";
import { onConsentChanged, renderPrivacySwitches } from "./privacy";
import { type Cue, loadPrefs, play, savePrefs, unlock } from "./sound";

type Phase = "focus" | "shortBreak" | "longBreak";
type Snapshot = {
  state: "idle" | "running" | "paused" | "awaitingStart";
  phase: Phase | null;
  remainingMs: number | null;
  totalMs: number;
  cyclePosition: number;
  longBreakEvery: number;
};
type TimerEvent = { type: string; phase?: Phase };

const MIN = 60_000;
const RING = 2 * Math.PI * 90;
const PHASE_LABEL: Record<Phase, string> = { focus: "專注中", shortBreak: "短休息", longBreak: "長休息" };

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const root = document.querySelector<HTMLElement>(".timer")!;
/** The active focus profile; its timer lengths drive the timer. */
let active: Profile;

function fmt(ms: number): string {
  const s = Math.ceil(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/** "25" -> 25 min, "25:30" -> 25 min 30 s. Allowed range 0:05 to 240:00. */
function parseDuration(text: string): number {
  const m = /^(\d{1,3})(?::([0-5]\d))?$/.exec(text.trim());
  if (!m) throw new Error("bad duration");
  const ms = Number(m[1]) * MIN + Number(m[2] ?? 0) * 1000;
  if (ms < 5000 || ms > 240 * MIN) throw new Error("duration out of range");
  return ms;
}

// The countdown digits and the ring are both drawn every animation frame from
// one local clock, so they always agree and move smoothly. Backend snapshots
// re-anchor that clock only when the state changes or it drifts by > 0.3 s.
const clock = { key: "", remaining: 0, total: 1, at: 0, running: false, showProgress: false };

function localRemaining(now = performance.now()): number {
  return clock.running ? Math.max(0, clock.remaining - (now - clock.at)) : clock.remaining;
}

function sync(s: Snapshot) {
  const key = `${s.state}:${s.phase}:${s.totalMs}`;
  const remaining = s.remainingMs ?? s.totalMs;
  if (key !== clock.key || Math.abs(localRemaining() - remaining) > 300) {
    Object.assign(clock, {
      key,
      remaining,
      total: s.totalMs,
      at: performance.now(),
      running: s.state === "running",
      showProgress: s.state === "running" || s.state === "paused",
    });
  }
}

let lastDigits = "";
function frame() {
  const remaining = localRemaining();
  const digits = fmt(remaining);
  if (digits !== lastDigits) $("time").textContent = lastDigits = digits;
  const progress = clock.showProgress ? 1 - remaining / clock.total : 0;
  $("ring-progress").setAttribute("stroke-dashoffset", String(RING * progress));
  requestAnimationFrame(frame);
}

/** Focus is running or paused (only focus can be paused). */
const inFocus = (s: Snapshot | null) =>
  !!s && (s.state === "paused" || (s.state === "running" && s.phase === "focus"));
let snap: Snapshot | null = null;

// Ending focus early goes through the cooldown and code; ending a break
// or the wait for the next round does not.
let stopEarlyEnd: (() => void) | null = null;
function closeEarlyEnd() {
  stopEarlyEnd?.();
  stopEarlyEnd = null;
  const d = $<HTMLDialogElement>("early-end");
  if (d.open) d.close();
}
function stopTimer() {
  if (!inFocus(snap)) return void call("timer_stop");
  $("error").textContent = "";
  stopEarlyEnd = mountEarlyEnd($("early-end-box"), closeEarlyEnd, closeEarlyEnd);
  $<HTMLDialogElement>("early-end").showModal();
}

function render(s: Snapshot) {
  snap = s;
  if (!inFocus(s) && stopEarlyEnd) closeEarlyEnd();
  const view = s.state === "paused" ? "paused" : s.state === "running" ? s.phase! : s.state;
  root.dataset.phase = view;

  const label =
    s.state === "idle" ? "準備開始" :
    s.state === "paused" ? "已暫停" :
    s.state === "awaitingStart" ? "休息結束" : PHASE_LABEL[s.phase!];
  $("phase-label").textContent = label;

  sync(s);

  const cycle = $("cycle");
  cycle.replaceChildren(
    ...Array.from({ length: s.longBreakEvery }, (_, i) => {
      const li = document.createElement("li");
      if (i < s.cyclePosition) li.className = "done";
      return li;
    }),
  );

  const show: Record<string, boolean> = {
    "btn-start": s.state === "idle",
    "btn-pause": s.state === "running" && s.phase === "focus",
    "btn-resume": s.state === "paused",
    "btn-skip": s.state === "running" && s.phase !== "focus",
    "btn-stop": s.state !== "idle",
  };
  for (const [id, visible] of Object.entries(show)) $(id).hidden = !visible;
  $("overlay").hidden = s.state !== "awaitingStart";
  setPickerLocked(s.state !== "idle" && s.state !== "awaitingStart");
}

async function call(cmd: string) {
  $("error").textContent = "";
  try {
    render(await invoke<Snapshot>(cmd));
  } catch (err) {
    $("error").textContent = typeof err === "object" ? "目前狀態不能這樣操作" : String(err);
  }
}

// What happens when time is up: raise the window / show a Windows notification
// (both default on). Applied by the Rust side; the UI stores the choices and
// tells the backend on startup.
type AlertPrefs = { raise: boolean; toast: boolean };
const ALERT_KEY = "alert-prefs";
function loadAlerts(): AlertPrefs {
  try {
    const p = JSON.parse(localStorage.getItem(ALERT_KEY) ?? "");
    if (typeof p.raise === "boolean" && typeof p.toast === "boolean") return p;
  } catch {
    /* defaults */
  }
  return { raise: true, toast: true };
}
async function saveAlerts(p: AlertPrefs) {
  localStorage.setItem(ALERT_KEY, JSON.stringify(p));
  await invoke("set_alert_prefs", { raise: p.raise, toast: p.toast });
}

function fillSettings() {
  const f = $<HTMLFormElement>("settings-form").elements as unknown as Record<string, HTMLInputElement>;
  $("settings-title").textContent = `計時設定 · ${active.name}`;
  f.focus.value = fmt(active.timer.focusMs);
  f.short.value = fmt(active.timer.shortBreakMs);
  f.long.value = fmt(active.timer.longBreakMs);
  f.every.value = String(active.timer.longBreakEvery);
  f.auto.checked = active.timer.autoStartFocus;
  const alerts = loadAlerts();
  f.raise.checked = alerts.raise;
  f.toast.checked = alerts.toast;
  const sound = loadPrefs();
  f.sound.checked = sound.enabled;
  f.volume.value = String(sound.volume);
}

async function saveSettings(e: SubmitEvent) {
  e.preventDefault();
  const f = (e.target as HTMLFormElement).elements as unknown as Record<string, HTMLInputElement>;
  try {
    const next: TimerConfig = {
      focusMs: parseDuration(f.focus.value),
      shortBreakMs: parseDuration(f.short.value),
      longBreakMs: parseDuration(f.long.value),
      longBreakEvery: Number(f.every.value),
      autoStartFocus: f.auto.checked,
    };
    active = await invoke<Profile>("profile_save", { profile: { ...active, timer: next } });
    savePrefs({ enabled: f.sound.checked, volume: Number(f.volume.value) });
    await saveAlerts({ raise: f.raise.checked, toast: f.toast.checked });
    $("settings-msg").textContent = "";
    $<HTMLDialogElement>("settings").close();
    render(await invoke<Snapshot>("timer_snapshot"));
  } catch (err) {
    // parseDuration throws a plain Error; the backend returns a typed ProfileError.
    $("settings-msg").textContent =
      err instanceof Error ? "時間格式是 分:秒，範圍 0:05 到 240:00" : errorText(err);
  }
}

window.addEventListener("DOMContentLoaded", async () => {
  $("ring-progress").setAttribute("stroke-dasharray", String(RING));
  await initProfiles({
    get: () => active,
    set: (p) => (active = p),
    refresh: async () => render(await invoke<Snapshot>("timer_snapshot")),
  });
  await saveAlerts(loadAlerts());
  const storageError = await invoke<string | null>("storage_status");
  if (storageError) $("error").textContent = "無法開啟本機資料庫，這次的變更不會被保存";

  $("btn-start").addEventListener("click", () => call("timer_start"));
  $("overlay-start").addEventListener("click", () => call("timer_start"));
  $("btn-pause").addEventListener("click", () => call("timer_pause"));
  $("btn-resume").addEventListener("click", () => call("timer_resume"));
  $("btn-skip").addEventListener("click", () => call("timer_skip_break"));
  $("btn-stop").addEventListener("click", stopTimer);
  // Consent changed in another window: keep the open switches in step.
  onConsentChanged(() => {
    if ($<HTMLDialogElement>("settings").open) void renderPrivacySwitches($("privacy-switches"));
  });
  // Esc closes the dialog: treat it like 取消.
  $("early-end").addEventListener("cancel", () => {
    void invoke("focus_end_cancel");
    closeEarlyEnd();
  });
  $("overlay-stop").addEventListener("click", () => call("timer_stop"));
  $<HTMLFormElement>("settings-form").addEventListener("submit", saveSettings);
  $("btn-settings").addEventListener("click", () => {
    fillSettings();
    void renderPrivacySwitches($("privacy-switches"));
    $("settings-msg").textContent = "變更會在下一段開始時生效";
    $<HTMLDialogElement>("settings").showModal();
  });
  $("settings-cancel").addEventListener("click", () => $<HTMLDialogElement>("settings").close());
  $("settings-blocking").addEventListener("click", () => {
    invoke("open_blocking_window").catch(() => {
      $("settings-msg").textContent = "無法開啟封鎖設定視窗";
    });
  });

  // Chime only for time-driven transitions, not for the user's own clicks.
  const refreshToday = async () => {
    $("today").textContent = `今天完成 ${await invoke<number>("focus_completed_today")} 輪`;
  };
  await refreshToday();
  await listen<TimerEvent[]>("timer:events", (e) => {
    void refreshToday();
    for (const ev of e.payload) {
      const cue: Cue | null =
        ev.type === "focusInterrupted" ? "interrupted" :
        ev.type !== "phaseCompleted" ? null :
        ev.phase === "focus" ? "focusEnd" : "breakEnd";
      if (cue) play(cue);
    }
  });
  document.addEventListener("pointerdown", unlock);
  $("sound-test").addEventListener("click", () => {
    const f = $<HTMLFormElement>("settings-form").elements as unknown as Record<string, HTMLInputElement>;
    play("breakEnd", { enabled: true, volume: Number(f.volume.value) });
  });

  await listen<Snapshot>("timer:snapshot", (e) => render(e.payload));
  render(await invoke<Snapshot>("timer_snapshot"));
  requestAnimationFrame(frame);
});
