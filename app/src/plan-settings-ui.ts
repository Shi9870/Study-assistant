// 排程設定 in the calendar window: when the user can study, the planner's
// limits and dates that differ. Everything is a draft until 儲存; 取消 (or
// Esc) asks before dropping changes.

import { invoke } from "@tauri-apps/api/core";
import { type DayRule, type DayWords, renderDay } from "./hours-editor.ts";
import { isoDate, addDays } from "./calendar-model.ts";
import {
  type Availability,
  type Exception,
  type PlanSettings,
  type Prefs,
  type TimeWindow,
  PREF_FIELDS,
  exceptionText,
  planErrorText,
  prefsDiffer,
  prefsPayload,
} from "./plan-model.ts";

export type PlanDeps = {
  toast: (text: string) => void;
  confirm: (title: string, text: string, yes: string) => Promise<boolean>;
};

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "") => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
};

const USUAL_WORDS: DayWords = {
  what: "可安排時段",
  unrestricted: null,
  windows: "只在以下時段安排",
  closed: "這天不安排",
};
const EXCEPTION_WORDS: DayWords = {
  what: "安排方式",
  unrestricted: null,
  windows: "改用以下時段",
  closed: "這天不排",
};

let deps: PlanDeps;
let saved: PlanSettings | null = null;
let availability: Availability = { weekday: [], dayOff: [] };
let exceptions: Exception[] = [];
/** The exception being edited, before 加入. */
let pending: Exception | null = null;

const copy = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;
const asRule = (ws: TimeWindow[]): DayRule => ({ kind: "windows", windows: ws });
const fromRule = (r: DayRule): TimeWindow[] => (r.kind === "windows" ? r.windows : []);

function prefValues(): Record<keyof Prefs, string> {
  const out = {} as Record<keyof Prefs, string>;
  for (const f of PREF_FIELDS) out[f.key] = $<HTMLInputElement>(`pref-${f.key}`).value;
  return out;
}

function changed(): boolean {
  if (!saved) return false;
  const prefs = prefsPayload(prefValues());
  return (
    JSON.stringify(availability) !== JSON.stringify(saved.availability) ||
    JSON.stringify(exceptions) !== JSON.stringify(saved.exceptions) ||
    !("ok" in prefs) ||
    prefsDiffer(prefs.ok, saved.prefs) ||
    pending !== null
  );
}

function renderUsual() {
  renderDay(
    $("plan-weekday"),
    "平日（週一到週五）",
    () => asRule(availability.weekday),
    (r) => {
      availability.weekday = fromRule(r);
    },
    USUAL_WORDS,
  );
  renderDay(
    $("plan-dayoff"),
    "假日（週六、週日與行事曆裡的假日）",
    () => asRule(availability.dayOff),
    (r) => {
      availability.dayOff = fromRule(r);
    },
    USUAL_WORDS,
  );
}

function renderPrefs(p: Prefs) {
  $("plan-prefs").replaceChildren(
    ...PREF_FIELDS.map((f) => {
      const label = el("label", "pref-row");
      const input = el("input");
      input.type = "number";
      input.id = `pref-${f.key}`;
      input.min = String(f.min);
      input.max = String(f.max);
      input.step = "1";
      input.value = String(p[f.key]);
      const unit = el("span", "pref-unit", f.unit);
      const box = el("span", "pref-input");
      box.append(input, unit);
      label.append(el("span", "", f.label), box);
      return label;
    }),
  );
}

function renderExceptions() {
  exceptions.sort((a, b) => a.date.localeCompare(b.date));
  $("plan-exceptions-empty").hidden = exceptions.length > 0;
  $("plan-exceptions").replaceChildren(
    ...exceptions.map((e) => {
      const li = el("li", "plan-exception");
      const text = el("span", "", exceptionText(e));
      const edit = el("button", "small ghost", "修改");
      edit.type = "button";
      edit.addEventListener("click", () => openException(e));
      const remove = el("button", "small ghost danger", "移除");
      remove.type = "button";
      remove.addEventListener("click", () => {
        exceptions = exceptions.filter((x) => x.date !== e.date);
        renderExceptions();
      });
      li.append(text, edit, remove);
      return li;
    }),
  );
}

function renderPending() {
  const editor = $("plan-exception-editor");
  editor.hidden = pending === null;
  $("plan-exception-new").hidden = pending !== null;
  if (!pending) return;
  const p = pending;
  renderDay(
    $("plan-exception-day"),
    "這一天",
    () => asRule(p.windows),
    (r) => {
      p.windows = fromRule(r);
    },
    EXCEPTION_WORDS,
  );
}

function openException(e: Exception | null) {
  const tomorrow = isoDate(addDays(new Date(), 1));
  pending = e ? copy(e) : { date: tomorrow, windows: [] };
  const date = $<HTMLInputElement>("plan-exception-date");
  date.value = pending.date;
  date.min = isoDate(new Date());
  $("plan-exception-msg").textContent = "";
  renderPending();
  date.focus();
}

function addPending() {
  if (!pending) return;
  const date = $<HTMLInputElement>("plan-exception-date").value;
  if (!date) {
    $("plan-exception-msg").textContent = "請選擇日期";
    return;
  }
  if (date < isoDate(new Date())) {
    $("plan-exception-msg").textContent = "不能選今天以前的日期";
    return;
  }
  const added = { date, windows: pending.windows };
  exceptions = [...exceptions.filter((x) => x.date !== date), added];
  pending = null;
  renderExceptions();
  renderPending();
}

async function open() {
  try {
    saved = await invoke<PlanSettings>("plan_settings_get");
  } catch (e) {
    deps.toast(planErrorText(e));
    return;
  }
  availability = copy(saved.availability);
  exceptions = copy(saved.exceptions);
  pending = null;
  renderUsual();
  renderPrefs(saved.prefs);
  renderExceptions();
  renderPending();
  $("plan-msg").textContent = "";
  $<HTMLDialogElement>("plan-dialog").showModal();
}

async function save() {
  const msg = $("plan-msg");
  if (pending) {
    msg.textContent = "還有一個日期例外沒有加入：按「加入」或「取消」";
    return;
  }
  const prefs = prefsPayload(prefValues());
  if ("error" in prefs) {
    msg.textContent = prefs.error;
    return;
  }
  if (!saved) return;
  try {
    await invoke<PlanSettings>("plan_settings_set", {
      availability,
      prefs: prefs.ok,
      // Kept as stored until 排程設定 can edit them.
      protected: saved.protected,
    });
    const kept = new Set(exceptions.map((e) => e.date));
    for (const old of saved.exceptions) {
      if (!kept.has(old.date)) await invoke("plan_exception_delete", { date: old.date });
    }
    const before = new Map(saved.exceptions.map((e) => [e.date, JSON.stringify(e.windows)]));
    for (const e of exceptions) {
      if (before.get(e.date) !== JSON.stringify(e.windows)) {
        await invoke<Exception>("plan_exception_set", { exception: e });
      }
    }
  } catch (e) {
    msg.textContent = planErrorText(e);
    // Show what is stored now, so a partial save is not hidden.
    saved = await invoke<PlanSettings>("plan_settings_get").catch(() => saved);
    return;
  }
  $<HTMLDialogElement>("plan-dialog").close();
  deps.toast("排程設定已儲存");
}

async function close() {
  if (changed()) {
    const leave = await deps.confirm("放棄未儲存的排程設定？", "剛才的修改不會保留。", "放棄");
    if (!leave) return;
  }
  $<HTMLDialogElement>("plan-dialog").close();
}

export function mountPlanSettings(d: PlanDeps) {
  deps = d;
  $("plan-settings").addEventListener("click", () => void open());
  $("plan-exception-new").addEventListener("click", () => openException(null));
  $("plan-exception-add").addEventListener("click", addPending);
  $("plan-exception-cancel").addEventListener("click", () => {
    pending = null;
    renderPending();
  });
  $("plan-save").addEventListener("click", () => void save());
  $("plan-cancel").addEventListener("click", () => void close());
  $("plan-dialog").addEventListener("cancel", (e) => {
    e.preventDefault();
    void close();
  });
}
