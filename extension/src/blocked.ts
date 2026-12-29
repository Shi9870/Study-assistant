// The page blocked sites are sent to. It asks the app (through the service
// worker) why, and offers the same ways forward as the app's intercept
// window. Every wait is timed by the app; the countdowns here only show it.
// Everything is shown with textContent.
import { type DayRule, clock, describeDay, reasonText, remaining, when } from "./format.js";
import { originalUrl } from "./rules.js";

type UnlockLevel = "lenient" | "standard" | "strict";
type Info = {
  type: "info";
  serviceName: string | null;
  focus: boolean;
  hours: boolean;
  openHours: { weekday: DayRule; weekend: DayRule } | null;
  nextOpenMs: number | null;
  roundsToday: number;
  unlockLevel: UnlockLevel;
  canStartFocus: boolean;
  inFocus: boolean;
  /** Today follows the 假日 open hours. Missing from an older app. */
  dayOff?: boolean;
};
type Status = { remainingMs: number; code: string | null };
type Answer =
  | Info
  | { type: "ok" | "offline" | "disabled" }
  | { type: "error"; message: string }
  | { type: "unlockTicket"; level: UnlockLevel; waitMs: number }
  | { type: "unlocked"; untilMs: number }
  | { type: "unlockFailed"; failure: { type: string; remainingMs?: number } }
  | { type: "focusEnd"; status: Status | null }
  | { type: "focusEndFailed"; failure: { type: string; remainingMs?: number } };

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const ask = (req: object) => chrome.runtime.sendMessage(req) as Promise<Answer>;

const q = new URLSearchParams(location.search);
const serviceId = q.has("s") ? Number(q.get("s")) : null;
const original = originalUrl(location.hash);
$("domain").textContent = q.get("d") ?? "";

/** A panel is open: leave the buttons alone until it closes. */
let busy = false;

// ---- countdowns (display only) ----

function countdown(el: HTMLElement, ms: number, done: () => void): () => void {
  const deadline = Date.now() + ms;
  const tick = () => {
    const left = deadline - Date.now();
    if (left <= 0) {
      clearInterval(timer);
      done();
    } else {
      el.textContent = `請等 ${remaining(left)}後再繼續。`;
    }
  };
  const timer = setInterval(tick, 250);
  tick();
  return () => clearInterval(timer);
}

// ---- the page ----

function render(a: Answer) {
  const offline = a.type !== "info";
  $("offline").hidden = !offline;
  if (offline) {
    $("reason").textContent = "";
    for (const id of ["facts", "start-focus", "unlock-start", "early-start"]) $(id).hidden = true;
    $("go-back").hidden = !original;
    return;
  }
  const blocked = a.focus || a.hours;
  $("title").textContent = blocked
    ? `${a.serviceName ? `「${a.serviceName}」` : "這個網站"}現在不能開啟`
    : "現在可以開啟了";
  $("reason").textContent = blocked ? reasonText(a.focus, a.hours) : "";

  const now = new Date();
  const dayOff = a.dayOff ?? (now.getDay() === 0 || now.getDay() === 6);
  const today = a.openHours ? (dayOff ? a.openHours.weekend : a.openHours.weekday) : null;
  const facts: [string, string][] = [["現在", clock(now)]];
  if (today) facts.push([dayOff ? "假日開放時段" : "平日開放時段", describeDay(today)]);
  if (a.hours)
    facts.push(["下次開放", a.nextOpenMs === null ? "目前的設定沒有開放時段" : when(a.nextOpenMs)]);
  facts.push(["今天完成的專注", `${a.roundsToday} 輪`]);
  $("facts").replaceChildren(
    ...facts.flatMap(([k, v]) => {
      const dt = document.createElement("dt");
      dt.textContent = k;
      const dd = document.createElement("dd");
      dd.textContent = v;
      return [dt, dd];
    }),
  );
  $("facts").hidden = false;

  if (busy) return;
  $("go-back").hidden = blocked || !original;
  $("start-focus").hidden = !(blocked && a.canStartFocus && !a.focus);
  // An unlock lifts only the open-hours rule: not offered while focus also blocks.
  $("unlock-start").hidden = !(a.hours && !a.focus && serviceId !== null);
  $("early-start").hidden = !(a.focus && a.inFocus);
}

async function load() {
  render(await ask({ type: "info", serviceId }));
}

function hideActions() {
  for (const id of ["go-back", "start-focus", "unlock-start", "early-start"]) $(id).hidden = true;
}

/** After an unlock or an early end: apply the new rules, then go back if allowed. */
async function afterChange(message: string) {
  await ask({ type: "refresh" });
  busy = false;
  const a = await ask({ type: "info", serviceId });
  render(a);
  const done = $("done");
  done.hidden = false;
  if (a.type === "info" && !a.focus && !a.hours && original) {
    done.textContent = `${message}正在回到原本的頁面…`;
    location.replace(original);
  } else {
    done.textContent = message;
  }
}

// ---- 仍要開啟 ----

let stopUnlock = () => {};

async function beginUnlock() {
  if (serviceId === null) return;
  const t = await ask({ type: "unlockBegin", serviceId });
  if (t.type !== "unlockTicket") return render(t);
  busy = true;
  hideActions();
  $("unlock").hidden = false;
  $("unlock-error").textContent = "";
  $("unlock-reason-label").hidden = t.level !== "strict";
  $<HTMLTextAreaElement>("unlock-reason").value = "";
  const go = $<HTMLButtonElement>("unlock-go");
  const ready = () => {
    $("unlock-wait").textContent = "可以繼續了。";
    go.disabled = t.level === "strict" && !$<HTMLTextAreaElement>("unlock-reason").value.trim();
  };
  go.disabled = true;
  stopUnlock = countdown($("unlock-wait"), t.waitMs, ready);
  $("unlock-reason").oninput = () => {
    if ($("unlock-wait").textContent === "可以繼續了。") ready();
  };
}

async function finishUnlock() {
  if (serviceId === null) return;
  const reason = $<HTMLTextAreaElement>("unlock-reason").value;
  const a = await ask({ type: "unlockFinish", serviceId, reason });
  const err = $("unlock-error");
  if (a.type === "unlocked") {
    stopUnlock();
    $("unlock").hidden = true;
    await afterChange(`已解鎖到${when(a.untilMs)}。`);
  } else if (a.type === "unlockFailed" && a.failure.type === "tooSoon") {
    err.textContent = "請等倒數結束後再解鎖。";
    $<HTMLButtonElement>("unlock-go").disabled = true;
    stopUnlock = countdown($("unlock-wait"), a.failure.remainingMs ?? 0, () => {
      $("unlock-wait").textContent = "可以繼續了。";
      $<HTMLButtonElement>("unlock-go").disabled = false;
    });
  } else if (a.type === "unlockFailed" && a.failure.type === "reasonRequired") {
    err.textContent = "請填寫解鎖理由。";
  } else if (a.type === "unlockFailed" && a.failure.type === "notStarted") {
    err.textContent = "這次解鎖已失效，請再按一次「仍要開啟」。";
  } else {
    err.textContent = "解鎖失敗，請稍後再試。";
  }
}

function cancelUnlock() {
  stopUnlock();
  $("unlock").hidden = true;
  busy = false;
  void load();
}

// ---- 提前結束這一輪 ----

let stopEarly = () => {};

function showEarly(s: Status) {
  const go = $<HTMLButtonElement>("early-go");
  if (s.code === null) {
    go.disabled = true;
    stopEarly = countdown($("early-wait"), s.remainingMs, async () => {
      const a = await ask({ type: "focusEndStatus" });
      if (a.type === "focusEnd" && a.status) showEarly(a.status);
    });
    return;
  }
  $("early-wait").textContent = "請輸入下方代碼。";
  $("early-code").textContent = s.code;
  $("early-code").hidden = false;
  $("early-input").hidden = false;
  go.disabled = false;
  $("early-input").focus();
}

async function beginEarly() {
  const a = await ask({ type: "focusEndBegin" });
  if (a.type === "focusEndFailed") return void load(); // the round is over already
  if (a.type !== "focusEnd" || !a.status) return render(a);
  busy = true;
  hideActions();
  $("early").hidden = false;
  $("early-error").textContent = "";
  $("early-code").hidden = true;
  $<HTMLInputElement>("early-input").value = "";
  $("early-input").hidden = true;
  showEarly(a.status);
}

async function finishEarly() {
  const code = $<HTMLInputElement>("early-input").value;
  const a = await ask({ type: "focusEndFinish", code });
  const err = $("early-error");
  if (a.type === "ok") {
    stopEarly();
    $("early").hidden = true;
    await afterChange("這一輪已提前結束。");
  } else if (a.type === "focusEndFailed" && a.failure.type === "wrongCode") {
    err.textContent = "代碼不符，請核對後重新輸入。";
    $<HTMLInputElement>("early-input").select();
  } else if (a.type === "focusEndFailed" && a.failure.type === "notInFocus") {
    stopEarly();
    $("early").hidden = true;
    await afterChange("這一輪已經結束了。");
  } else {
    err.textContent = "請按「取消」，再按「提前結束這一輪」重試。";
  }
}

function cancelEarly() {
  stopEarly();
  void ask({ type: "focusEndCancel" });
  $("early").hidden = true;
  busy = false;
  void load();
}

// ---- wiring ----

// Chrome sends only whole tabs here (the rules match main frames). Inside
// another page's frame, that page could hide this one and trick a click on
// its buttons, so a framed copy only explains and never asks the app.
if (window.top !== window) {
  $("reason").textContent = "這個頁面不能嵌在其他網站裡使用。";
  for (const el of document.querySelectorAll<HTMLElement>("main > *")) {
    el.hidden = el.id !== "title" && el.id !== "reason";
  }
} else {
  $("go-back").addEventListener("click", () => original && location.replace(original));
  $("start-focus").addEventListener("click", async () => {
    await ask({ type: "startFocus" });
    void load();
  });
  $("unlock-start").addEventListener("click", () => void beginUnlock());
  $("unlock-go").addEventListener("click", () => void finishUnlock());
  $("unlock-cancel").addEventListener("click", cancelUnlock);
  $("early-start").addEventListener("click", () => void beginEarly());
  $("early-go").addEventListener("click", () => void finishEarly());
  $("early-cancel").addEventListener("click", cancelEarly);
  $("early-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter") $("early-go").click();
  });

  void load();
  // Stay current: a round may end, or the open hours begin, while this is open.
  setInterval(() => void load(), 5_000);
}
