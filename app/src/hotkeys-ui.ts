// Hotkeys: the page in the settings window (switch, change a key, back to the
// defaults), and the main key alone while the main window is in front (the
// global combinations work everywhere and are handled by the backend).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { setBlocked } from "./blocked.ts";

export type Hotkey = "next" | "away";
type KeyStatus = { key: Hotkey; label: string; windowKey: string; taken: boolean };
export type Status = { enabled: boolean; keys: KeyStatus[] };

const ACTION: Record<Hotkey, string> = {
  next: "下一步：開始專注、暫停／繼續、我回來了（休息中不動作）",
  away: "離開一下：上廁所 10 分鐘",
};

type KeyLike = {
  key: string;
  code: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
  repeat: boolean;
};

/** "F", "5" or "F5" for a physical key, or null for any other key. */
export function keyName(code: string): string | null {
  const m = /^(?:Key([A-Z])|Digit(\d)|(F(?:[1-9]|1[0-2])))$/.exec(code);
  return m ? (m[1] ?? m[2] ?? m[3]) : null;
}

/**
 * The main key alone, not while typing in a field or with a dialog open, and
 * not a held-down key repeating. `keys` maps a main key to its action.
 */
export function windowHotkey(
  e: KeyLike,
  typing: boolean,
  dialogOpen: boolean,
  keys: Record<string, Hotkey>,
): Hotkey | null {
  if (typing || dialogOpen || e.repeat || e.ctrlKey || e.altKey || e.metaKey) return null;
  const name = keyName(e.code);
  return name ? (keys[name] ?? null) : null;
}

export function windowKeys(s: Status): Record<string, Hotkey> {
  return Object.fromEntries(s.keys.map((k) => [k.windowKey, k.key]));
}

/**
 * What a key press in the "press the new combination" step means: still
 * waiting (only modifiers so far), cancel (Esc alone), or a combination for
 * the backend to check.
 */
export function readCombo(
  e: KeyLike,
): { kind: "wait" } | { kind: "cancel" } | { kind: "combo"; combo: string } {
  const mods = e.ctrlKey || e.altKey || e.shiftKey || e.metaKey;
  if (e.key === "Escape" && !mods) return { kind: "cancel" };
  if (["Control", "Alt", "Shift", "Meta", "AltGraph"].includes(e.key)) return { kind: "wait" };
  const parts: string[] = [];
  if (e.metaKey) parts.push("Win");
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  parts.push(keyName(e.code) ?? e.code);
  return { kind: "combo", combo: parts.join("+") };
}

/** The text after the combination; a key another program holds says so. */
export function keyNote(k: KeyStatus, enabled: boolean): string {
  return k.taken && enabled ? "已被其他程式使用，無法啟用。請按「更換」換一組。" : ACTION[k.key];
}

export function windowHint(s: Status): string {
  const [a, b] = s.keys.map((k) => k.windowKey);
  return `主視窗在最前面時，直接按 ${a} 或 ${b} 也可以。`;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/** The key waiting for a new combination, if any. */
let capturing: Hotkey | null = null;
let last: Status | null = null;

function say(text: string, problem: boolean) {
  const msg = $("hotkeys-msg");
  msg.textContent = text;
  msg.classList.toggle("warn", problem);
}

function show(s: Status) {
  last = s;
  $<HTMLInputElement>("hotkeys-enabled").checked = s.enabled;
  $("hotkeys-window-hint").textContent = windowHint(s);
  $("hotkeys-list").replaceChildren(
    ...s.keys.map((k) => {
      const li = document.createElement("li");
      li.className = "hotkey-row";
      const combo = document.createElement("kbd");
      combo.textContent = capturing === k.key ? "請按下新的組合鍵…（Esc 取消）" : k.label;
      if (capturing === k.key) combo.className = "waiting";
      const note = document.createElement("span");
      note.className = "hint left";
      note.textContent = keyNote(k, s.enabled);
      if (s.enabled && k.taken) li.classList.add("warn");
      const change = document.createElement("button");
      change.type = "button";
      change.className = "small";
      change.textContent = capturing === k.key ? "取消" : "更換";
      const busy = capturing !== null && capturing !== k.key;
      setBlocked(change, busy ? "先完成或取消正在更換的那一個快捷鍵。" : null, (r) => say(r, true));
      change.addEventListener("click", () =>
        capturing === k.key ? void cancelCapture() : void startCapture(k.key),
      );
      const text = document.createElement("div");
      text.append(combo, note);
      li.append(text, change);
      return li;
    }),
  );
}

export async function refreshHotkeys() {
  try {
    show(await invoke<Status>("hotkeys_status"));
  } catch {
    /* leave the page as it was */
  }
}

async function startCapture(key: Hotkey) {
  capturing = key;
  say("", false);
  // Let go of the global keys, so pressing the old one does not act.
  await invoke("hotkeys_capture", { on: true }).catch(() => {});
  if (last) show(last);
}

/** Stops waiting for a combination and takes the keys back. */
export async function cancelCapture() {
  if (capturing === null) return;
  capturing = null;
  await invoke("hotkeys_capture", { on: false }).catch(() => {});
  await refreshHotkeys();
}

async function onCaptureKey(e: KeyboardEvent) {
  if (capturing === null) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.repeat) return;
  const read = readCombo(e);
  if (read.kind === "wait") return;
  if (read.kind === "cancel") return void cancelCapture();
  const key = capturing;
  capturing = null;
  try {
    const s = await invoke<Status>("hotkey_set", { key, combo: read.combo });
    show(s);
    const now = s.keys.find((k) => k.key === key)!;
    say(`已改成 ${now.label}，立即生效。`, false);
  } catch (err) {
    await refreshHotkeys();
    say(String(err), true);
  }
}

/** The switch, 更換 and 還原預設 apply at once, like the privacy switches. */
export function mountHotkeys() {
  const box = $<HTMLInputElement>("hotkeys-enabled");
  box.addEventListener("change", async () => {
    box.disabled = true;
    try {
      show(await invoke<Status>("hotkeys_set_enabled", { enabled: box.checked }));
    } catch {
      box.checked = !box.checked;
    }
    box.disabled = false;
  });
  $("hotkeys-reset").addEventListener("click", async () => {
    await cancelCapture();
    try {
      show(await invoke<Status>("hotkeys_reset"));
      say("已還原成 Ctrl+Alt+F 與 Ctrl+Alt+A。", false);
    } catch (err) {
      say(String(err), true);
    }
  });
  // Capture phase, so the press never reaches anything else on the page.
  document.addEventListener("keydown", (e) => void onCaptureKey(e), true);
  window.addEventListener("blur", () => void cancelCapture());
}

const typingIn = (t: EventTarget | null) =>
  t instanceof HTMLElement &&
  (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName));

/**
 * The main key alone in the main window, following the settings.
 * `onResult` gets the new snapshot, or null if refused, and the key pressed.
 */
export async function listenWindowKeys(onResult: (snap: unknown | null, pressed: string) => void) {
  let keys: Record<string, Hotkey> = { F: "next", A: "away" };
  try {
    keys = windowKeys(await invoke<Status>("hotkeys_status"));
  } catch {
    /* keep the defaults */
  }
  await listen<Status>("hotkeys:changed", (e) => (keys = windowKeys(e.payload)));
  document.addEventListener("keydown", async (e) => {
    const dialogOpen = !!document.querySelector("dialog[open]");
    const key = windowHotkey(e, typingIn(e.target), dialogOpen, keys);
    if (!key) return;
    e.preventDefault();
    const pressed = keyName(e.code) ?? e.key;
    try {
      onResult(await invoke("hotkey_press", { key }), pressed);
    } catch {
      onResult(null, pressed);
    }
  });
}
