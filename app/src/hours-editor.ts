// Open-hours editor for one day type (weekday or weekend): a 24-hour dial.
// Each open window is an arc. Drag either end to change it, or drag the arc
// to move the whole window. Ends snap to 15 minutes. The handles also take
// arrow keys: 5 minutes a press, 1 hour with Shift.
//
// Rules match the backend: start < 24:00, end <= 24:00, start != end, and an
// end at or before the start runs past midnight.

export type TimeWindow = { startMin: number; endMin: number };
export type DayRule = { kind: "unrestricted" } | { kind: "windows"; windows: TimeWindow[] };

const DAY = 24 * 60;
const SNAP = 15;
const pad = (n: number) => String(n).padStart(2, "0");
const at = (m: number) => `${pad(Math.floor(m / 60))}:${pad(m % 60)}`;
const wrap = (m: number) => ((m % DAY) + DAY) % DAY;
const crossesMidnight = (w: TimeWindow) => w.endMin <= w.startMin;
/** Window length in minutes (a full day when start and end share a point). */
const length = (w: TimeWindow) => wrap(w.endMin - w.startMin) || DAY;

/** "18:00–24:00、12:00–13:00", or a whole-day phrase. */
export function describeDay(rule: DayRule): string {
  if (rule.kind === "unrestricted") return "不限時段";
  if (!rule.windows.length) return "整天不開放";
  return rule.windows
    .map((w) => `${at(w.startMin)}–${at(w.endMin)}${crossesMidnight(w) ? "（到隔天）" : ""}`)
    .join("、");
}

/**
 * Moves one end of `w` to `min` (any value, wrapped onto the clock).
 * Returns null if that would make start and end meet.
 */
export function moveEnd(w: TimeWindow, end: "start" | "end", min: number): TimeWindow | null {
  const m = wrap(min);
  const other = wrap(end === "start" ? w.endMin : w.startMin);
  if (m === other) return null;
  return end === "start" ? { startMin: m, endMin: w.endMin } : { startMin: w.startMin, endMin: m === 0 ? DAY : m };
}

/** Shifts the whole window by `delta` minutes, keeping its length. */
export function shift(w: TimeWindow, delta: number): TimeWindow {
  const startMin = wrap(w.startMin + delta);
  const end = wrap(startMin + length(w));
  return { startMin, endMin: end === 0 ? DAY : end };
}

const snap = (m: number) => Math.round(m / SNAP) * SNAP;

// ---- the dial ----

const SVG = "http://www.w3.org/2000/svg";
const R = 80; // ring radius
function svg<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number> = {}) {
  const e = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
  return e;
}
function point(min: number, r = R): [number, number] {
  const a = (min / DAY) * 2 * Math.PI;
  return [r * Math.sin(a), -r * Math.cos(a)];
}
function arcPath(w: TimeWindow): string {
  const len = length(w);
  if (len === DAY) {
    // A full circle cannot be one arc: draw two halves.
    const [x0, y0] = point(w.startMin);
    const [x1, y1] = point(w.startMin + DAY / 2);
    return `M ${x0} ${y0} A ${R} ${R} 0 1 1 ${x1} ${y1} A ${R} ${R} 0 1 1 ${x0} ${y0}`;
  }
  const [x0, y0] = point(w.startMin);
  const [x1, y1] = point(w.endMin);
  return `M ${x0} ${y0} A ${R} ${R} 0 ${len > DAY / 2 ? 1 : 0} 1 ${x1} ${y1}`;
}

/** Clock minute under the pointer. */
function minuteAt(el: SVGSVGElement, e: PointerEvent): number {
  const r = el.getBoundingClientRect();
  const x = e.clientX - (r.left + r.width / 2);
  const y = e.clientY - (r.top + r.height / 2);
  const a = Math.atan2(x, -y); // 0 at the top, clockwise
  return wrap(((a < 0 ? a + 2 * Math.PI : a) / (2 * Math.PI)) * DAY);
}

/**
 * The dial for `windows`. `changed` runs after every move (the dial updates
 * itself in place, so a drag is never interrupted by a re-render).
 */
function dial(windows: TimeWindow[], changed: () => void): { el: SVGSVGElement; refresh: () => void } {
  const el = svg("svg", { viewBox: "-118 -118 236 236", class: "dial", role: "group", "aria-label": "開放時段" });
  el.append(svg("circle", { r: R, class: "dial-track" }));
  for (let h = 0; h < 24; h++) {
    const [x0, y0] = point(h * 60, R + 12);
    const [x1, y1] = point(h * 60, R + (h % 3 === 0 ? 17 : 15));
    el.append(svg("line", { x1: x0, y1: y0, x2: x1, y2: y1, class: "dial-tick" }));
    if (h % 3 === 0) {
      const [tx, ty] = point(h * 60, R + 28);
      const t = svg("text", { x: tx, y: ty, class: "dial-hour" });
      t.textContent = String(h);
      el.append(t);
    }
  }
  const center = svg("text", { x: 0, y: -4, class: "dial-center" });
  const centerSub = svg("text", { x: 0, y: 16, class: "dial-center-sub" });
  el.append(center, centerSub);

  let current = 0; // the window shown in the middle
  const showCenter = () => {
    const w = windows[current];
    if (!w) return;
    center.textContent = `${at(w.startMin)}–${at(w.endMin)}`;
    centerSub.textContent = crossesMidnight(w) ? "到隔天" : windows.length > 1 ? `第 ${current + 1} 段` : "";
  };

  const parts = windows.map((_, i) => {
    const arc = svg("path", { class: "dial-arc" });
    const handle = (end: "start" | "end") => {
      const h = svg("circle", { r: 9, class: `dial-handle ${end}`, tabindex: 0, role: "slider" });
      h.setAttribute("aria-label", `第 ${i + 1} 段${end === "start" ? "開始" : "結束"}`);
      h.setAttribute("aria-valuemin", "0");
      h.setAttribute("aria-valuemax", String(DAY));
      const set = (next: TimeWindow | null) => {
        if (!next) return;
        windows[i] = next;
        current = i;
        refresh();
        changed();
      };
      h.addEventListener("pointerdown", (e) => {
        e.preventDefault();
        h.setPointerCapture(e.pointerId);
        h.focus();
        current = i;
        showCenter();
      });
      h.addEventListener("pointermove", (e) => {
        if (!h.hasPointerCapture(e.pointerId)) return;
        set(moveEnd(windows[i], end, snap(minuteAt(el, e))));
      });
      h.addEventListener("focus", () => {
        current = i;
        showCenter();
      });
      h.addEventListener("keydown", (e) => {
        const step = e.shiftKey ? 60 : 5;
        const dir = e.key === "ArrowUp" || e.key === "ArrowRight" ? 1 : e.key === "ArrowDown" || e.key === "ArrowLeft" ? -1 : 0;
        if (!dir) return;
        e.preventDefault();
        const w = windows[i];
        set(moveEnd(w, end, (end === "start" ? w.startMin : w.endMin) + dir * step));
      });
      return h;
    };
    const start = handle("start");
    const end = handle("end");

    // Dragging the arc moves the whole window.
    let grab: { from: number; window: TimeWindow } | null = null;
    arc.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      arc.setPointerCapture(e.pointerId);
      grab = { from: minuteAt(el, e), window: { ...windows[i] } };
      current = i;
      showCenter();
    });
    arc.addEventListener("pointermove", (e) => {
      if (!grab || !arc.hasPointerCapture(e.pointerId)) return;
      let delta = minuteAt(el, e) - grab.from;
      if (delta > DAY / 2) delta -= DAY;
      if (delta < -DAY / 2) delta += DAY;
      windows[i] = shift(grab.window, snap(delta));
      refresh();
      changed();
    });
    arc.addEventListener("pointerup", () => (grab = null));
    return { arc, start, end };
  });
  for (const p of parts) el.append(p.arc);
  for (const p of parts) el.append(p.start, p.end);

  function refresh() {
    windows.forEach((w, i) => {
      const p = parts[i];
      p.arc.setAttribute("d", arcPath(w));
      for (const [h, m] of [
        [p.start, w.startMin],
        [p.end, w.endMin],
      ] as const) {
        const [x, y] = point(m);
        h.setAttribute("cx", String(x));
        h.setAttribute("cy", String(y));
        h.setAttribute("aria-valuenow", String(m));
        h.setAttribute("aria-valuetext", at(m));
      }
    });
    showCenter();
  }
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

/**
 * Renders the editor into `box`. `get` reads the current rule, `set` stores
 * a new one; the editor re-renders itself after structural changes.
 */
export function renderDay(box: HTMLElement, title: string, get: () => DayRule, set: (r: DayRule) => void) {
  const render = () => renderDay(box, title, get, set);
  const rule = get();
  const h3 = document.createElement("h3");
  h3.textContent = title;

  const mode = document.createElement("select");
  mode.setAttribute("aria-label", `${title}的開放方式`);
  mode.append(option(0, "不限時段"), option(1, "只在以下時段開放"), option(2, "整天不開放"));
  const modes: Mode[] = ["unrestricted", "windows", "closed"];
  mode.value = String(modes.indexOf(modeOf(rule)));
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
    const list = document.createElement("ul");
    list.className = "dial-list";
    const labels: HTMLSpanElement[] = [];
    const relabel = () =>
      windows.forEach((w, i) => {
        labels[i].textContent = `${at(w.startMin)} 到 ${at(w.endMin)}${crossesMidnight(w) ? "（到隔天）" : ""}`;
      });
    const d = dial(windows, () => {
      relabel();
      save();
    });
    windows.forEach((_, i) => {
      const li = document.createElement("li");
      const label = document.createElement("span");
      labels.push(label);
      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "ghost small";
      remove.textContent = "移除";
      remove.addEventListener("click", () => {
        windows.splice(i, 1);
        save(); // no windows left shows as "整天不開放"
        render();
      });
      li.append(label, remove);
      list.append(li);
    });
    relabel();
    const add = document.createElement("button");
    add.type = "button";
    add.className = "ghost small";
    add.textContent = "＋ 新增時段";
    add.addEventListener("click", () => {
      windows.push({ startMin: 12 * 60, endMin: 13 * 60 });
      save();
      render();
    });
    children.push(d.el, list, add);
  }
  box.replaceChildren(...children);
}
