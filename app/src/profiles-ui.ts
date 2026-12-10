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

async function load(ctx: Ctx) {
  const list = await invoke<ProfileList>("profiles_list");
  const active = list.profiles.find((p) => p.id === list.activeId) ?? list.profiles[0];
  ctx.set(active);
  const select = $<HTMLSelectElement>("profile-select");
  select.replaceChildren(
    ...list.profiles.map((p) => {
      const o = document.createElement("option");
      o.value = String(p.id);
      o.textContent = p.name; // textContent only: names are user input
      return o;
    }),
  );
  select.value = String(active.id);
}

/** The picker is locked unless idle or waiting to start (matches the backend). */
export function setPickerLocked(locked: boolean) {
  const select = $<HTMLSelectElement>("profile-select");
  select.disabled = locked;
  select.title = locked ? "專注中或休息中不能切換設定檔" : "專注設定檔";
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
  $<HTMLButtonElement>("profile-delete").hidden = p.builtin;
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

export async function initProfiles(ctx: Ctx) {
  await load(ctx);
  const dialog = $<HTMLDialogElement>("profile-dialog");
  const fail = (err: unknown) => ($("profile-msg").textContent = errorText(err));

  $<HTMLSelectElement>("profile-select").addEventListener("change", async (e) => {
    const select = e.target as HTMLSelectElement;
    try {
      ctx.set(await invoke<Profile>("profile_select", { id: Number(select.value) }));
      await ctx.refresh();
    } catch (err) {
      select.value = String(ctx.get().id);
      $("error").textContent = errorText(err);
    }
  });

  $("btn-profile-edit").addEventListener("click", async () => {
    try {
      await fillEditor(ctx.get());
      dialog.showModal();
    } catch (err) {
      $("error").textContent = errorText(err);
    }
  });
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
      await invoke<Profile>("profile_save", { profile: readEditor(ctx.get()) });
      await load(ctx);
      dialog.close();
    } catch (err) {
      fail(err);
    }
  });

  $("profile-copy").addEventListener("click", async () => {
    const draft = readEditor(ctx.get());
    if (draft.name === ctx.get().name) draft.name = `${draft.name}（副本）`;
    try {
      const saved = await invoke<Profile>("profile_save", {
        profile: { ...draft, id: null, builtin: false },
      });
      await invoke("profile_select", { id: saved.id }).catch(() => {});
      await load(ctx);
      await ctx.refresh();
      await fillEditor(ctx.get());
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
      await invoke("profile_delete", { id: ctx.get().id });
      await load(ctx);
      await ctx.refresh();
      dialog.close();
    } catch (err) {
      fail(err);
    }
  });
}
