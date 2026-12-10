// Global open-hours preferences in the blocking-settings window:
// the unlock level and the optional weekend early opening.
import { invoke } from "@tauri-apps/api/core";

type Level = "lenient" | "standard" | "strict";
type Prefs = { unlockLevel: Level; earlyOpen: { enabled: boolean; rounds: number } };
type Stored = { current: Prefs; pending: { from: string; prefs: Prefs } | null };

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/** The rounds box works only with the early opening ticked; it says so. */
function lockRounds(locked: boolean) {
  const rounds = $<HTMLInputElement>("pref-rounds");
  rounds.disabled = locked;
  rounds.title = locked ? "先勾選左邊的方塊，才能設定幾輪後提早開放" : "";
}

/** Shows the waiting version if there is one, so editing continues from it. */
function render(s: Stored) {
  const p = s.pending?.prefs ?? s.current;
  $<HTMLSelectElement>("pref-level").value = p.unlockLevel;
  $<HTMLInputElement>("pref-early").checked = p.earlyOpen.enabled;
  $<HTMLInputElement>("pref-rounds").value = String(p.earlyOpen.rounds);
  lockRounds(!p.earlyOpen.enabled);
  $("pref-msg").textContent = s.pending ? `這是放寬的修改，${s.pending.from} 起生效。` : "";
  $<HTMLButtonElement>("pref-cancel").hidden = !s.pending;
}

function read(): Prefs {
  const rounds = Number($<HTMLInputElement>("pref-rounds").value);
  return {
    unlockLevel: $<HTMLSelectElement>("pref-level").value as Level,
    earlyOpen: {
      enabled: $<HTMLInputElement>("pref-early").checked,
      rounds: Number.isFinite(rounds) && rounds > 0 ? Math.round(rounds) : 4,
    },
  };
}

async function run(command: string, args: Record<string, unknown> = {}, saved = "") {
  try {
    const s = await invoke<Stored>(command, args);
    render(s);
    if (saved && !s.pending) $("pref-msg").textContent = saved;
  } catch {
    $("pref-msg").textContent = "無法儲存設定，請再試一次。";
  }
}

export function initPrefs() {
  $("pref-early").addEventListener("change", () => {
    lockRounds(!$<HTMLInputElement>("pref-early").checked);
  });
  $("pref-save").addEventListener("click", () =>
    run("blocking_prefs_save", { prefs: read() }, "已儲存。"),
  );
  $("pref-cancel").addEventListener("click", () => run("blocking_prefs_cancel"));
  void run("blocking_prefs_get");
}
