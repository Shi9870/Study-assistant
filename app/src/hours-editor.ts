// Open-hours editor for one day type (weekday or weekend).
// Times use hour and minute selects so they always read as 24-hour clock.

export type TimeWindow = { startMin: number; endMin: number };
export type DayRule = { kind: "unrestricted" } | { kind: "windows"; windows: TimeWindow[] };

const MIDNIGHT = 24 * 60;
const pad = (n: number) => String(n).padStart(2, "0");

function option(value: number, label: string): HTMLOptionElement {
  const o = document.createElement("option");
  o.value = String(value);
  o.textContent = label;
  return o;
}

/** Hour + minute selects. `allow24` adds 24:00 (midnight at the end of the day). */
function timePicker(min: number, allow24: boolean, onChange: (min: number) => void): HTMLElement {
  const span = document.createElement("span");
  const hour = document.createElement("select");
  const minute = document.createElement("select");
  hour.setAttribute("aria-label", "時");
  minute.setAttribute("aria-label", "分");
  for (let h = 0; h <= (allow24 ? 24 : 23); h++) hour.append(option(h, pad(h)));
  const minutes = new Set([0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, min % 60]);
  for (const m of [...minutes].sort((a, b) => a - b)) minute.append(option(m, pad(m)));
  hour.value = String(Math.floor(min / 60));
  minute.value = String(min % 60);
  const sync = () => {
    if (hour.value === "24") minute.value = "0";
    minute.disabled = hour.value === "24";
    onChange(Number(hour.value) * 60 + Number(minute.value));
  };
  minute.disabled = hour.value === "24";
  hour.addEventListener("change", sync);
  minute.addEventListener("change", sync);
  span.append(hour, document.createTextNode(":"), minute);
  return span;
}

/** "18:00–24:00、12:00–13:00", or a whole-day phrase. */
export function describeDay(rule: DayRule): string {
  if (rule.kind === "unrestricted") return "不限時段";
  if (!rule.windows.length) return "整天不開放";
  const at = (m: number) => `${pad(Math.floor(m / 60))}:${pad(m % 60)}`;
  return rule.windows
    .map((w) => `${at(w.startMin)}–${at(w.endMin)}${w.endMin <= w.startMin ? "（到隔天）" : ""}`)
    .join("、");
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
  mode.append(
    option(0, "不限時段"),
    option(1, "只在以下時段開放"),
    option(2, "整天不開放"),
  );
  const modes: Mode[] = ["unrestricted", "windows", "closed"];
  mode.value = String(modes.indexOf(modeOf(rule)));
  mode.addEventListener("change", () => {
    const m = modes[Number(mode.value)];
    if (m === "unrestricted") set({ kind: "unrestricted" });
    else if (m === "closed") set({ kind: "windows", windows: [] });
    else set({ kind: "windows", windows: [{ startMin: 18 * 60, endMin: MIDNIGHT }] });
    render();
  });

  const children: HTMLElement[] = [h3, mode];
  if (rule.kind === "windows" && rule.windows.length) {
    const windows = rule.windows.map((w) => ({ ...w }));
    const save = () => set({ kind: "windows", windows: windows.map((w) => ({ ...w })) });
    windows.forEach((w, i) => {
      const row = document.createElement("div");
      row.className = "svc-window";
      const next = document.createElement("span");
      next.className = "next-day";
      const mark = () => (next.textContent = w.endMin <= w.startMin ? "（到隔天）" : "");
      mark();
      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "ghost small";
      remove.textContent = "移除";
      remove.addEventListener("click", () => {
        windows.splice(i, 1);
        save(); // no windows left shows as "整天不開放"
        render();
      });
      row.append(
        timePicker(w.startMin, false, (m) => { w.startMin = m; mark(); save(); }),
        document.createTextNode(" 到 "),
        timePicker(w.endMin, true, (m) => { w.endMin = m; mark(); save(); }),
        next,
        remove,
      );
      children.push(row);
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
    children.push(add);
  }
  box.replaceChildren(...children);
}
