// The 桌面小精靈 page: one switch that starts PomoChibi (installed on its
// own) and closes it again, and a file picker for when its installer's
// record is not found. Turning it on needs the plugin consent: without it,
// the explanation is shown first, and only agreeing turns both on.
// The backend (sprite.rs) decides which exe may be started.
import { invoke } from "@tauri-apps/api/core";
import { askConsent, getConsent } from "./privacy.ts";

export type Status = {
  /** On, and the plugin consent stands. */
  enabled: boolean;
  /** The exe that would be started. */
  exe: string | null;
  found: "installed" | "picked" | null;
};

/** The line under the switch: which exe would be started. */
export function exeText(s: Status): string {
  if (s.exe === null) return "找不到 PomoChibi。請先安裝，或按「選擇執行檔」指定位置。";
  const where = s.found === "installed" ? "已安裝的 PomoChibi" : "你選的 PomoChibi";
  return `會啟動${where}：${s.exe}`;
}

/** The backend's errors are plain text meant for the user. */
export function errorText(e: unknown): string {
  return typeof e === "string" && e !== "" ? e : "發生錯誤，請再試一次。";
}

export type SwitchDeps = {
  status(): Promise<Status>;
  consented(): Promise<boolean>;
  /** Shows the plugin explanation; true only if agreed and saved. */
  ask(): Promise<boolean>;
  set(on: boolean): Promise<Status>;
};

/** What the switch shows after a try, and why when it did not happen. */
export type Outcome = { on: boolean; message: string; status?: Status };

/**
 * Turning on: nothing to start, nothing is asked; without consent, the
 * explanation comes first, and refusing changes nothing.
 */
export async function switchOn(d: SwitchDeps): Promise<Outcome> {
  try {
    const before = await d.status();
    if (before.exe === null) return { on: false, message: exeText(before), status: before };
    if (!(await d.consented()) && !(await d.ask())) {
      return { on: false, message: "尚未同意讀取計時狀態，桌面小精靈維持關閉。" };
    }
    const after = await d.set(true);
    return { on: after.enabled, message: "已啟動桌面小精靈。", status: after };
  } catch (e) {
    return { on: false, message: errorText(e) };
  }
}

/** Turning off asks the sprite to quit (one the user started only stops following). */
export async function switchOff(d: SwitchDeps): Promise<Outcome> {
  try {
    const after = await d.set(false);
    return { on: after.enabled, message: "已停止跟隨番茄鐘。", status: after };
  } catch (e) {
    return { on: true, message: errorText(e) };
  }
}

const deps: SwitchDeps = {
  status: () => invoke<Status>("sprite_status"),
  consented: () => getConsent("pluginObserve"),
  ask: () => askConsent("pluginObserve"),
  set: (enabled) => invoke<Status>("sprite_set", { enabled }),
};

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

function render(s: Status) {
  $<HTMLInputElement>("sprite-enabled").checked = s.enabled;
  $("sprite-exe").textContent = exeText(s);
  // The installed one is always started first: picking another would do nothing.
  $("sprite-pick").hidden = s.found === "installed";
}

/** Fills the page from the backend's current state. */
export async function refreshSprite() {
  try {
    render(await deps.status());
  } catch {
    $("sprite-exe").textContent = "無法讀取桌面小精靈的設定。";
  }
}

/** Wires the page once. */
export function mountSprite() {
  const toggle = $<HTMLInputElement>("sprite-enabled");
  const msg = $("sprite-msg");
  toggle.addEventListener("change", async () => {
    const want = toggle.checked;
    toggle.checked = !want; // shows the real state until it is done
    toggle.disabled = true;
    msg.textContent = "";
    const r = want ? await switchOn(deps) : await switchOff(deps);
    toggle.checked = r.on;
    toggle.disabled = false;
    msg.textContent = r.message;
    if (r.status) render(r.status);
  });
  $("sprite-pick").addEventListener("click", async () => {
    msg.textContent = "";
    try {
      const s = await invoke<Status | null>("sprite_pick");
      if (s) {
        render(s);
        msg.textContent = "已儲存執行檔位置。";
      }
    } catch (e) {
      msg.textContent = errorText(e);
    }
  });
}
