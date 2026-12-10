// F2 profile picker (top-left) and editor dialog.
import { invoke } from "@tauri-apps/api/core";

export type TimerConfig = {
  focusMs: number;
  shortBreakMs: number;
  longBreakMs: number;
  longBreakEvery: number;
  autoStartFocus: boolean;
};
export type Profile = {
  id: number | null;
  name: string;
  builtin: boolean;
  timer: TimerConfig;
  /** Ids from the service library. */
  blockedServices: number[];
  /** Extra blocked domains, browser only. */
  otherDomains: string[];
  aiWait: string;
  /** Old "always allow" entries the user still has to review. */
  reviewAllow: string[];
};
type Service = { id: number; name: string };
export type ProfileList = { profiles: Profile[]; activeId: number | null };
type ProfileError = { type: string; value?: string };

/** Hooks into the rest of the UI. */
export type Ctx = {
  get: () => Profile;
  set: (p: Profile) => void;
  /** Re-render after the active profile changed (timer lengths may differ). */
  refresh: () => Promise<void>;
  /** Says something briefly (a refusal or a result). */
  notify: (message: string) => void;
};

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

export function errorText(err: unknown): string {
  const e = err as ProfileError;
  switch (e?.type) {
    case "invalidName": return "名稱需要 1 到 30 個字";
    case "invalidTimer": return "時間格式是 分:秒，範圍 0:05 到 240:00";
    case "invalidDomain": return `「${e.value}」不是有效的網域`;
    case "unknownService": return "勾選的服務已被刪除，請關閉後重新開啟編輯視窗";
    case "nameTaken": return "已經有同名的設定檔";
    case "builtinUndeletable": return "內建設定檔不能刪除";
    case "locked": return "專注中或休息中不能切換或刪除設定檔";
    case "notFound": return "找不到這個設定檔";
    default: return "儲存失敗，請再試一次";
  }
}

const lines = (text: string) => text.split("\n").map((s) => s.trim()).filter(Boolean);

export const LOCK_REASON = "專注中或休息中不能切換設定檔，這一輪結束後再換。";

/** How one profile shows in the side panel. */
export function pickState(p: Profile, activeId: number | null, locked: boolean) {
  const current = p.id === activeId;
  const blocked = locked && !current;
  return { current, blocked, title: current ? "使用中" : blocked ? LOCK_REASON : `切換到「${p.name}」` };
}

// The side panel (a <dialog>, so Esc, focus and the window keys behave).
let ctxRef: Ctx;
let profiles: Profile[] = [];
let locked = false;
const drawer = () => $<HTMLDialogElement>("profile-drawer");

async function load(ctx: Ctx) {
  const list = await invoke<ProfileList>("profiles_list");
  profiles = list.profiles;
  const active = list.profiles.find((p) => p.id === list.activeId) ?? list.profiles[0];
  ctx.set(active);
  renderList();
}

async function pick(p: Profile) {
  if (p.id === ctxRef.get().id) return drawer().close();
  if (locked) return ctxRef.notify(LOCK_REASON);
  try {
    ctxRef.set(await invoke<Profile>("profile_select", { id: p.id }));
    renderList();
    await ctxRef.refresh();
    drawer().close();
  } catch (err) {
    ctxRef.notify(errorText(err));
  }
}

function renderList() {
  const active = ctxRef.get();
  $("profile-name").textContent = active.name; // textContent only: names are user input
  $("profile-lock").hidden = !locked;
  $("profile-list").replaceChildren(
    ...profiles.map((p) => {
      const s = pickState(p, active.id, locked);
      const li = document.createElement("li");
      li.className = "profile-item";
      const choose = document.createElement("button");
      choose.type = "button";
      choose.className = "profile-pick";
      choose.textContent = p.name;
      choose.title = s.title;
      choose.setAttribute("aria-current", String(s.current));
      if (s.blocked) choose.setAttribute("aria-disabled", "true");
      choose.addEventListener("click", () => void pick(p));
      const edit = document.createElement("button");
      edit.type = "button";
      edit.className = "icon-inline";
      edit.textContent = "✎";
      edit.title = `編輯「${p.name}」`;
      edit.setAttribute("aria-label", edit.title);
      edit.addEventListener("click", () => void openEditor(p));
      li.append(choose, edit);
      return li;
    }),
  );
}

/** Switching is locked unless idle or waiting to start (matches the backend). */
export function setPickerLocked(next: boolean) {
  if (next === locked) return;
  locked = next;
  if (ctxRef) renderList();
}

const form = () =>
  $<HTMLFormElement>("profile-form").elements as unknown as Record<string, HTMLInputElement>;

/** Old allow-list entries still shown in the open editor. */
let review: string[] = [];

function renderReview() {
  $("profile-review").hidden = review.length === 0;
  $("profile-review-list").replaceChildren(
    ...review.map((domain) => {
      const li = document.createElement("li");
      const text = document.createElement("span");
      text.textContent = domain; // textContent only: imported user data
      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "ghost small";
      remove.textContent = "移除";
      remove.addEventListener("click", () => {
        review = review.filter((d) => d !== domain);
        renderReview();
      });
      li.append(text, remove);
      return li;
    }),
  );
}

function checkedServices(): number[] {
  return [...document.querySelectorAll<HTMLInputElement>("#profile-services input:checked")].map(
    (c) => Number(c.value),
  );
}

/** Warns (without blocking the save) when the AI-wait sites would be blocked. */
async function updateAiWarning() {
  const warn = $("profile-ai-warn");
  try {
    const sites = await invoke<string[]>("profile_ai_warning", {
      blockedServices: checkedServices(),
      otherDomains: lines(form().otherDomains.value),
    });
    warn.hidden = sites.length === 0;
    warn.textContent = `注意：這會擋到等 AI 時要用的網站（${sites.join("、")}）。`;
  } catch {
    warn.hidden = true;
  }
}

async function fillEditor(p: Profile) {
  const f = form();
  f.name.value = p.name;
  f.otherDomains.value = p.otherDomains.join("\n");
  f.aiWait.value = p.aiWait;
  const services = await invoke<Service[]>("services_list");
  $("profile-services").replaceChildren(
    ...services.map((s) => {
      const label = document.createElement("label");
      const box = document.createElement("input");
      box.type = "checkbox";
      box.value = String(s.id);
      box.checked = p.blockedServices.includes(s.id);
      label.append(box, document.createTextNode(s.name)); // text node: names are user input
      return label;
    }),
  );
  review = [...p.reviewAllow];
  renderReview();
  $("profile-title").textContent = p.id === null ? "新增設定檔" : "編輯設定檔";
  $<HTMLButtonElement>("profile-delete").hidden = p.builtin || p.id === null;
  $<HTMLButtonElement>("profile-copy").hidden = p.id === null;
  $("profile-msg").textContent = "";
  await updateAiWarning();
}

function readEditor(base: Profile): Profile {
  const f = form();
  return {
    ...base,
    name: f.name.value,
    blockedServices: checkedServices(),
    otherDomains: lines(f.otherDomains.value),
    aiWait: f.aiWait.value,
    reviewAllow: review,
  };
}

/** The profile open in the editor (not always the active one). */
let editing: Profile;

async function openEditor(p: Profile) {
  editing = p;
  try {
    await fillEditor(p);
    $<HTMLDialogElement>("profile-dialog").showModal();
  } catch (err) {
    ctxRef.notify(errorText(err));
  }
}

/** A new profile starts from the active one's settings, with no name. */
function blankProfile(): Profile {
  return { ...ctxRef.get(), id: null, builtin: false, name: "", reviewAllow: [] };
}

/** After creating a profile: use it, unless a round is going on. */
async function switchToNew(saved: Profile) {
  if (locked) {
    ctxRef.notify(`已建立「${saved.name}」。${LOCK_REASON}`);
    return;
  }
  await invoke("profile_select", { id: saved.id }).catch(() => {});
}

export async function initProfiles(ctx: Ctx) {
  ctxRef = ctx;
  await load(ctx);
  const dialog = $<HTMLDialogElement>("profile-dialog");
  const fail = (err: unknown) => ($("profile-msg").textContent = errorText(err));
  /** Reloads the list (and the timer, if the active profile changed). */
  const reload = async () => {
    await load(ctx);
    await ctx.refresh();
  };

  $("btn-profiles").addEventListener("click", () => {
    renderList();
    drawer().showModal();
  });
  // A click on the dimmed area outside the panel closes it.
  drawer().addEventListener("click", (e) => {
    if (e.target === drawer()) drawer().close();
  });
  $("profile-close").addEventListener("click", () => drawer().close());
  $("profile-new").addEventListener("click", () => void openEditor(blankProfile()));

  $("profile-services").addEventListener("change", updateAiWarning);
  $("profile-manage-services").addEventListener("click", () => {
    invoke("open_blocking_window").catch(() => {
      $("profile-msg").textContent = "無法開啟封鎖設定視窗";
    });
  });
  let typing: number | undefined;
  form().otherDomains.addEventListener("input", () => {
    clearTimeout(typing);
    typing = window.setTimeout(updateAiWarning, 400);
  });
  $("profile-cancel").addEventListener("click", () => dialog.close());

  $<HTMLFormElement>("profile-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    try {
      const saved = await invoke<Profile>("profile_save", { profile: readEditor(editing) });
      if (editing.id === null) await switchToNew(saved);
      await reload();
      dialog.close();
    } catch (err) {
      fail(err);
    }
  });

  $("profile-copy").addEventListener("click", async () => {
    const draft = readEditor(editing);
    if (draft.name === editing.name) draft.name = `${draft.name}（副本）`;
    try {
      const saved = await invoke<Profile>("profile_save", {
        profile: { ...draft, id: null, builtin: false },
      });
      await switchToNew(saved);
      await reload();
      editing = saved;
      await fillEditor(saved);
    } catch (err) {
      fail(err);
    }
  });

  // Two-step delete: the first click arms the button, the second deletes.
  const del = $<HTMLButtonElement>("profile-delete");
  dialog.addEventListener("close", () => {
    del.dataset.armed = "";
    del.textContent = "刪除";
  });
  del.addEventListener("click", async () => {
    if (!del.dataset.armed) {
      del.dataset.armed = "1";
      del.textContent = "再按一次確認刪除";
      return;
    }
    try {
      await invoke("profile_delete", { id: editing.id });
      await reload();
      dialog.close();
    } catch (err) {
      fail(err);
    }
  });
}
