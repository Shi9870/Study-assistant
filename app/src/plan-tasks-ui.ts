// Tasks in the calendar window's side bar: the open ones, the done ones
// folded away, and the task dialog. Titles are shown with textContent.
//
// `tasks:changed` and `timer:events` only make it read again from the app;
// their payloads are never used.

import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { TASKS_CHANGED } from "./focus-task-model.ts";
import { mountProgress, refreshTaskProgress, showTaskProgress } from "./progress-ui.ts";
import type { Progress } from "./progress-model.ts";
import {
  type Preferred,
  type Priority,
  type Task,
  PREFERRED_LABEL,
  PREFERREDS,
  PRIORITIES,
  PRIORITY_LABEL,
  formForTask,
  planErrorText,
  taskMeta,
  taskPayload,
} from "./plan-model.ts";

type Profile = { id: number; name: string };
type ProfileList = { profiles: Profile[]; activeId: number | null };

export type TaskDeps = {
  toast: (text: string) => void;
  confirm: (title: string, text: string, yes: string) => Promise<boolean>;
  /** A task was saved, finished or deleted: the week shows its blocks. */
  changed: () => void;
};

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "") => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
};

let deps: TaskDeps;
let tasks: Task[] = [];
let profiles: Profile[] = [];
/** Completed rounds by task id. */
let completed = new Map<number, number>();
let editing: Task | null = null;

const profileName = (id: number) => profiles.find((p) => p.id === id)?.name ?? null;

export async function loadTasks() {
  try {
    const [list, ps, progress] = await Promise.all([
      invoke<Task[]>("tasks_list"),
      invoke<ProfileList>("profiles_list"),
      invoke<Progress[]>("progress_list"),
    ]);
    tasks = list;
    profiles = ps.profiles;
    completed = new Map(progress.map((p) => [p.taskId, p.completed]));
  } catch (e) {
    deps.toast(planErrorText(e));
  }
  render();
}

function item(t: Task): HTMLLIElement {
  const li = el("li", "task-item");
  if (t.doneMs !== null) li.classList.add("done");
  const box = el("input");
  box.type = "checkbox";
  box.checked = t.doneMs !== null;
  box.setAttribute("aria-label", `「${t.title}」已完成`);
  box.title = t.doneMs === null ? "標記為完成" : "改回未完成";
  box.addEventListener("change", () => void setDone(t, box.checked));
  const open = el("button", "task-open");
  open.type = "button";
  open.title = "修改任務";
  const title = el("span", "task-title", t.title);
  const meta = el(
    "span",
    "task-meta",
    taskMeta(t, profileName, Date.now(), completed.get(t.id) ?? 0),
  );
  if (meta.textContent?.includes("已過截止")) meta.classList.add("late");
  open.append(title, meta);
  open.addEventListener("click", () => openTask(t));
  li.append(box, open);
  return li;
}

function render() {
  const open = tasks.filter((t) => t.doneMs === null);
  const done = tasks.filter((t) => t.doneMs !== null);
  $("task-list").replaceChildren(...open.map(item));
  $("task-empty").hidden = open.length > 0;
  $("task-done").hidden = done.length === 0;
  $("task-done-summary").textContent = `已完成（${done.length}）`;
  $("task-done-list").replaceChildren(...done.map(item));
}

/** Tells the other windows to read tasks again (nothing else is sent). */
const announce = () => void emit(TASKS_CHANGED);

async function setDone(t: Task, done: boolean) {
  try {
    await invoke<Task>("task_set_done", { id: t.id, done });
    announce();
  } catch (e) {
    deps.toast(planErrorText(e));
  }
  await loadTasks();
  deps.changed();
}

function fillOptions() {
  $<HTMLSelectElement>("task-priority").replaceChildren(
    ...PRIORITIES.map((p) => {
      const o = el("option", "", PRIORITY_LABEL[p]);
      o.value = p;
      return o;
    }),
  );
  const none = el("option", "", "不指定");
  none.value = "";
  $<HTMLSelectElement>("task-preferred").replaceChildren(
    none,
    ...PREFERREDS.map((p) => {
      const o = el("option", "", PREFERRED_LABEL[p]);
      o.value = p;
      return o;
    }),
  );
}

function fillProfiles(selected: string) {
  const current = el("option", "", "開始時使用的設定檔");
  current.value = "";
  const select = $<HTMLSelectElement>("task-profile");
  select.replaceChildren(
    current,
    ...profiles.map((p) => {
      const o = el("option", "", p.name);
      o.value = String(p.id);
      return o;
    }),
  );
  select.value = profiles.some((p) => String(p.id) === selected) ? selected : "";
}

function syncDeadline() {
  $("task-deadline-time-wrap").hidden = $<HTMLInputElement>("task-deadline-date").value === "";
}

function openTask(t: Task | null) {
  editing = t;
  const f = formForTask(t);
  $("task-heading").textContent = t ? "修改任務" : "新增任務";
  $<HTMLInputElement>("task-title").value = f.title;
  $<HTMLInputElement>("task-rounds").value = f.rounds;
  $<HTMLSelectElement>("task-priority").value = f.priority;
  $<HTMLInputElement>("task-deadline-date").value = f.deadlineDate;
  $<HTMLInputElement>("task-deadline-time").value = f.deadlineTime;
  fillProfiles(f.profileId);
  $<HTMLSelectElement>("task-preferred").value = f.preferred;
  $("task-delete").hidden = !t;
  $("task-msg").textContent = "";
  syncDeadline();
  void showTaskProgress(t);
  $<HTMLDialogElement>("task-dialog").showModal();
  $<HTMLInputElement>("task-title").focus();
}

/** Opens a task's dialog; false if the task is no longer there. */
export function openTaskById(id: number): boolean {
  const t = tasks.find((x) => x.id === id);
  if (!t) return false;
  openTask(t);
  return true;
}

async function saveTask() {
  const r = taskPayload({
    title: $<HTMLInputElement>("task-title").value,
    rounds: $<HTMLInputElement>("task-rounds").value,
    priority: $<HTMLSelectElement>("task-priority").value as Priority,
    deadlineDate: $<HTMLInputElement>("task-deadline-date").value,
    deadlineTime: $<HTMLInputElement>("task-deadline-time").value,
    profileId: $<HTMLSelectElement>("task-profile").value,
    preferred: $<HTMLSelectElement>("task-preferred").value as Preferred | "",
  });
  if ("error" in r) {
    $("task-msg").textContent = r.error;
    return;
  }
  try {
    if (editing) await invoke<Task>("task_update", { id: editing.id, task: r.ok });
    else await invoke<Task>("task_add", { task: r.ok });
    $<HTMLDialogElement>("task-dialog").close();
    deps.toast("任務已儲存");
    announce();
    await loadTasks();
    deps.changed();
  } catch (e) {
    $("task-msg").textContent = planErrorText(e);
  }
}

async function deleteTask() {
  if (!editing) return;
  const sure = await deps.confirm(
    `刪除「${editing.title}」？`,
    "刪除後無法復原。已排入計畫的時段與手動調整的進度紀錄會一起刪除；專注紀錄會保留，但不再屬於任何任務。",
    "刪除",
  );
  if (!sure) return;
  try {
    await invoke("task_delete", { id: editing.id });
    announce();
    $<HTMLDialogElement>("task-dialog").close();
    await loadTasks();
    deps.changed();
  } catch (e) {
    $("task-msg").textContent = planErrorText(e);
  }
}

export function mountTasks(d: TaskDeps) {
  deps = d;
  fillOptions();
  $("task-new").addEventListener("click", () => openTask(null));
  $("task-deadline-date").addEventListener("input", syncDeadline);
  $("task-deadline-date").addEventListener("change", syncDeadline);
  $("task-form").addEventListener("submit", (e) => {
    e.preventDefault();
    void saveTask();
  });
  $("task-cancel").addEventListener("click", () => $<HTMLDialogElement>("task-dialog").close());
  $("task-delete").addEventListener("click", () => void deleteTask());
  mountProgress({ toast: d.toast, confirm: d.confirm, changed: () => void loadTasks() });
  const again = () => {
    void loadTasks();
    refreshTaskProgress();
  };
  // Rounds are recorded before timer:events goes out; tasks:changed comes
  // from the other windows. Both only mean "read again".
  void listen("timer:events", again);
  void listen(TASKS_CHANGED, again);
  void loadTasks();
}
