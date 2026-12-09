import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { type Cue, loadPrefs, play, savePrefs, unlock } from "./sound";

type Phase = "focus" | "shortBreak" | "longBreak";
type Snapshot = {
  state: "idle" | "running" | "paused" | "awaitingStart";
  phase: Phase | null;
  remainingMs: number | null;
  cyclePosition: number;
  longBreakEvery: number;
};
type TimerEvent = { type: string; phase?: Phase };
type TimerConfig = {
  focusMs: number;
  shortBreakMs: number;
  longBreakMs: number;
  longBreakEvery: number;
  autoStartFocus: boolean;
};

const MIN = 60_000;
const RING = 2 * Math.PI * 90;
const PHASE_LABEL: Record<Phase, string> = { focus: "專注中", shortBreak: "短休息", longBreak: "長休息" };

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const root = document.querySelector<HTMLElement>(".timer")!;
let config: TimerConfig;

function fmt(ms: number): string {
  const s = Math.ceil(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

function phaseTotal(phase: Phase | null): number {
  if (phase === "shortBreak") return config.shortBreakMs;
  if (phase === "longBreak") return config.longBreakMs;
  return config.focusMs;
}

function render(s: Snapshot) {
  const view = s.state === "paused" ? "paused" : s.state === "running" ? s.phase! : s.state;
  root.dataset.phase = view;

  const label =
    s.state === "idle" ? "準備開始" :
    s.state === "paused" ? "已暫停" :
    s.state === "awaitingStart" ? "休息結束" : PHASE_LABEL[s.phase!];
  $("phase-label").textContent = label;

  const total = phaseTotal(s.phase);
  const remaining = s.remainingMs ?? total;
  $("time").textContent = fmt(remaining);
  const progress = s.state === "idle" || s.state === "awaitingStart" ? 0 : 1 - remaining / total;
  $("ring-progress").setAttribute("stroke-dashoffset", String(RING * progress));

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
}

async function call(cmd: string) {
  $("error").textContent = "";
  try {
    render(await invoke<Snapshot>(cmd));
  } catch (err) {
    $("error").textContent = typeof err === "object" ? "目前狀態不能這樣操作" : String(err);
  }
}

function fillSettings() {
  const f = $<HTMLFormElement>("settings-form").elements as unknown as Record<string, HTMLInputElement>;
  f.focus.value = String(config.focusMs / MIN);
  f.short.value = String(config.shortBreakMs / MIN);
  f.long.value = String(config.longBreakMs / MIN);
  f.every.value = String(config.longBreakEvery);
  f.auto.checked = config.autoStartFocus;
  const sound = loadPrefs();
  f.sound.checked = sound.enabled;
  f.volume.value = String(sound.volume);
}

async function saveSettings(e: SubmitEvent) {
  e.preventDefault();
  const f = (e.target as HTMLFormElement).elements as unknown as Record<string, HTMLInputElement>;
  const next: TimerConfig = {
    focusMs: Number(f.focus.value) * MIN,
    shortBreakMs: Number(f.short.value) * MIN,
    longBreakMs: Number(f.long.value) * MIN,
    longBreakEvery: Number(f.every.value),
    autoStartFocus: f.auto.checked,
  };
  try {
    await invoke("timer_set_config", { config: next });
    config = next;
    savePrefs({ enabled: f.sound.checked, volume: Number(f.volume.value) });
    $("settings-msg").textContent = "";
    $<HTMLDialogElement>("settings").close();
    render(await invoke<Snapshot>("timer_snapshot"));
  } catch {
    $("settings-msg").textContent = "設定值不正確";
  }
}

window.addEventListener("DOMContentLoaded", async () => {
  $("ring-progress").setAttribute("stroke-dasharray", String(RING));
  config = await invoke<TimerConfig>("timer_get_config");

  $("btn-start").addEventListener("click", () => call("timer_start"));
  $("overlay-start").addEventListener("click", () => call("timer_start"));
  $("btn-pause").addEventListener("click", () => call("timer_pause"));
  $("btn-resume").addEventListener("click", () => call("timer_resume"));
  $("btn-skip").addEventListener("click", () => call("timer_skip_break"));
  $("btn-stop").addEventListener("click", () => call("timer_stop"));
  $("overlay-stop").addEventListener("click", () => call("timer_stop"));
  $<HTMLFormElement>("settings-form").addEventListener("submit", saveSettings);
  $("btn-settings").addEventListener("click", () => {
    fillSettings();
    $("settings-msg").textContent = "變更會在下一段開始時生效";
    $<HTMLDialogElement>("settings").showModal();
  });
  $("settings-cancel").addEventListener("click", () => $<HTMLDialogElement>("settings").close());

  // Chime only for time-driven transitions, not for the user's own clicks.
  await listen<TimerEvent[]>("timer:events", (e) => {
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
});
