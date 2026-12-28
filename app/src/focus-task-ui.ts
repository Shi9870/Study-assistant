// The main window's task picker (which task the next focus round is for)
// and the line about the last round, with its 修改 dialog. Titles are shown
// with textContent only.
//
// `tasks:changed` is only a nudge: "something about tasks may have changed,
// read again". Its payload is never read; everything shown comes from the
// app's own commands, so a forged event can cause an extra read and
// nothing else.

import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import {
  type CurrentTask,
  type LatestFocus,
  type PickerSnapshot,
  NO_TASK,
  TASKS_CHANGED,
  focusTaskErrorText,
  lastRoundText,
  pickerState,
  profileHint,
} from "./focus-task-model.ts";
import { type Progress, progressText } from "./progress-model.ts";
import type { Task } from "./plan-model.ts";

type ProfileList = { profiles: { id: number; name: string }[]; activeId: number | null };

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

let toast: (message: string) => void = () => {};
let tasks: Task[] = [];
let latest: LatestFocus | null = null;
/** Each read gets a number; an older read that ends later is dropped. */
let reads = 0;

const option = (value: string, text: string) => {
  const o = document.createElement("option");
  o.value = value;
  o.textContent = text;
  return o;
};

/** Reads the tasks, the choice, progress and the last round again. */
export async function refreshFocusTask() {
  const mine = ++reads;
  let data: [Task[], CurrentTask | null, Progress[], LatestFocus | null, ProfileList];
  try {
    data = await Promise.all([
      invoke<Task[]>("tasks_list"),
      invoke<CurrentTask | null>("focus_task_get"),
      invoke<Progress[]>("progress_list"),
      invoke<LatestFocus | null>("focus_last_session"),
      invoke<ProfileList>("profiles_list"),
    ]);
  } catch (e) {
    if (mine === reads) toast(focusTaskErrorText(e));
    return;
  }
  if (mine !== reads) return;
  const [list, current, progress, last, profiles] = data;
  tasks = list;
  latest = last;

  const open = list.filter((t) => t.doneMs === null);
  const select = $<HTMLSelectElement>("focus-task-select");
  select.replaceChildren(
    option("", "不指定任務"),
    ...open.map((t) => option(String(t.id), t.title)),
  );
  select.value = current ? String(current.id) : "";

  const task = current ? list.find((t) => t.id === current.id) : undefined;
  const done = progress.find((p) => p.taskId === current?.id)?.completed ?? 0;
  const info = $("focus-task-progress");
  info.textContent = task ? progressText(done, task.rounds) : "";
  info.hidden = !task;
  const hint = profileHint(current, profiles.activeId, profiles.profiles);
  $("focus-task-profile").textContent = hint ?? "";
  $("focus-task-profile").hidden = !hint;

  $("last-round").hidden = !last;
  if (last) {
    const t = lastRoundText(last, Date.now());
    $("last-round-text").textContent = t.text;
    $("last-round-note").textContent = t.note ?? "";
    $("last-round-note").hidden = !t.note;
  }
}

let lockedReason: string | null = null;

/**
 * Follows the timer: during a focus round the picker is disabled (a real
 * `disabled`, so neither mouse nor keys can change it) and the reason is
 * shown right under it, where screen readers find it through
 * aria-describedby.
 */
export function renderFocusTask(s: PickerSnapshot) {
  const state = pickerState(s);
  const label = $("focus-task-label");
  if (label.textContent !== state.label) label.textContent = state.label;
  if (state.locked === lockedReason) return;
  lockedReason = state.locked;
  $<HTMLSelectElement>("focus-task-select").disabled = !!state.locked;
  $("focus-task-lock").textContent = state.locked ?? "";
  $("focus-task-lock").hidden = !state.locked;
}

async function choose() {
  const value = $<HTMLSelectElement>("focus-task-select").value;
  try {
    await invoke("focus_task_set", { taskId: value === "" ? null : Number(value) });
  } catch (e) {
    toast(focusTaskErrorText(e));
  }
  // Shows what the app holds, whether or not it took the choice.
  await refreshFocusTask();
}

// ---- 修改上一輪 ----

function openReassign() {
  if (!latest) return;
  const select = $<HTMLSelectElement>("reassign-select");
  const open = tasks.filter((t) => t.doneMs === null);
  const options = [option("", "不屬於任何任務"), ...open.map((t) => option(String(t.id), t.title))];
  // Its task may be done by now: shown as it is, but a round cannot move to it.
  const now = tasks.find((t) => t.id === latest!.taskId);
  if (now && now.doneMs !== null) {
    const o = option(String(now.id), `${now.title}（已完成）`);
    o.disabled = true;
    options.push(o);
  }
  select.replaceChildren(...options);
  select.value = latest.taskId === null ? "" : String(latest.taskId);
  $("reassign-what").textContent = lastRoundText(latest, Date.now()).text;
  $("reassign-msg").textContent = "";
  $<HTMLDialogElement>("reassign-dialog").showModal();
}

async function saveReassign() {
  if (!latest) return;
  const value = $<HTMLSelectElement>("reassign-select").value;
  const taskId = value === "" ? null : Number(value);
  const dialog = $<HTMLDialogElement>("reassign-dialog");
  if (taskId === latest.taskId) return dialog.close();
  try {
    await invoke("focus_session_reassign", { sessionId: latest.id, taskId });
    dialog.close();
    const title = tasks.find((t) => t.id === taskId)?.title ?? NO_TASK;
    toast(`上一輪改記在：${title}`);
    void emit(TASKS_CHANGED);
  } catch (e) {
    $("reassign-msg").textContent = focusTaskErrorText(e);
  }
  await refreshFocusTask();
}

export async function mountFocusTask(say: (message: string) => void) {
  toast = say;
  $("focus-task-select").addEventListener("change", () => void choose());
  $("last-round-fix").addEventListener("click", openReassign);
  $("reassign-form").addEventListener("submit", (e) => {
    e.preventDefault();
    void saveReassign();
  });
  $("reassign-cancel").addEventListener("click", () =>
    $<HTMLDialogElement>("reassign-dialog").close(),
  );
  // Rows are written before the events go out, so a read sees the new round.
  await listen("timer:events", () => void refreshFocusTask());
  // The payload is ignored on purpose (see the top of this file).
  await listen(TASKS_CHANGED, () => void refreshFocusTask());
  window.addEventListener("focus", () => void refreshFocusTask());
  await refreshFocusTask();
}
