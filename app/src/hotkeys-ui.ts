// Hotkeys: the switch in settings, and F / A alone while the main window is
// in front (Ctrl+Alt+F / Ctrl+Alt+A work everywhere and are handled by the
// backend).
import { invoke } from "@tauri-apps/api/core";

export type Hotkey = "next" | "away";
type KeyStatus = { key: Hotkey; label: string; taken: boolean };
type Status = { enabled: boolean; keys: KeyStatus[] };

const ACTION: Record<Hotkey, string> = {
  next: "下一步：開始專注、暫停／繼續、我回來了（休息中不動作）",
  away: "離開一下：上廁所 10 分鐘",
};

type KeyLike = { key: string; ctrlKey: boolean; altKey: boolean; metaKey: boolean; repeat: boolean };

/**
 * F or A alone, not while typing in a field or with a dialog open, and not
 * a held-down key repeating.
 */
export function windowHotkey(e: KeyLike, typing: boolean, dialogOpen: boolean): Hotkey | null {
  if (typing || dialogOpen || e.repeat || e.ctrlKey || e.altKey || e.metaKey) return null;
  const k = e.key.toLowerCase();
  return k === "f" ? "next" : k === "a" ? "away" : null;
}

/** One line per key; a key another program holds says so. */
export function keyLines(s: Status): string[] {
  return s.keys.map((k) =>
    k.taken && s.enabled
      ? `${k.label}　已被其他程式使用，無法啟用。關掉那個程式後，把快捷鍵關掉再打開一次。`
      : `${k.label}　${ACTION[k.key]}`,
  );
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

function show(s: Status) {
  $<HTMLInputElement>("hotkeys-enabled").checked = s.enabled;
  $("hotkeys-list").replaceChildren(
    ...keyLines(s).map((line, i) => {
      const li = document.createElement("li");
      li.textContent = line;
      if (s.enabled && s.keys[i].taken) li.className = "warn";
      return li;
    }),
  );
}

export async function refreshHotkeys() {
  try {
    show(await invoke<Status>("hotkeys_status"));
  } catch {
    /* leave the section as it was */
  }
}

/** The switch applies at once, like the privacy switches. */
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
}

const typingIn = (t: EventTarget | null) =>
  t instanceof HTMLElement && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName));

/** F / A in the main window; `onResult` gets the new snapshot, or null if refused. */
export function listenWindowKeys(onResult: (snap: unknown | null) => void) {
  document.addEventListener("keydown", async (e) => {
    const dialogOpen = !!document.querySelector("dialog[open]");
    const key = windowHotkey(e, typingIn(e.target), dialogOpen);
    if (!key) return;
    e.preventDefault();
    try {
      onResult(await invoke("hotkey_press", { key }));
    } catch {
      onResult(null);
    }
  });
}
