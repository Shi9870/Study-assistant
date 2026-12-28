// The calendar window: imported calendars and the user's own events in a
// week view, plus the keyword rules. All text from calendars and the user is
// shown with textContent / value / title, never as HTML.

import { invoke } from "@tauri-apps/api/core";
import { setBlocked } from "./blocked.ts";
import { mountPropose } from "./plan-propose-ui.ts";
import { mountPlanSettings } from "./plan-settings-ui.ts";
import { mountPlanDetail, openPlanDetail } from "./plan-detail-ui.ts";
import { mountTasks, loadTasks, openTaskById } from "./plan-tasks-ui.ts";
import { type PlanItem, type PlannedView, planItem, plannedText } from "./proposal-model.ts";
import { makeToast } from "./toast.ts";
import {
  type Calendar,
  type Category,
  type OwnForm,
  type Rule,
  type ShownEvent,
  type SkippedCounts,
  type TitleGroup,
  CATEGORY_LABEL,
  DAY_NAMES,
  OWN_CATEGORIES,
  RULE_CATEGORIES,
  addDays,
  allDayBars,
  boxes,
  clockTime,
  errorText,
  formFor,
  hourRange,
  isoDate,
  mondayOf,
  ownPayload,
  PX_PER_HOUR,
  parseIsoDate,
  ruleText,
  skippedText,
  timedSegments,
  weekLabel,
} from "./calendar-model.ts";

type ImportSummary = { calendar: Calendar; skipped: SkippedCounts };

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "") => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
};
const toast = makeToast($("toast"), 4000);

let monday = mondayOf(new Date());
let calendars: Calendar[] = [];
let events: ShownEvent[] = [];
/** Confirmed blocks of the week: shown, not edited here yet. */
let planned: PlannedView[] = [];

// ---------------------------------------------------------------- loading

async function loadCalendars() {
  calendars = await invoke<Calendar[]>("calendar_list");
  renderSide();
}

async function loadWeek() {
  const start = isoDate(monday);
  [events, planned] = await Promise.all([
    invoke<ShownEvent[]>("calendar_week", { start }),
    invoke<PlannedView[]>("plan_blocks_week", { start }),
  ]);
  renderWeek();
}

async function refresh() {
  try {
    await Promise.all([loadCalendars(), loadWeek()]);
  } catch (e) {
    toast(errorText(e));
  }
}

// ---------------------------------------------------------------- side list

function renderSide() {
  const list = $("cal-list");
  list.replaceChildren(
    ...calendars.map((c) => {
      const li = el("li", "cal-item");
      const name = el("span", "cal-name", c.name);
      name.title = c.name;
      const count = el("span", "cal-count", `${c.events} 筆`);
      const actions = el("div", "cal-actions");
      if (!c.manual) {
        const update = el("button", "small ghost", "更新");
        update.type = "button";
        update.title = "選擇新的 .ics 檔，取代這個行事曆的所有行程";
        update.addEventListener("click", () => void importFile(c.id));
        actions.append(update);
      }
      const rename = el("button", "small ghost", "改名");
      rename.type = "button";
      rename.addEventListener("click", () => openRename(c));
      const del = el("button", "small ghost danger", "刪除");
      del.type = "button";
      del.addEventListener("click", () => void deleteCalendar(c));
      actions.append(rename, del);
      li.append(name, count, actions);
      return li;
    }),
  );
  updateEmpty();
}

function updateEmpty() {
  const nothing =
    calendars.every((c) => c.events === 0) && events.length === 0 && planned.length === 0;
  $("cal-empty").hidden = !nothing;
}

async function importFile(replace: number | null) {
  try {
    const s = await invoke<ImportSummary | null>("calendar_import", { replace });
    if (!s) return; // cancelled
    const verb = replace === null ? "已匯入" : "已更新";
    const skipped = skippedText(s.skipped);
    toast(`${verb}「${s.calendar.name}」：${s.calendar.events} 筆${skipped ? `，${skipped}` : ""}`);
    await refresh();
  } catch (e) {
    toast(errorText(e));
  }
}

let renaming: Calendar | null = null;

function openRename(c: Calendar) {
  renaming = c;
  $<HTMLInputElement>("rename-input").value = c.name;
  $<HTMLDialogElement>("rename-dialog").showModal();
  $<HTMLInputElement>("rename-input").select();
}

async function saveRename() {
  if (!renaming) return;
  try {
    await invoke<string>("calendar_rename", {
      id: renaming.id,
      name: $<HTMLInputElement>("rename-input").value,
    });
    $<HTMLDialogElement>("rename-dialog").close();
    await loadCalendars();
  } catch (e) {
    toast(errorText(e));
  }
}

async function deleteCalendar(c: Calendar) {
  const text = c.manual
    ? `會刪除你自己新增的全部 ${c.events} 筆行程，無法復原。`
    : `會刪除這個行事曆匯入的 ${c.events} 筆行程（不影響原本的 .ics 檔，之後可以重新匯入）。`;
  if (!(await confirmDialog(`刪除「${c.name}」？`, text, "刪除"))) return;
  try {
    await invoke<boolean>("calendar_delete", { id: c.id });
    await refresh();
  } catch (e) {
    toast(errorText(e));
  }
}

// ---------------------------------------------------------------- confirm

function confirmDialog(title: string, text: string, yes: string): Promise<boolean> {
  const d = $<HTMLDialogElement>("confirm-dialog");
  $("confirm-title").textContent = title;
  $("confirm-text").textContent = text;
  $("confirm-yes").textContent = yes;
  d.showModal();
  return new Promise((resolve) => {
    const done = (answer: boolean) => {
      d.removeEventListener("close", onClose);
      if (d.open) d.close();
      resolve(answer);
    };
    const onClose = () => done(false);
    d.addEventListener("close", onClose);
    $("confirm-yes").onclick = () => done(true);
    $("confirm-no").onclick = () => done(false);
  });
}

// ---------------------------------------------------------------- week view

function renderWeek() {
  $("week-label").textContent = weekLabel(monday);
  const today = isoDate(new Date());

  // Day headings
  const days = $("week-days");
  days.replaceChildren(
    el("div", "corner"),
    ...DAY_NAMES.map((name, i) => {
      const d = addDays(monday, i);
      const cell = el("div", "day-head", `${name} ${d.getMonth() + 1}/${d.getDate()}`);
      if (isoDate(d) === today) cell.classList.add("is-today");
      return cell;
    }),
  );

  // All-day bars
  const bars = allDayBars(events, monday);
  const allday = $("week-allday");
  allday.replaceChildren(el("div", "corner", "全天"));
  allday.style.gridTemplateRows = `repeat(${Math.max(1, ...bars.map((b) => b.row + 1))}, auto)`;
  for (const b of bars) {
    const bar = eventElement(b.event, "bar");
    bar.style.gridColumn = `${b.startCol + 2} / ${b.endCol + 2}`;
    bar.style.gridRow = `${b.row + 1}`;
    if (b.continuesBefore) bar.classList.add("cont-before");
    if (b.continuesAfter) bar.classList.add("cont-after");
    allday.append(bar);
  }

  // Timed events
  const segs = timedSegments<ShownEvent | PlanItem>([...events, ...planned.map(planItem)], monday);
  const [h0, h1] = hourRange(segs);
  const drawn = boxes(segs, h0);
  const height = (h1 - h0) * PX_PER_HOUR;
  const hours = $("week-hours");
  hours.style.height = `${height}px`;
  hours.replaceChildren(
    ...Array.from({ length: h1 - h0 }, (_, i) => {
      const label = el("div", "hour", `${String(h0 + i).padStart(2, "0")}:00`);
      label.style.top = `${i * PX_PER_HOUR}px`;
      return label;
    }),
  );
  const cols = $("week-cols");
  cols.style.height = `${height}px`;
  cols.style.setProperty("--hour", `${PX_PER_HOUR}px`);
  cols.replaceChildren(
    ...Array.from({ length: 7 }, (_, day) => {
      const col = el("div", "day-col");
      const date = addDays(monday, day);
      if (isoDate(date) === today) col.classList.add("is-today");
      col.title = "點空白處新增行程";
      col.addEventListener("click", (e) => {
        if (e.target !== col) return;
        const y = e.offsetY;
        openOwn(null, date, h0 + Math.floor(y / PX_PER_HOUR));
      });
      for (const [i, s] of segs.entries()) {
        if (s.day !== day) continue;
        const box = drawn[i];
        const item =
          "plan" in s.event
            ? plannedElement(s.event)
            : eventElement(s.event, s.point ? "point" : "block");
        item.style.top = `${box.top}px`;
        if (box.height !== null) item.style.height = `${box.height}px`;
        if (box.fit) item.classList.add(`fit-${box.fit}`);
        item.style.left = `calc(${(s.lane / s.lanes) * 100}% + 2px)`;
        item.style.width = `calc(${100 / s.lanes}% - 4px)`;
        col.append(item);
      }
      return col;
    }),
  );
  drawNow(h0, h1);
  updateEmpty();
}

/** A line at the current time in today's column. */
function drawNow(h0: number, h1: number) {
  const now = new Date();
  const day = Math.round((mondayOf(now).getTime() - monday.getTime()) / 86_400_000);
  if (day !== 0) return;
  const minutes = now.getHours() * 60 + now.getMinutes();
  if (minutes < h0 * 60 || minutes > h1 * 60) return;
  const col = $("week-cols").children[(now.getDay() + 6) % 7] as HTMLElement | undefined;
  if (!col) return;
  const line = el("div", "now-line");
  line.style.top = `${((minutes - h0 * 60) / 60) * PX_PER_HOUR}px`;
  col.append(line);
}

function whenText(e: ShownEvent): string {
  if (e.allDay && e.startDate && e.endDate) {
    const start = parseIsoDate(e.startDate);
    const end = parseIsoDate(e.endDate);
    if (!start || !end) return "";
    const last = addDays(end, -1);
    const fmt = (d: Date) =>
      `${d.getMonth() + 1}/${d.getDate()}（${DAY_NAMES[(d.getDay() + 6) % 7]}）`;
    return isoDate(start) === isoDate(last)
      ? `${fmt(start)} 全天`
      : `${fmt(start)} – ${fmt(last)} 全天`;
  }
  if (e.startMs === null || e.endMs === null) return "";
  const start = new Date(e.startMs);
  const date = `${start.getMonth() + 1}/${start.getDate()}（${DAY_NAMES[(start.getDay() + 6) % 7]}）`;
  if (e.endMs <= e.startMs) return `${date} ${clockTime(e.startMs)}`;
  const sameDay = isoDate(start) === isoDate(new Date(e.endMs - 1));
  const end = new Date(e.endMs);
  const endText = sameDay
    ? clockTime(e.endMs)
    : `${end.getMonth() + 1}/${end.getDate()} ${clockTime(e.endMs)}`;
  return `${date} ${clockTime(e.startMs)}–${endText}`;
}

function eventElement(e: ShownEvent, shape: "bar" | "block" | "point"): HTMLButtonElement {
  const b = el("button", `ev ev-${shape} cat-${e.category}`);
  b.type = "button";
  if (!e.takesTime) b.classList.add("free");
  if (e.editable) b.classList.add("own");
  const title = el("span", "ev-title", e.title || "（無標題）");
  b.append(title);
  if (shape === "block" && e.startMs !== null && e.endMs !== null) {
    title.prepend(el("span", "ev-clock", `${clockTime(e.startMs)} `));
    b.append(el("span", "ev-time", `${clockTime(e.startMs)}–${clockTime(e.endMs)}`));
  }
  if (shape === "point" && e.startMs !== null) {
    title.textContent = `${clockTime(e.startMs)} ${e.title || "（無標題）"}`;
  }
  if (shape === "block" && e.location) b.append(el("span", "ev-where", e.location));
  const about = [
    e.title || "（無標題）",
    whenText(e),
    e.location,
    CATEGORY_LABEL[e.category],
  ].filter(Boolean);
  b.title = about.join("\n");
  // A short block may show no text at all; its name still says everything.
  b.setAttribute("aria-label", about.join("，"));
  b.addEventListener("click", () => (e.editable ? openOwn(e) : openInfo(e)));
  return b;
}

/** A confirmed block: drawn apart from events; opens its details. */
function plannedElement(p: PlannedView): HTMLElement {
  const b = el("button", "ev ev-block plan");
  b.type = "button";
  b.setAttribute("aria-haspopup", "dialog");
  if (p.taskDone) b.classList.add("done");
  b.addEventListener("click", () => openPlanDetail(p));
  const text = plannedText(p);
  b.title = text;
  b.setAttribute("aria-label", text.split("\n").join("，"));
  const title = el("span", "ev-title", p.title);
  title.prepend(el("span", "ev-clock", `${clockTime(p.startMs)} `));
  const time = el("span", "ev-time", `${clockTime(p.startMs)}–${clockTime(p.endMs)}`);
  time.append(el("span", "ev-rounds", `・${p.rounds} 輪`));
  b.append(title, time);
  return b;
}

// ---------------------------------------------------------------- imported event info

function openInfo(e: ShownEvent) {
  $("info-title").textContent = e.title || "（無標題）";
  $("info-when").textContent = whenText(e);
  $("info-where").textContent = e.location ? `地點：${e.location}` : "";
  const cal = calendars.find((c) => c.id === e.calendarId);
  $("info-from").textContent = cal ? `來自：${cal.name}` : "";
  $("info-cat").textContent = `分類：${CATEGORY_LABEL[e.category]}`;
  $<HTMLDialogElement>("info-dialog").showModal();
}

// ---------------------------------------------------------------- own event dialog

let editing: ShownEvent | null = null;

function ownForm(): OwnForm {
  return {
    title: $<HTMLInputElement>("own-title").value,
    location: $<HTMLInputElement>("own-location").value,
    category: $<HTMLSelectElement>("own-category").value as Category,
    allDay: $<HTMLInputElement>("own-allday").checked,
    date: $<HTMLInputElement>("own-date").value,
    startTime: $<HTMLInputElement>("own-start").value,
    endTime: $<HTMLInputElement>("own-end").value,
    endDate: $<HTMLInputElement>("own-enddate").value,
  };
}

function syncOwnFields() {
  const f = ownForm();
  $("own-times").hidden = f.allDay;
  $("own-enddate-wrap").hidden = !f.allDay;
  $("own-end-wrap").hidden = f.category === "deadline";
  let note = "";
  if (f.category === "deadline" && !f.allDay) note = "截止日只需要一個時間。";
  else if (f.category === "holiday" && f.allDay)
    note = "這幾天會改用假日的開放時段。今天才設定的假日，今天的開放時段不變。";
  else if (!f.allDay) {
    const r = ownPayload(f);
    if ("ok" in r && r.overnight) note = "結束時間不晚於開始時間，會算到隔天。";
  }
  $("own-note").textContent = note;
  $("own-msg").textContent = "";
}

function openOwn(e: ShownEvent | null, day: Date = new Date(), hour = 19) {
  editing = e;
  const f = formFor(e, day, hour);
  $("own-heading").textContent = e ? "修改行程" : "新增行程";
  $<HTMLInputElement>("own-title").value = f.title;
  $<HTMLInputElement>("own-location").value = f.location;
  $<HTMLSelectElement>("own-category").value = f.category;
  $<HTMLInputElement>("own-allday").checked = f.allDay;
  $<HTMLInputElement>("own-date").value = f.date;
  $<HTMLInputElement>("own-start").value = f.startTime;
  $<HTMLInputElement>("own-end").value = f.endTime;
  $<HTMLInputElement>("own-enddate").value = f.endDate;
  $("own-delete").hidden = !e;
  syncOwnFields();
  $<HTMLDialogElement>("own-dialog").showModal();
  $<HTMLInputElement>("own-title").focus();
}

async function saveOwn() {
  const r = ownPayload(ownForm());
  if ("error" in r) {
    $("own-msg").textContent = r.error;
    return;
  }
  try {
    if (editing) await invoke("calendar_own_update", { id: editing.id, event: r.ok });
    else await invoke<number>("calendar_own_add", { event: r.ok });
    $<HTMLDialogElement>("own-dialog").close();
    const shownWeek = mondayOf(
      new Date(r.ok.startMs ?? parseIsoDate(r.ok.startDate ?? "")?.getTime() ?? Date.now()),
    );
    if (shownWeek.getTime() !== monday.getTime()) {
      monday = shownWeek;
      toast("已儲存，已切換到那一週");
    } else {
      toast("已儲存");
    }
    await refresh();
  } catch (e) {
    $("own-msg").textContent = errorText(e);
  }
}

async function deleteOwn() {
  if (!editing) return;
  const ok = await confirmDialog(`刪除「${editing.title}」？`, "刪除後無法復原。", "刪除");
  if (!ok) return;
  try {
    await invoke("calendar_own_delete", { id: editing.id });
    $<HTMLDialogElement>("own-dialog").close();
    await refresh();
  } catch (e) {
    $("own-msg").textContent = errorText(e);
  }
}

// ---------------------------------------------------------------- rules dialog

let savedRules: Rule[] = [];
let draft: Rule[] = [];
let preview: TitleGroup[] = [];
let previewTimer: ReturnType<typeof setTimeout> | undefined;

const sameRules = (a: Rule[], b: Rule[]) =>
  a.length === b.length &&
  a.every((r, i) => r.keyword === b[i].keyword && r.category === b[i].category);

async function openRules() {
  try {
    savedRules = await invoke<Rule[]>("calendar_rules_get");
  } catch (e) {
    toast(errorText(e));
    return;
  }
  draft = savedRules.map((r) => ({ ...r }));
  $("rules-msg").textContent = "";
  renderRules();
  await refreshPreview();
  $<HTMLDialogElement>("rules-dialog").showModal();
}

function renderRules() {
  const say = (why: string) => {
    $("rules-msg").textContent = why;
  };
  $("rules-list").replaceChildren(
    ...draft.map((rule, i) => {
      const li = el("li", "rule-row");
      const keyword = el("input");
      keyword.type = "text";
      keyword.maxLength = 50;
      keyword.placeholder = "關鍵字，例如 exam";
      keyword.value = rule.keyword;
      keyword.setAttribute("aria-label", `第 ${i + 1} 條規則的關鍵字`);
      keyword.addEventListener("input", () => {
        draft[i].keyword = keyword.value;
        schedulePreview();
      });
      const arrow = el("span", "rule-arrow", "→");
      const cat = el("select");
      cat.setAttribute("aria-label", `第 ${i + 1} 條規則的分類`);
      for (const c of RULE_CATEGORIES) {
        const o = el("option", "", CATEGORY_LABEL[c]);
        o.value = c;
        cat.append(o);
      }
      cat.value = rule.category;
      cat.addEventListener("change", () => {
        draft[i].category = cat.value as Category;
        schedulePreview();
      });
      const up = el("button", "small ghost", "↑");
      up.type = "button";
      up.setAttribute("aria-label", "上移");
      up.addEventListener("click", () => moveRule(i, -1));
      setBlocked(up, i === 0 ? "已經是第一條" : null, say);
      const down = el("button", "small ghost", "↓");
      down.type = "button";
      down.setAttribute("aria-label", "下移");
      down.addEventListener("click", () => moveRule(i, 1));
      setBlocked(down, i === draft.length - 1 ? "已經是最後一條" : null, say);
      const remove = el("button", "small ghost danger", "✕");
      remove.type = "button";
      remove.setAttribute("aria-label", "刪除這條規則");
      remove.addEventListener("click", () => {
        draft.splice(i, 1);
        renderRules();
        schedulePreview();
      });
      li.append(el("span", "rule-no", `${i + 1}.`), keyword, arrow, cat, up, down, remove);
      return li;
    }),
  );
}

function moveRule(i: number, by: number) {
  const j = i + by;
  if (j < 0 || j >= draft.length) return;
  [draft[i], draft[j]] = [draft[j], draft[i]];
  renderRules();
  schedulePreview();
}

function schedulePreview() {
  clearTimeout(previewTimer);
  previewTimer = setTimeout(() => void refreshPreview(), 200);
}

async function refreshPreview() {
  try {
    preview = await invoke<TitleGroup[]>("calendar_rules_preview", { rules: draft });
    $("rules-msg").textContent = "";
  } catch (e) {
    $("rules-msg").textContent = errorText(e);
  }
  renderPreview();
}

function renderPreview() {
  const onlyUnmatched = $<HTMLInputElement>("rules-unmatched").checked;
  const shown = preview.filter((g) => !onlyUnmatched || g.rule === null);
  $("rules-preview-empty").hidden = preview.length > 0;
  $("rules-preview").replaceChildren(
    ...shown.map((g) => {
      const li = el("li", "preview-row");
      const title = el("span", "preview-title", g.title || "（無標題）");
      title.title = g.title;
      const meta = el("span", "preview-meta", `${g.count} 筆${g.allDay ? "・全天" : ""}`);
      const chip = el("span", `chip cat-${g.category}`, CATEGORY_LABEL[g.category]);
      const why = el("span", "preview-why", ruleText(g));
      li.append(title, meta, chip, why);
      return li;
    }),
  );
}

async function saveRules() {
  try {
    savedRules = await invoke<Rule[]>("calendar_rules_set", { rules: draft });
    $<HTMLDialogElement>("rules-dialog").close();
    toast("分類規則已儲存");
    await loadWeek();
  } catch (e) {
    $("rules-msg").textContent = errorText(e);
  }
}

async function closeRules() {
  if (!sameRules(draft, savedRules)) {
    const leave = await confirmDialog("放棄未儲存的規則？", "剛才的修改不會保留。", "放棄");
    if (!leave) return;
  }
  $<HTMLDialogElement>("rules-dialog").close();
}

// ---------------------------------------------------------------- wiring

function mount() {
  const cat = $<HTMLSelectElement>("own-category");
  for (const c of OWN_CATEGORIES) {
    const o = el("option", "", CATEGORY_LABEL[c]);
    o.value = c;
    cat.append(o);
  }

  $("week-prev").addEventListener("click", () => {
    monday = addDays(monday, -7);
    void loadWeek();
  });
  $("week-next").addEventListener("click", () => {
    monday = addDays(monday, 7);
    void loadWeek();
  });
  $("week-today").addEventListener("click", () => {
    monday = mondayOf(new Date());
    void loadWeek();
  });

  $("cal-import").addEventListener("click", () => void importFile(null));
  $("cal-rules").addEventListener("click", () => void openRules());
  $("own-new").addEventListener("click", () => {
    const now = new Date();
    const inWeek = mondayOf(now).getTime() === monday.getTime();
    openOwn(null, inWeek ? now : monday, inWeek ? now.getHours() + 1 : 19);
  });

  for (const id of [
    "own-title",
    "own-category",
    "own-allday",
    "own-date",
    "own-start",
    "own-end",
    "own-enddate",
  ]) {
    $(id).addEventListener("input", syncOwnFields);
    $(id).addEventListener("change", syncOwnFields);
  }
  $("own-form").addEventListener("submit", (e) => {
    e.preventDefault();
    void saveOwn();
  });
  $("own-cancel").addEventListener("click", () => $<HTMLDialogElement>("own-dialog").close());
  $("own-delete").addEventListener("click", () => void deleteOwn());

  $("info-close").addEventListener("click", () => $<HTMLDialogElement>("info-dialog").close());
  $("info-rules").addEventListener("click", () => {
    $<HTMLDialogElement>("info-dialog").close();
    void openRules();
  });

  $("rename-form").addEventListener("submit", (e) => {
    e.preventDefault();
    void saveRename();
  });
  $("rename-cancel").addEventListener("click", () => $<HTMLDialogElement>("rename-dialog").close());

  $("rules-add").addEventListener("click", () => {
    draft.push({ keyword: "", category: "exam" });
    renderRules();
    const inputs = $("rules-list").querySelectorAll("input");
    inputs[inputs.length - 1]?.focus();
  });
  $("rules-unmatched").addEventListener("change", renderPreview);
  $("rules-save").addEventListener("click", () => void saveRules());
  $("rules-cancel").addEventListener("click", () => void closeRules());
  // Esc: ask about unsaved rules instead of closing at once.
  $("rules-dialog").addEventListener("cancel", (e) => {
    e.preventDefault();
    void closeRules();
  });

  mountTasks({ toast, confirm: confirmDialog, changed: () => void refresh() });
  mountPlanSettings({ toast, confirm: confirmDialog });
  mountPropose({ toast, changed: () => void refresh() });
  mountPlanDetail({
    toast,
    confirm: confirmDialog,
    openTask: openTaskById,
    changed: () => void refresh(),
  });

  // Back to this window after changes elsewhere: show the latest.
  window.addEventListener("focus", () => {
    void refresh();
    void loadTasks();
  });
  void refresh().then(() => {
    const scroll = $("week-scroll");
    scroll.scrollTop = 0;
  });
}

mount();
