// 排程設定 in the calendar window: when the user can study, time kept for
// other things (such as lunch), the planner's limits and dates that
// differ. Everything is a draft until 儲存; 取消 (or Esc) asks before
// dropping changes.

import { invoke } from "@tauri-apps/api/core";
import { type DayRule, type DayWords, renderDay } from "./hours-editor.ts";
import { isoDate, addDays } from "./calendar-model.ts";
import { setBlocked } from "./blocked.ts";
import {
  type Availability,
  type Exception,
  type PlanSettings,
  type Prefs,
  type Protected,
  type ProtectedDays,
  type TimeWindow,
  LUNCH_EXAMPLE,
  MAX_PROTECTED,
  PREF_FIELDS,
  PROTECTED_DAYS_LABEL,
  exceptionText,
  planErrorText,
  prefsDiffer,
  prefsPayload,
  protectedForm,
  protectedPayload,
  protectedText,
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
let keptTimes: Protected[] = [];
/** The protected time being edited: its place in `keptTimes`, or null for a new one. */
let editing: { at: number | null } | null = null;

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
    JSON.stringify(keptTimes) !== JSON.stringify(saved.protected) ||
    !("ok" in prefs) ||
    prefsDiffer(prefs.ok, saved.prefs) ||
    pending !== null ||
    editing !== null
  );
}

// ---- protected time ----

function renderProtected() {
  $("plan-protected-empty").hidden = keptTimes.length > 0;
  $("plan-protected").replaceChildren(
    ...keptTimes.map((p, i) => {
      const li = el("li", "plan-exception");
      const text = el("span", "", protectedText(p));
      const edit = el("button", "small ghost", "修改");
      edit.type = "button";
      edit.addEventListener("click", () => openProtected(i));
      const remove = el("button", "small ghost danger", "移除");
      remove.type = "button";
      remove.addEventListener("click", () => {
        keptTimes = keptTimes.filter((_, j) => j !== i);
        if (editing?.at === i) editing = null;
        else if (editing?.at != null && editing.at > i) editing.at -= 1;
        renderProtected();
      });
      li.append(text, edit, remove);
      return li;
    }),
  );
  const editor = $("plan-protected-editor");
  editor.hidden = editing === null;
  $("plan-protected-buttons").hidden = editing !== null;
  const full = keptTimes.length >= MAX_PROTECTED ? `保留時間最多 ${MAX_PROTECTED} 條` : null;
  for (const id of ["plan-protected-new", "plan-protected-lunch"]) {
    setBlocked($(id), full, (why) => {
      $("plan-msg").textContent = why;
    });
  }
}

function openProtected(at: number | null) {
  editing = { at };
  const f =
    at === null
      ? { name: "", days: "every", start: "", end: "", keep: "" }
      : protectedForm(keptTimes[at]);
  $<HTMLInputElement>("plan-protected-name").value = f.name;
  $<HTMLSelectElement>("plan-protected-days").value = f.days;
  $<HTMLInputElement>("plan-protected-start").value = f.start;
  $<HTMLInputElement>("plan-protected-end").value = f.end;
  $<HTMLInputElement>("plan-protected-keep").value = f.keep;
  $("plan-protected-msg").textContent = "";
  renderProtected();
  $("plan-protected-name").focus();
}

function addProtected() {
  if (!editing) return;
  const r = protectedPayload({
    name: $<HTMLInputElement>("plan-protected-name").value,
    days: $<HTMLSelectElement>("plan-protected-days").value,
    start: $<HTMLInputElement>("plan-protected-start").value,
    end: $<HTMLInputElement>("plan-protected-end").value,
    keep: $<HTMLInputElement>("plan-protected-keep").value,
  });
  if ("error" in r) {
    $("plan-protected-msg").textContent = r.error;
    return;
  }
  const at = editing.at;
  keptTimes = at === null ? [...keptTimes, r.ok] : keptTimes.map((p, i) => (i === at ? r.ok : p));
  editing = null;
  renderProtected();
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
  keptTimes = copy(saved.protected);
  editing = null;
  renderUsual();
  renderPrefs(saved.prefs);
  renderProtected();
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
  if (editing) {
    msg.textContent = "還有一條保留時間沒有加入：按「加入」或「取消」";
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
      protected: keptTimes,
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
  $<HTMLSelectElement>("plan-protected-days").replaceChildren(
    ...(Object.keys(PROTECTED_DAYS_LABEL) as ProtectedDays[]).map((d) => {
      const o = el("option", "", PROTECTED_DAYS_LABEL[d]);
      o.value = d;
      return o;
    }),
  );
  $("plan-protected-new").addEventListener("click", () => openProtected(null));
  $("plan-protected-lunch").addEventListener("click", () => {
    keptTimes = [...keptTimes, { ...LUNCH_EXAMPLE }];
    renderProtected();
  });
  $("plan-protected-add").addEventListener("click", addProtected);
  $("plan-protected-cancel").addEventListener("click", () => {
    editing = null;
    renderProtected();
  });
  $("plan-save").addEventListener("click", () => void save());
  $("plan-cancel").addEventListener("click", () => void close());
  $("plan-dialog").addEventListener("cancel", (e) => {
    e.preventDefault();
    void close();
  });
}
