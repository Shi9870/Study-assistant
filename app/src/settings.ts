// The settings window: categories on the left, one page on the right, and
// 確定 / 取消 / 套用 at the bottom. The 計時, 提醒 and 離開與閒置 pages are
// saved with 套用 or 確定; the other pages apply their switches at once.
// Leaving with changes not yet applied asks first.
import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { setBlocked } from "./blocked.ts";
import { loadAlerts, loadKeepAwake, saveAlerts, saveKeepAwake } from "./local-prefs";
import { type Profile, type ProfileList, errorText } from "./profiles-ui";
import { onConsentChanged, renderPrivacySwitches } from "./privacy";
import { mountPhone, refreshPhone } from "./phone-ui";
import { mountSprite, refreshSprite } from "./sprite-ui";
import { cancelCapture, mountHotkeys, refreshHotkeys } from "./hotkeys-ui";
import { loadPrefs, play, savePrefs, unlock } from "./sound";
import {
  CATEGORIES,
  type CategoryId,
  TIMER_FIELDS,
  type Values,
  changedFields,
  check,
  timerValues,
} from "./settings-model";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const field = (name: keyof Values) =>
  document.querySelector<HTMLInputElement>(`input[name="${name}"]`)!;

/** The profile the 計時 page was filled from (its timer is what gets saved). */
let profileId: number | null = null;
/** The values as last saved; anything else is an unapplied change. */
let saved: Values;

function read(): Values {
  const text = (n: keyof Values) => field(n).value;
  const box = (n: keyof Values) => field(n).checked;
  return {
    focus: text("focus"),
    short: text("short"),
    long: text("long"),
    every: text("every"),
    auto: box("auto"),
    raise: box("raise"),
    toast: box("toast"),
    sound: box("sound"),
    volume: text("volume"),
    idle: text("idle"),
    keepAwake: box("keepAwake"),
  };
}

function fill(v: Partial<Values>) {
  for (const [name, value] of Object.entries(v) as [keyof Values, string | boolean][]) {
    const input = field(name);
    if (typeof value === "boolean") input.checked = value;
    else input.value = value;
  }
}

/** The line at the bottom: a problem (in the warning color) or a confirmation. */
function say(text: string, problem = true) {
  const msg = $("settings-msg");
  msg.textContent = text;
  msg.classList.toggle("warn", problem);
}

const dirty = () => changedFields(saved, read()).length > 0;
function updateButtons() {
  setBlocked($("btn-apply"), dirty() ? null : "沒有要套用的變更", (r) => say(r, false));
}

async function activeProfile(): Promise<Profile | null> {
  const list = await invoke<ProfileList>("profiles_list");
  return list.profiles.find((p) => p.id === list.activeId) ?? null;
}

function showProfile(p: Profile) {
  profileId = p.id;
  $("timer-profile").textContent = `這些時間屬於目前的設定檔「${p.name}」。`;
}

async function load() {
  const p = await activeProfile();
  if (p) showProfile(p);
  const alerts = loadAlerts();
  const sound = loadPrefs();
  saved = {
    ...(p ? timerValues(p.timer) : { focus: "", short: "", long: "", every: "", auto: false }),
    raise: alerts.raise,
    toast: alerts.toast,
    sound: sound.enabled,
    volume: String(sound.volume),
    idle: String(await invoke<number>("idle_threshold_get")),
    keepAwake: loadKeepAwake(),
  };
  fill(saved);
  updateButtons();
}

/** Saves the three form pages. Returns false (and shows why) on a problem. */
async function apply(): Promise<boolean> {
  const now = read();
  const changed = changedFields(saved, now);
  if (changed.length === 0) return true;
  const ok = check(now);
  if (!ok.ok) {
    show(ok.page);
    say(ok.message);
    return false;
  }
  try {
    if (changed.some((k) => (TIMER_FIELDS as readonly string[]).includes(k))) {
      // Save onto the latest copy of the profile, so other edits are kept.
      const list = await invoke<ProfileList>("profiles_list");
      const p = list.profiles.find((x) => x.id === profileId);
      if (!p) {
        show("timer");
        say("這個設定檔已經不在了，請重新打開設定");
        return false;
      }
      await invoke<Profile>("profile_save", { profile: { ...p, timer: ok.timer } });
    }
    savePrefs({ enabled: now.sound, volume: ok.volume });
    await saveAlerts({ raise: now.raise, toast: now.toast });
    await saveKeepAwake(now.keepAwake);
    await invoke("idle_threshold_set", { minutes: ok.idle });
  } catch (err) {
    say(errorText(err));
    return false;
  }
  saved = now;
  say("已套用", false);
  updateButtons();
  await emit("settings:changed");
  return true;
}

// Leaving: 確定, 取消 or the window's close button.
let leaving = false;
function askLeave(): Promise<boolean> {
  const dialog = $<HTMLDialogElement>("leave-confirm");
  return new Promise((resolve) => {
    const done = (leave: boolean) => {
      dialog.close();
      resolve(leave);
    };
    $("leave-stay").onclick = () => done(false);
    $("leave-discard").onclick = () => done(true);
    dialog.oncancel = (e) => {
      e.preventDefault();
      done(false);
    };
    dialog.showModal();
  });
}
async function leave(force = false) {
  if (leaving) return;
  if (!force && dirty() && !(await askLeave())) return;
  leaving = true;
  await cancelCapture(); // never leave the global keys let go
  await getCurrentWindow().destroy();
}

function show(id: CategoryId) {
  void cancelCapture();
  for (const c of CATEGORIES) {
    $(`page-${c.id}`).hidden = c.id !== id;
    $(`cat-${c.id}`).setAttribute("aria-current", String(c.id === id));
  }
  say("");
  if (id === "hotkeys") void refreshHotkeys();
  if (id === "phone") void refreshPhone();
  if (id === "sprite") void refreshSprite();
  if (id === "privacy") void renderPrivacySwitches($("privacy-switches"));
}

function mountCategories() {
  $("cat-list").replaceChildren(
    ...CATEGORIES.map((c) => {
      const li = document.createElement("li");
      const b = document.createElement("button");
      b.type = "button";
      b.id = `cat-${c.id}`;
      b.textContent = c.label;
      b.addEventListener("click", () => show(c.id));
      li.append(b);
      return li;
    }),
  );
}

window.addEventListener("DOMContentLoaded", async () => {
  mountCategories();
  mountPhone();
  mountSprite();
  mountHotkeys();
  await load();
  show("timer");

  $("cat-pane").addEventListener("input", updateButtons);
  $("cat-pane").addEventListener("change", updateButtons);
  $("btn-apply").addEventListener("click", () => void apply());
  $("btn-ok").addEventListener("click", async () => {
    if (await apply()) await leave(true);
  });
  $("btn-cancel").addEventListener("click", () => void leave());
  await getCurrentWindow().onCloseRequested(async (e) => {
    if (leaving) return;
    e.preventDefault();
    await leave();
  });

  $("open-blocking").addEventListener("click", () => {
    invoke("open_blocking_window").catch(() => {
      say("無法開啟封鎖設定視窗");
    });
  });
  document.addEventListener("pointerdown", unlock);
  $("sound-test").addEventListener("click", () => {
    play("breakEnd", { enabled: true, volume: Number(field("volume").value) });
  });

  // The profile was switched or edited in the timer window: refill the 計時
  // page, unless it holds changes not yet applied.
  await listen("profile:changed", async () => {
    const now = read();
    if (changedFields(saved, now).some((k) => (TIMER_FIELDS as readonly string[]).includes(k)))
      return;
    const p = await activeProfile();
    if (!p) return;
    showProfile(p);
    const t = timerValues(p.timer);
    saved = { ...saved, ...t };
    fill(t);
    updateButtons();
  });
  onConsentChanged(() => {
    if (!$("page-privacy").hidden) void renderPrivacySwitches($("privacy-switches"));
    if (!$("page-phone").hidden) void refreshPhone();
    // Withdrawing the plugin consent turns the sprite's switch off too.
    if (!$("page-sprite").hidden) void refreshSprite();
  });
});
