// A task's progress in the calendar window: the 進度 part of the task dialog
// and the 調整進度 dialog with its history. Reasons and titles are shown
// with textContent only.

import { invoke } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { TASKS_CHANGED } from "./focus-task-model.ts";
import type { Task } from "./plan-model.ts";
import {
  type Adjustment,
  type AdjustForm,
  type Progress,
  MAX_DELTA,
  MAX_REASON,
  adjustPayload,
  adjustPreview,
  adjustmentLine,
  breakdownText,
  confirmText,
  deficitNote,
  progressErrorText,
  progressText,
} from "./progress-model.ts";
import { cleanText, textLength } from "./text-model.ts";

export type ProgressDeps = {
  toast: (text: string) => void;
  confirm: (title: string, text: string, yes: string) => Promise<boolean>;
  /** Progress changed: the task list reads again. */
  changed: () => void;
};

type History = { progress: Progress; adjustments: Adjustment[] };

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "") => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
};

let deps: ProgressDeps;
/** The task the dialogs are about, and what the app last said about it. */
let task: Task | null = null;
let shown: History | null = null;

/** Shows a text in `id`, hiding it when there is none. */
function say(id: string, text: string | null) {
  $(id).textContent = text ?? "";
  $(id).hidden = !text;
}

/** The task dialog's 進度 part: for an existing task, done ones included. */
export async function showTaskProgress(t: Task | null) {
  task = t;
  shown = null;
  $("task-progress").hidden = !t;
  if (!t) return;
  say("task-progress-text", "");
  say("task-progress-detail", "");
  say("task-progress-deficit", null);
  await reload();
}

async function reload() {
  if (!task) return;
  const id = task.id;
  try {
    const h = await invoke<History>("progress_history", { taskId: id });
    if (task?.id !== id) return; // another task was opened meanwhile
    shown = h;
  } catch (e) {
    deps.toast(progressErrorText(e));
    return;
  }
  renderSummary();
  if ($<HTMLDialogElement>("progress-dialog").open) renderDialog();
}

function renderSummary() {
  if (!task || !shown) return;
  const p = shown.progress;
  say("task-progress-text", progressText(p.completed, task.rounds));
  say("task-progress-detail", breakdownText(p));
  say("task-progress-deficit", deficitNote(p));
}

function form(): AdjustForm {
  const remove = $<HTMLInputElement>("progress-remove").checked;
  return {
    direction: remove ? "remove" : "add",
    rounds: $<HTMLInputElement>("progress-rounds").value,
    reason: $<HTMLInputElement>("progress-reason").value,
  };
}

/** Live feedback while typing: count, preview, and what would be refused. */
function update() {
  if (!task || !shown) return;
  const f = form();
  const reason = cleanText(f.reason, Number.MAX_SAFE_INTEGER) ?? "";
  const count = $("progress-count");
  count.textContent = `${textLength(reason)}／${MAX_REASON}`;
  count.classList.toggle("over", textLength(reason) > MAX_REASON);
  const n = Number(f.rounds.trim());
  const valid = f.rounds.trim() !== "" && Number.isInteger(n) && n >= 1 && n <= MAX_DELTA;
  const delta = f.direction === "add" ? n : -n;
  say("progress-preview", valid ? adjustPreview(shown.progress, task.rounds, delta) : null);
  // Said at once: bad rounds, below zero, a reason too long. A reason not
  // given yet waits until 送出.
  const r = adjustPayload({ ...f, reason: reason === "" ? "x" : f.reason }, shown.progress);
  $("progress-msg").textContent = "error" in r ? r.error : "";
}

function renderDialog() {
  if (!task || !shown) return;
  const p = shown.progress;
  $("progress-heading").textContent = `調整進度：${task.title}`;
  $("progress-now").textContent =
    `${progressText(p.completed, task.rounds)}（${breakdownText(p)}）`;
  say("progress-deficit", deficitNote(p));
  const now = Date.now();
  $("progress-history").replaceChildren(
    ...shown.adjustments.map((a) => {
      const line = adjustmentLine(a, now);
      const li = el("li");
      li.append(el("span", "progress-head", line.head), el("span", "progress-reason", line.reason));
      return li;
    }),
  );
  $("progress-empty").hidden = shown.adjustments.length > 0;
  update();
}

function openDialog() {
  if (!task || !shown) return;
  $<HTMLInputElement>("progress-add").checked = true;
  $<HTMLInputElement>("progress-rounds").value = "1";
  $<HTMLInputElement>("progress-reason").value = "";
  $("progress-msg").textContent = "";
  renderDialog();
  $<HTMLDialogElement>("progress-dialog").showModal();
  $<HTMLInputElement>("progress-reason").focus();
}

async function submit() {
  if (!task || !shown) return;
  const r = adjustPayload(form(), shown.progress);
  if ("error" in r) {
    $("progress-msg").textContent = r.error;
    return;
  }
  const ask = confirmText(task.title, shown.progress, r.ok.deltaRounds);
  if (!(await deps.confirm(ask.title, ask.text, "送出"))) return;
  try {
    await invoke<Progress>("progress_adjust", { taskId: task.id, ...r.ok });
  } catch (e) {
    $("progress-msg").textContent = progressErrorText(e);
    await reload();
    return;
  }
  $<HTMLInputElement>("progress-reason").value = "";
  deps.toast("已調整進度");
  void emit(TASKS_CHANGED); // a nudge only: the other windows read again
  deps.changed();
  await reload();
}

export function mountProgress(d: ProgressDeps) {
  deps = d;
  $("task-progress-adjust").addEventListener("click", openDialog);
  for (const id of ["progress-add", "progress-remove", "progress-rounds", "progress-reason"]) {
    $(id).addEventListener("input", update);
    $(id).addEventListener("change", update);
  }
  $("progress-form").addEventListener("submit", (e) => {
    e.preventDefault();
    void submit();
  });
  $("progress-close").addEventListener("click", () =>
    $<HTMLDialogElement>("progress-dialog").close(),
  );
}

/** Rounds or changes may have come in: read the open task's progress again. */
export function refreshTaskProgress() {
  if (task && $<HTMLDialogElement>("task-dialog").open) void reload();
}
