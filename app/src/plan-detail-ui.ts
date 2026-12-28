// A confirmed block's details in the calendar window: the task, when, how
// long in focus and breaks, why it is there, and the task's progress. The
// block opens it by click, Enter or Space. A block that has not ended can
// be deleted from here, after asking. Titles and reasons are shown with
// textContent.
//
// `tasks:changed` and `timer:events` only make it read again from the app;
// their payloads are never used.

import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { setBlocked } from "./blocked.ts";
import { TASKS_CHANGED } from "./focus-task-model.ts";
import { type Task, planErrorText } from "./plan-model.ts";
import type { Progress } from "./progress-model.ts";
import {
  type PlannedView,
  type TimedProfile,
  DELETE_BLOCK,
  NO_REASONS,
  blockTime,
  deleteRefusal,
  planDetail,
  proposalErrorText,
} from "./proposal-model.ts";

type ProfileList = { profiles: TimedProfile[]; activeId: number | null };

export type DetailDeps = {
  toast: (text: string) => void;
  confirm: (title: string, text: string, yes: string) => Promise<boolean>;
  /** Opens the task's own dialog; false if the task is gone. */
  openTask: (taskId: number) => boolean;
  /** The plan changed: show the week again. */
  changed: () => void;
};

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "") => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
};
const dialog = () => $<HTMLDialogElement>("plan-detail-dialog");

let deps: DetailDeps;
let shown: PlannedView | null = null;
/** Drops answers to reads that a newer one has replaced. */
let reading = 0;

const say = (id: string, text: string) => {
  $(id).textContent = text;
};

/** What is known before reading: the block itself. */
function sketch(b: PlannedView) {
  say("plan-detail-title", b.title);
  say("plan-detail-status", "");
  say("plan-detail-when", blockTime(b));
  say("plan-detail-rounds", `${b.rounds} 輪`);
  for (const id of ["plan-detail-breakdown", "plan-detail-profile", "plan-detail-progress"]) {
    say(id, "讀取中…");
  }
  $("plan-detail-reasons").replaceChildren();
  $("plan-detail-noreasons").hidden = true;
}

async function fill() {
  const b = shown;
  if (!b) return;
  const seq = ++reading;
  try {
    const [tasks, ps, progress] = await Promise.all([
      invoke<Task[]>("tasks_list"),
      invoke<ProfileList>("profiles_list"),
      invoke<Progress[]>("progress_list"),
    ]);
    if (seq !== reading || shown !== b) return;
    const task = tasks.find((t) => t.id === b.taskId);
    if (!task) {
      dialog().close();
      deps.toast("這個任務已經刪除");
      return;
    }
    const titles = new Map(tasks.map((t) => [t.id, t.title]));
    const d = planDetail(
      b,
      task,
      ps.profiles,
      ps.activeId,
      progress.find((p) => p.taskId === b.taskId) ?? null,
      (id) => titles.get(id) ?? "已刪除的任務",
    );
    say("plan-detail-title", d.title);
    say("plan-detail-status", d.status ?? "");
    say("plan-detail-when", d.when);
    say("plan-detail-rounds", d.rounds);
    say("plan-detail-breakdown", d.breakdown);
    say("plan-detail-profile", d.profile);
    say("plan-detail-progress", d.progress);
    $("plan-detail-reasons").replaceChildren(...d.reasons.map((r) => el("li", "", r)));
    say("plan-detail-noreasons", NO_REASONS);
    $("plan-detail-noreasons").hidden = d.reasons.length > 0;
  } catch (e) {
    if (seq === reading) deps.toast(planErrorText(e));
  }
}

async function remove() {
  const b = shown;
  if (!b) return;
  const ok = await deps.confirm(DELETE_BLOCK.title, DELETE_BLOCK.text, DELETE_BLOCK.yes);
  if (!ok || shown !== b) return;
  try {
    await invoke("plan_block_delete", { id: b.id });
  } catch (e) {
    deps.toast(proposalErrorText(e));
    return;
  }
  dialog().close();
  deps.toast("已刪除這個計畫時段");
  deps.changed();
  void emit(TASKS_CHANGED); // a nudge only: the other windows read again
}

export function openPlanDetail(b: PlannedView) {
  shown = b;
  sketch(b);
  setBlocked($("plan-detail-delete"), deleteRefusal(b, Date.now()), deps.toast);
  dialog().showModal();
  $("plan-detail-close").focus();
  void fill();
}

export function mountPlanDetail(d: DetailDeps) {
  deps = d;
  dialog().addEventListener("close", () => {
    shown = null;
  });
  $("plan-detail-close").addEventListener("click", () => dialog().close());
  $("plan-detail-delete").addEventListener("click", () => void remove());
  $("plan-detail-task").addEventListener("click", () => {
    const b = shown;
    if (!b) return;
    dialog().close();
    if (!deps.openTask(b.taskId)) deps.toast("這個任務已經刪除");
  });
  // Progress moves with focus rounds and changes in other windows.
  const again = () => {
    if (dialog().open) void fill();
  };
  void listen("timer:events", again);
  void listen(TASKS_CHANGED, again);
}
