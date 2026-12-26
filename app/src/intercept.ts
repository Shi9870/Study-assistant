// The intercept window: why a program was stopped, and the ways forward.
// Service names come from the user, so everything is shown with textContent.
// The unlock wait is timed by the backend; the countdown here is only a display.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { setBlocked } from "./blocked.ts";
import { mountEarlyEnd } from "./early-end-ui";
import { type DayRule, describeDay } from "./hours-editor";

type UnlockLevel = "lenient" | "standard" | "strict";
type InterceptView = {
  at: number;
  serviceId: number | null;
  serviceName: string;
  /** Blocked because a focus round is running. */
  focus: boolean;
  /** Blocked because it is outside the service's open hours. */
  hours: boolean;
  /** Windows refused to close it (it runs as administrator). */
  accessDenied: boolean;
  openHours: { weekday: DayRule; weekend: DayRule } | null;
  nextOpenMs: number | null;
  roundsToday: number;
  unlockLevel: UnlockLevel;
  canStartFocus: boolean;
  /** A focus round is running or paused right now. */
  inFocus: boolean;
  /** Today follows the 假日 open hours: a weekend, or a 假日 in the calendar. */
  dayOff: boolean;
  /** Covers the screen while a program that could not be closed runs. */
  covering: boolean;
};
type UnlockTicket = { level: UnlockLevel; waitMs: number };
type UnlockFailure =
  | { type: "notStarted" | "reasonRequired" | "notFound" | "storage" }
  | { type: "tooSoon"; remainingMs: number };

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const pad = (n: number) => String(n).padStart(2, "0");
const clock = (d: Date) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;

/** "今天 18:00", "明天 18:00", or "1/6（週一）18:00". */
function when(ms: number): string {
  const d = new Date(ms);
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((day(d) - day(new Date())) / 86_400_000);
  if (days === 0) return `今天 ${clock(d)}`;
  if (days === 1) return `明天 ${clock(d)}`;
  return `${d.getMonth() + 1}/${d.getDate()}（週${"日一二三四五六"[d.getDay()]}）${clock(d)}`;
}

function reasonText(v: InterceptView): string {
  if (v.focus && v.hours) return "目前正在專注，也不在開放時段。兩項限制都解除後才能開啟。";
  if (v.focus) return "這個程式在專注時會封鎖。請在這一輪結束後再試。";
  return "目前不在開放時段。";
}

let view: InterceptView | null = null;
let countdown: number | undefined;
let deadline = 0;
let stopEarly: (() => void) | null = null;

function stopCountdown() {
  if (countdown !== undefined) clearInterval(countdown);
  countdown = undefined;
  stopEarly?.();
  stopEarly = null;
}

/** Ending the focus round early, the same flow as the main window's 結束. */
function beginEarlyEnd() {
  const box = $("early");
  $("early-start").hidden = true;
  box.hidden = false;
  stopEarly = mountEarlyEnd(
    box,
    (message) => {
      stopEarly = null;
      box.hidden = true;
      const done = $("done");
      done.textContent = view?.hours
        ? `${message}目前仍不在開放時段。`
        : `${message}可以重新開啟程式了。`;
      done.hidden = false;
    },
    () => {
      stopEarly = null;
      box.hidden = true;
      $("early-start").hidden = false;
    },
  );
}

/** While covering there is no 關閉: it ends when the program exits or is no longer blocked. */
function setCover(on: boolean) {
  document.body.classList.toggle("cover", on);
  $("close").hidden = on;
  $("cover-note").hidden = !on;
}

function render(v: InterceptView) {
  view = v;
  stopCountdown();
  $("title").textContent = v.accessDenied
    ? `無法關閉「${v.serviceName}」`
    : `已關閉「${v.serviceName}」`;
  $("reason").textContent = reasonText(v);
  $("denied").hidden = !v.accessDenied;

  const now = new Date();
  const today = v.openHours ? (v.dayOff ? v.openHours.weekend : v.openHours.weekday) : null;
  const facts: [string, string][] = [["現在", clock(now)]];
  if (today) facts.push([v.dayOff ? "假日開放時段" : "平日開放時段", describeDay(today)]);
  if (v.hours) {
    facts.push(["下次開放", v.nextOpenMs === null ? "目前的設定沒有開放時段" : when(v.nextOpenMs)]);
  }
  facts.push(["今天完成的專注", `${v.roundsToday} 輪`]);
  const dl = document.querySelector<HTMLDListElement>(".facts")!;
  dl.replaceChildren(
    ...facts.flatMap(([k, val]) => {
      const dt = document.createElement("dt");
      dt.textContent = k;
      const dd = document.createElement("dd");
      dd.textContent = val;
      return [dt, dd];
    }),
  );

  $("start-focus").hidden = !(v.canStartFocus && !v.focus);
  // An unlock lifts only the open-hours rule, so it is not offered while
  // a focus round also blocks the program.
  $("unlock-start").hidden = !(v.hours && !v.focus && v.serviceId !== null);
  setCover(v.covering);
  $("early-start").hidden = !(v.focus && v.inFocus);
  $("early").hidden = true;
  $("unlock").hidden = true;
  $("done").hidden = true;
  $("view").hidden = false;
}

function tick() {
  const left = Math.max(0, deadline - Date.now());
  const s = Math.ceil(left / 1000);
  $("unlock-wait").textContent =
    left > 0
      ? `請等 ${s >= 60 ? `${Math.floor(s / 60)}:${pad(s % 60)}` : `${s} 秒`}後再繼續。`
      : "可以繼續了。";
  const needsReason = view?.unlockLevel === "strict";
  const reasonOk = !needsReason || $<HTMLTextAreaElement>("unlock-reason").value.trim() !== "";
  const why = left > 0 ? "請等倒數結束後再繼續。" : !reasonOk ? "請先填寫解鎖理由。" : null;
  setBlocked($("unlock-go"), why, (r) => ($("unlock-error").textContent = r));
  if (!why) $("unlock-error").textContent = "";
  if (left <= 0) stopCountdown();
}

function startCountdown(ms: number) {
  stopCountdown();
  deadline = Date.now() + ms;
  tick();
  countdown = window.setInterval(tick, 250);
}

async function beginUnlock() {
  if (!view?.serviceId) return;
  const ticket = await invoke<UnlockTicket>("unlock_begin", { serviceId: view.serviceId });
  view.unlockLevel = ticket.level;
  $("unlock-start").hidden = true;
  $("unlock").hidden = false;
  $("unlock-error").textContent = "";
  $("unlock-reason-label").hidden = ticket.level !== "strict";
  $<HTMLTextAreaElement>("unlock-reason").value = "";
  startCountdown(ticket.waitMs);
}

async function finishUnlock() {
  if (!view?.serviceId) return;
  const reason = $<HTMLTextAreaElement>("unlock-reason").value;
  try {
    const until = await invoke<number>("unlock_finish", { serviceId: view.serviceId, reason });
    stopCountdown();
    $("unlock").hidden = true;
    $("start-focus").hidden = true;
    const done = $("done");
    done.textContent = view.accessDenied
      ? `已解鎖到${when(until)}。`
      : `已解鎖到${when(until)}，請重新開啟程式。`;
    done.hidden = false;
  } catch (e) {
    const f = e as UnlockFailure;
    const err = $("unlock-error");
    if (f.type === "tooSoon") {
      err.textContent = "請等倒數結束後再解鎖。";
      startCountdown(f.remainingMs);
    } else if (f.type === "reasonRequired") {
      err.textContent = "請填寫解鎖理由。";
    } else if (f.type === "notStarted") {
      err.textContent = "這次解鎖已失效，請再按一次「仍要開啟」。";
      $("unlock").hidden = true;
      $("unlock-start").hidden = false;
    } else {
      err.textContent = "解鎖失敗，請稍後再試。";
    }
  }
}

async function refresh() {
  const v = await invoke<InterceptView | null>("intercept_current");
  if (v) render(v);
}

$("close").addEventListener("click", () => {
  stopCountdown();
  void invoke("intercept_hide");
});
$("start-focus").addEventListener("click", async () => {
  await invoke("timer_start").catch(() => undefined);
  stopCountdown();
  void invoke("intercept_hide");
});
$("unlock-start").addEventListener("click", () => void beginUnlock());
$("early-start").addEventListener("click", beginEarlyEnd);
$("unlock-go").addEventListener("click", () => void finishUnlock());
$("unlock-reason").addEventListener("input", tick);

void listen("intercept:show", () => void refresh());
void listen<boolean>("intercept:cover", (e) => setCover(e.payload));
void refresh();
