// F2 profile picker (top-left) and editor dialog.
import { invoke } from "@tauri-apps/api/core";

export type TimerConfig = {
  focusMs: number;
  shortBreakMs: number;
  longBreakMs: number;
  longBreakEvery: number;
  autoStartFocus: boolean;
};
type AppRule = { name: string; exe: string };
export type Profile = {
  id: number | null;
  name: string;
  builtin: boolean;
  timer: TimerConfig;
  siteBlock: string[];
  siteAllow: string[];
  appBlock: AppRule[];
  appAllow: AppRule[];
  aiWait: string;
};
type ProfileList = { profiles: Profile[]; activeId: number | null };
type ProfileError = { type: string; value?: string; domain?: string };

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
    case "blockedAndAllowed": return `${e.domain} 不能同時在封鎖與允許清單裡`;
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

function fillEditor(p: Profile) {
  const f = $<HTMLFormElement>("profile-form").elements as unknown as Record<string, HTMLInputElement>;
  f.name.value = p.name;
  f.siteBlock.value = p.siteBlock.join("\n");
  f.siteAllow.value = p.siteAllow.join("\n");
  f.aiWait.value = p.aiWait;
  const apps = [
    p.appBlock.length ? `封鎖：${p.appBlock.map((a) => a.name).join("、")}` : "封鎖：（無）",
    p.appAllow.length ? `允許：${p.appAllow.map((a) => a.name).join("、")}` : "允許：（無）",
  ];
  $("profile-apps").textContent = `${apps.join("；")}（F3 完成後可編輯）`;
  $<HTMLButtonElement>("profile-delete").hidden = p.builtin;
  $("profile-msg").textContent = "";
}

function readEditor(base: Profile): Profile {
  const f = $<HTMLFormElement>("profile-form").elements as unknown as Record<string, HTMLInputElement>;
  return {
    ...base,
    name: f.name.value,
    siteBlock: lines(f.siteBlock.value),
    siteAllow: lines(f.siteAllow.value),
    aiWait: f.aiWait.value,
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

  $("btn-profile-edit").addEventListener("click", () => {
    fillEditor(ctx.get());
    dialog.showModal();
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
      fillEditor(ctx.get());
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
