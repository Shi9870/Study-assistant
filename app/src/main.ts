import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { type Profile, type TimerConfig, errorText, initProfiles, setPickerLocked } from "./profiles-ui";
import { mountEarlyEnd } from "./early-end-ui";
import { onConsentChanged, renderPrivacySwitches } from "./privacy";
import { mountPhone, refreshPhone } from "./phone-ui";
import { listenWindowKeys, mountHotkeys, refreshHotkeys } from "./hotkeys-ui";
import { makeToast } from "./toast";
import { mountStats } from "./stats-ui";
import { type Cue, loadPrefs, play, savePrefs, unlock } from "./sound";
import {
  type AwayReason,
  type AwaySnapshot,
  PRESETS,
  REASON_LABEL,
  awayLabel,
  extendButton,
  idleText,
  parseIdleMinutes,
  parseMinutes,
  WELCOME_NOTE,
  returnNote,
} from "./away";

type Phase = "focus" | "shortBreak" | "longBreak";
type Snapshot = {
  state: "idle" | "running" | "paused" | "awaitingStart" | "away";
  phase: Phase | null;
  remainingMs: number | null;
  totalMs: number;
  cyclePosition: number;
  longBreakEvery: number;
  away: AwaySnapshot | null;
  idlePaused: boolean;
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
// While away it counts down the time away and stays at zero when it is up.
const clock = { key: "", remaining: 0, total: 1, at: 0, running: false, showProgress: false };

function localRemaining(now = performance.now()): number {
  return clock.running ? Math.max(0, clock.remaining - (now - clock.at)) : clock.remaining;
}

function sync(s: Snapshot) {
  const key = `${s.state}:${s.phase}:${s.totalMs}:${s.away?.untilMs ?? ""}`;
  const remaining = s.remainingMs ?? s.totalMs;
  if (key !== clock.key || Math.abs(localRemaining() - remaining) > 300) {
    Object.assign(clock, {
      key,
      remaining,
      total: s.totalMs,
      at: performance.now(),
      running: s.state === "running" || s.state === "away",
      showProgress: s.state !== "idle" && s.state !== "awaitingStart",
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
/** Idle detection noticed the user is back during this time away. */
let welcomed = false;
/** Minutes without input before an idle pause (the backend's setting). */
let idleMinutes = 5;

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
  stopEarlyEnd = mountEarlyEnd($("early-end-box"), closeEarlyEnd, closeEarlyEnd);
  $<HTMLDialogElement>("early-end").showModal();
}

function render(s: Snapshot) {
  snap = s;
  if (!inFocus(s) && stopEarlyEnd) closeEarlyEnd();
  const view = s.state === "paused" ? "paused" : s.state === "running" ? s.phase! : s.state;
  root.dataset.phase = view;

  const label =
    s.away ? awayLabel(s.away) :
    s.state === "idle" ? "準備開始" :
    s.state === "paused" ? "已暫停" :
    s.state === "awaitingStart" ? "休息結束" : PHASE_LABEL[s.phase!];
  $("phase-label").textContent = label;
  if (!s.away) welcomed = false;
  $("away-note").textContent = s.away
    ? [welcomed ? WELCOME_NOTE : "", returnNote(s.away.back, fmt)].filter(Boolean).join(" ")
    : "";
  if (s.away && $<HTMLDialogElement>("away-dialog").open) $<HTMLDialogElement>("away-dialog").close();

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
    "btn-back": s.state === "away",
    "btn-extend": s.state === "away",
    // Not during a break: the break is already time away. While waiting for
    // the next round it is on the overlay.
    "btn-away": s.state === "idle" || inFocus(s),
    // Coming back first, then 結束 (through the early-end steps if focus was held).
    "btn-stop": s.state !== "idle" && s.state !== "away",
  };
  for (const [id, visible] of Object.entries(show)) $(id).hidden = !visible;
  if (s.away) {
    const extend = extendButton(s.away.extensionsLeft);
    $("btn-extend").textContent = extend.text;
    $<HTMLButtonElement>("btn-extend").disabled = !extend.enabled;
  }
  $("overlay").hidden = s.state !== "awaitingStart";
  $("idle-overlay").hidden = !s.idlePaused;
  if (s.idlePaused) $("idle-text").textContent = idleText(idleMinutes);
  setPickerLocked(s.state !== "idle" && s.state !== "awaitingStart");
}

/** A refusal shows for a moment and goes away by itself. */
let toast: (message: string) => void = () => {};

/** Runs a timer command; on refusal, says why briefly and returns the reason. */
async function call(cmd: string, args?: Record<string, unknown>): Promise<string | null> {
  try {
    render(await invoke<Snapshot>(cmd, args));
    return null;
  } catch (err) {
    const reason = typeof err === "object" ? "目前狀態不能這樣操作" : String(err);
    toast(reason);
    return reason;
  }
}

// Stepping away: pick a reason (which sets the minutes) or type minutes.
function awayIntro(s: Snapshot | null): string {
  if (inFocus(s)) return "這一輪專注會先保留，按「我回來了」就接著剩下的時間繼續。離開期間封鎖照常。";
  if (s?.state === "awaitingStart") return "回來後從下一輪專注開始。";
  return "時間到了會提醒你回來。";
}
function openAway() {
  $("away-intro").textContent = awayIntro(snap);
  $("away-msg").textContent = "";
  $<HTMLInputElement>("away-minutes").value = "";
  $<HTMLDialogElement>("away-dialog").showModal();
}
async function leave(reason: AwayReason, minutes: number) {
  const refused = await call("away_start", { reason, minutes });
  if (refused) {
    $("away-msg").textContent = refused; // the dialog covers the toast
  } else if ($<HTMLDialogElement>("away-dialog").open) {
    $<HTMLDialogElement>("away-dialog").close();
  }
}
function mountAway() {
  $("away-presets").replaceChildren(
    ...PRESETS.map(({ reason, minutes }) => {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = `${REASON_LABEL[reason]} ${minutes} 分`;
      b.addEventListener("click", () => void leave(reason, minutes));
      return b;
    }),
  );
  $("away-custom").addEventListener("click", () => {
    const minutes = parseMinutes($<HTMLInputElement>("away-minutes").value);
    if (minutes === null) $("away-msg").textContent = "請輸入 1 到 180 的整數分鐘";
    else void leave("other", minutes);
  });
  $("away-cancel").addEventListener("click", () => $<HTMLDialogElement>("away-dialog").close());
  $("btn-away").addEventListener("click", openAway);
  $("overlay-away").addEventListener("click", openAway);
  $("idle-away").addEventListener("click", openAway);
  $("idle-resume").addEventListener("click", () => call("timer_resume"));
  $("idle-here").addEventListener("click", () => call("idle_still_here"));
  $("btn-back").addEventListener("click", () => call("away_return"));
  $("btn-extend").addEventListener("click", () => call("away_extend"));
}

// Keep the PC from sleeping while away (default on). Applied by the Rust side.
const KEEP_AWAKE_KEY = "keep-awake";
const loadKeepAwake = () => localStorage.getItem(KEEP_AWAKE_KEY) !== "false";
async function saveKeepAwake(enabled: boolean) {
  localStorage.setItem(KEEP_AWAKE_KEY, String(enabled));
  await invoke("set_keep_awake", { enabled });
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
  f.idle.value = String(idleMinutes);
  f.auto.checked = active.timer.autoStartFocus;
  const alerts = loadAlerts();
  f.raise.checked = alerts.raise;
  f.toast.checked = alerts.toast;
  f.keepAwake.checked = loadKeepAwake();
  const sound = loadPrefs();
  f.sound.checked = sound.enabled;
  f.volume.value = String(sound.volume);
}

async function saveSettings(e: SubmitEvent) {
  e.preventDefault();
  const f = (e.target as HTMLFormElement).elements as unknown as Record<string, HTMLInputElement>;
  const idle = parseIdleMinutes(f.idle.value);
  if (idle === null) {
    $("settings-msg").textContent = "沒有操作的分鐘數是 1 到 60";
    return;
  }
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
    await saveKeepAwake(f.keepAwake.checked);
    await invoke("idle_threshold_set", { minutes: idle });
    idleMinutes = idle;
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
  toast = makeToast($("toast"));
  await listen<string>("hotkey:refused", (e) => toast(e.payload));
  $("ring-progress").setAttribute("stroke-dasharray", String(RING));
  await initProfiles({
    get: () => active,
    set: (p) => (active = p),
    refresh: async () => render(await invoke<Snapshot>("timer_snapshot")),
  });
  await saveAlerts(loadAlerts());
  await saveKeepAwake(loadKeepAwake());
  idleMinutes = await invoke<number>("idle_threshold_get");
  await listen("away:welcome", () => {
    welcomed = true;
    if (snap) render(snap);
  });
  const storageError = await invoke<string | null>("storage_status");
  if (storageError) $("error").textContent = "無法開啟本機資料庫，這次的變更不會被保存";

  $("btn-start").addEventListener("click", () => call("timer_start"));
  $("overlay-start").addEventListener("click", () => call("timer_start"));
  $("btn-pause").addEventListener("click", () => call("timer_pause"));
  $("btn-resume").addEventListener("click", () => call("timer_resume"));
  $("btn-skip").addEventListener("click", () => call("timer_skip_break"));
  $("btn-stop").addEventListener("click", stopTimer);
  mountAway();
  mountPhone();
  mountHotkeys();
  mountStats();
  listenWindowKeys((next) => {
    if (next) return render(next as Snapshot);
    const resting = snap?.state === "running" && snap.phase !== "focus";
    toast(resting ? "休息中，F 不動作" : "目前狀態不能這樣操作");
  });
  // Consent changed (here or in another window): keep the open settings in step.
  onConsentChanged(() => {
    if (!$<HTMLDialogElement>("settings").open) return;
    void renderPrivacySwitches($("privacy-switches"));
    void refreshPhone();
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
    $("phone-msg").textContent = "";
    void refreshPhone();
    void refreshHotkeys();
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
        ev.type === "awayTimeUp" ? "breakEnd" :
        ev.type === "idlePaused" ? "interrupted" :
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
