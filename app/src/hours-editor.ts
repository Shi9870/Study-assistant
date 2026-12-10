// Open-hours editor for one day type (weekday or weekend). Each open window
// is set with wheel pickers, start and end, hours and minutes (5-minute
// steps); a 24-hour bar above shows the open time at a glance.
//
// Rules match the backend: start < 24:00, end <= 24:00, start != end, and an
// end at or before the start runs past midnight.

import { makeWheel } from "./wheel.ts";

export type TimeWindow = { startMin: number; endMin: number };
export type DayRule = { kind: "unrestricted" } | { kind: "windows"; windows: TimeWindow[] };

const DAY = 24 * 60;
const pad = (n: number) => String(n).padStart(2, "0");
const at = (m: number) => `${pad(Math.floor(m / 60))}:${pad(m % 60)}`;
const wrap = (m: number) => ((m % DAY) + DAY) % DAY;
const crossesMidnight = (w: TimeWindow) => w.endMin <= w.startMin;

/** "18:00–24:00、12:00–13:00", or a whole-day phrase. */
export function describeDay(rule: DayRule): string {
  if (rule.kind === "unrestricted") return "不限時段";
  if (!rule.windows.length) return "整天不開放";
  return rule.windows
    .map((w) => `${at(w.startMin)}–${at(w.endMin)}${crossesMidnight(w) ? "（到隔天）" : ""}`)
    .join("、");
}

/**
 * Moves one end of `w` to `min` (any value, wrapped onto the clock; an end at
 * 00:00 means 24:00).
 * Returns null if that would make start and end meet.
 */
export function moveEnd(w: TimeWindow, end: "start" | "end", min: number): TimeWindow | null {
  const m = wrap(min);
  const other = wrap(end === "start" ? w.endMin : w.startMin);
  if (m === other) return null;
  return end === "start"
    ? { startMin: m, endMin: w.endMin }
    : { startMin: w.startMin, endMin: m === 0 ? DAY : m };
}

export const MINUTE_STEP = 5;
export const HOUR_LABELS = Array.from({ length: 24 }, (_, h) => pad(h));
export const MINUTE_LABELS = Array.from({ length: 60 / MINUTE_STEP }, (_, i) =>
  pad(i * MINUTE_STEP),
);

/** Wheel positions for a time: hour 0-23, minute index (24:00 shows as 00:00). */
export function wheelPos(min: number): { hour: number; minute: number } {
  const m = wrap(min);
  return { hour: Math.floor(m / 60), minute: Math.floor((m % 60) / MINUTE_STEP) };
}

/** The window with one end set from its wheels, or null if start and end would meet. */
export function fromWheels(
  w: TimeWindow,
  end: "start" | "end",
  hour: number,
  minute: number,
): TimeWindow | null {
  return moveEnd(w, end, hour * 60 + minute * MINUTE_STEP);
}

/** Stretches of the day a window covers, in minutes; one past midnight is two. */
export function segments(w: TimeWindow): [number, number][] {
  if (!crossesMidnight(w)) return [[w.startMin, w.endMin]];
  return w.endMin > 0
    ? [
        [w.startMin, DAY],
        [0, w.endMin],
      ]
    : [[w.startMin, DAY]];
}

export const SAME_TIME = "開始和結束不能是同一個時間";

/** "18:00 到 24:00", with （到隔天） for a window past midnight. */
export function windowText(w: TimeWindow): string {
  return `${at(w.startMin)} 到 ${at(w.endMin)}${crossesMidnight(w) ? "（到隔天）" : ""}`;
}

// ---- the 24-hour bar (read only) ----

function timeline(windows: TimeWindow[]): { el: HTMLElement; refresh: () => void } {
  const el = document.createElement("div");
  el.className = "timeline";
  el.setAttribute("aria-hidden", "true"); // the rows below say the same in words
  const bar = document.createElement("div");
  bar.className = "timeline-bar";
  const scale = document.createElement("div");
  scale.className = "timeline-scale";
  for (const h of [0, 6, 12, 18, 24]) {
    const t = document.createElement("span");
    t.textContent = String(h);
    t.style.left = `${(h / 24) * 100}%`;
    scale.append(t);
  }
  el.append(bar, scale);
  const refresh = () =>
    bar.replaceChildren(
      ...windows.flatMap(segments).map(([from, to]) => {
        const s = document.createElement("span");
        s.className = "timeline-open";
        s.style.left = `${(from / DAY) * 100}%`;
        s.style.width = `${((to - from) / DAY) * 100}%`;
        return s;
      }),
    );
  refresh();
  return { el, refresh };
}

// ---- the editor ----

function option(value: number, label: string): HTMLOptionElement {
  const o = document.createElement("option");
  o.value = String(value);
  o.textContent = label;
  return o;
}

type Mode = "unrestricted" | "windows" | "closed";

function modeOf(rule: DayRule): Mode {
  if (rule.kind === "unrestricted") return "unrestricted";
  return rule.windows.length ? "windows" : "closed";
}

/** One window: start wheels, end wheels, its text, and 移除. */
function windowRow(
  windows: TimeWindow[],
  i: number,
  changed: () => void,
  remove: () => void,
): HTMLLIElement {
  const li = document.createElement("li");
  li.className = "window-row";
  const text = document.createElement("span");
  text.className = "window-text";
  const note = document.createElement("span");
  note.className = "hint warn";
  note.setAttribute("role", "status");
  const show = () => (text.textContent = windowText(windows[i]));

  const pickers = (end: "start" | "end") => {
    const pos = wheelPos(end === "start" ? windows[i].startMin : windows[i].endMin);
    const box = document.createElement("span");
    box.className = "time-wheels";
    let hour = pos.hour;
    let minute = pos.minute;
    const pick = (h: number, m: number) => {
      const next = fromWheels(windows[i], end, h, m);
      if (!next) {
        note.textContent = SAME_TIME;
        return false;
      }
      note.textContent = "";
      windows[i] = next;
      [hour, minute] = [h, m];
      show();
      changed();
      return true;
    };
    const word = end === "start" ? "開始" : "結束";
    const h = makeWheel(HOUR_LABELS, hour, `第 ${i + 1} 段${word}的時`, (v) => pick(v, minute));
    const m = makeWheel(MINUTE_LABELS, minute, `第 ${i + 1} 段${word}的分`, (v) => pick(hour, v));
    const colon = document.createElement("span");
    colon.textContent = ":";
    box.append(h.el, colon, m.el);
    return box;
  };

  const wheels = document.createElement("div");
  wheels.className = "window-wheels";
  const to = document.createElement("span");
  to.textContent = "到";
  const removeBtn = document.createElement("button");
  removeBtn.type = "button";
  removeBtn.className = "ghost small";
  removeBtn.textContent = "移除";
  removeBtn.addEventListener("click", remove);
  wheels.append(pickers("start"), to, pickers("end"), removeBtn);
  li.append(wheels, text, note);
  show();
  return li;
}

/** The words of the mode menu; `unrestricted` null leaves that choice out. */
export type DayWords = {
  what: string;
  unrestricted: string | null;
  windows: string;
  closed: string;
};

export const OPEN_HOURS_WORDS: DayWords = {
  what: "開放方式",
  unrestricted: "不限時段",
  windows: "只在以下時段開放",
  closed: "整天不開放",
};

/**
 * Renders the editor into `box`. `get` reads the current rule, `set` stores
 * a new one; the editor re-renders itself after structural changes.
 */
export function renderDay(
  box: HTMLElement,
  title: string,
  get: () => DayRule,
  set: (r: DayRule) => void,
  words: DayWords = OPEN_HOURS_WORDS,
) {
  const render = () => renderDay(box, title, get, set, words);
  const rule = get();
  const h3 = document.createElement("h3");
  h3.textContent = title;

  const mode = document.createElement("select");
  mode.setAttribute("aria-label", `${title}的${words.what}`);
  const modes: Mode[] =
    words.unrestricted === null ? ["windows", "closed"] : ["unrestricted", "windows", "closed"];
  const label: Record<Mode, string> = {
    unrestricted: words.unrestricted ?? "",
    windows: words.windows,
    closed: words.closed,
  };
  mode.append(...modes.map((m, i) => option(i, label[m])));
  mode.value = String(Math.max(0, modes.indexOf(modeOf(rule))));
  mode.addEventListener("change", () => {
    const m = modes[Number(mode.value)];
    if (m === "unrestricted") set({ kind: "unrestricted" });
    else if (m === "closed") set({ kind: "windows", windows: [] });
    else set({ kind: "windows", windows: [{ startMin: 18 * 60, endMin: DAY }] });
    render();
  });

  const children: Element[] = [h3, mode];
  if (rule.kind === "windows" && rule.windows.length) {
    const windows = rule.windows.map((w) => ({ ...w }));
    const save = () => set({ kind: "windows", windows: windows.map((w) => ({ ...w })) });
    const bar = timeline(windows);
    const list = document.createElement("ul");
    list.className = "window-list";
    windows.forEach((_, i) => {
      list.append(
        windowRow(
          windows,
          i,
          () => {
            bar.refresh();
            save();
          },
          () => {
            windows.splice(i, 1);
            save(); // no windows left shows as "整天不開放"
            render();
          },
        ),
      );
    });
    const add = document.createElement("button");
    add.type = "button";
    add.className = "ghost small";
    add.textContent = "＋ 新增時段";
    add.addEventListener("click", () => {
      windows.push({ startMin: 12 * 60, endMin: 13 * 60 });
      save();
      render();
    });
    children.push(bar.el, list, add);
  }
  box.replaceChildren(...children);
}
