// Ending a focus round early: wait out the cooldown, then type the code.
// The cooldown is timed by the backend; this only shows it. Used by the main
// window's 結束 button and by the intercept window.
import { invoke } from "@tauri-apps/api/core";
import { setBlocked } from "./blocked.ts";

type Status = { remainingMs: number; code: string | null };
type EarlyEndError =
  | { type: "notInFocus" | "notStarted" | "wrongCode" }
  | { type: "tooSoon"; remainingMs: number };

const pad = (n: number) => String(n).padStart(2, "0");

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls?: string, text?: string) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
}

/**
 * Renders the flow into `box`. `onDone` runs after the round ended (or turned
 * out to be over already); `onCancel` after the user gave up. Returns a
 * cleanup that stops the countdown without cancelling.
 */
export function mountEarlyEnd(
  box: HTMLElement,
  onDone: (message: string) => void,
  onCancel: () => void,
): () => void {
  const intro = el(
    "p",
    "early-intro",
    "先等 5 分鐘冷靜一下。時間到後會出現一段字串，照著輸入就會結束這一輪，並記為「提前結束」。",
  );
  const wait = el("p", "early-wait");
  const code = el("p", "early-code");
  code.hidden = true;
  const input = el("input", "early-input");
  input.type = "text";
  input.autocomplete = "off";
  input.spellcheck = false;
  input.setAttribute("aria-label", "輸入上面的字串");
  input.hidden = true;
  const error = el("p", "early-error");
  error.setAttribute("role", "alert");
  const end = el("button", "primary", "結束這一輪");
  end.type = "button";
  const sayError = (r: string) => (error.textContent = r);
  setBlocked(end, "冷靜時間還沒到，倒數結束後才能結束這一輪。", sayError);
  const cancel = el("button", "ghost", "取消");
  cancel.type = "button";
  const actions = el("div", "early-actions");
  actions.append(cancel, end);
  box.replaceChildren(intro, wait, code, input, error, actions);

  let timer: number | undefined;
  let deadline = 0;
  const stop = () => {
    if (timer !== undefined) clearInterval(timer);
    timer = undefined;
  };

  const showStatus = (s: Status) => {
    if (s.code === null) {
      deadline = Date.now() + s.remainingMs;
      tick();
      if (timer === undefined) timer = window.setInterval(tick, 250);
      return;
    }
    stop();
    wait.textContent = "請輸入下面的字串：";
    code.textContent = s.code;
    code.hidden = false;
    input.hidden = false;
    setBlocked(end, null, sayError);
    input.focus();
  };

  function tick() {
    const left = Math.max(0, deadline - Date.now());
    const s = Math.ceil(left / 1000);
    wait.textContent = `還要等 ${Math.floor(s / 60)}:${pad(s % 60)}`;
    if (left === 0) {
      stop();
      void invoke<Status | null>("focus_end_status").then((st) => st && showStatus(st));
    }
  }

  const fail = (e: EarlyEndError) => {
    if (e.type === "notInFocus") {
      stop();
      onDone("這一輪已經結束了。");
    } else if (e.type === "wrongCode") {
      error.textContent = "字串不對，請再確認一次。";
      input.select();
    } else if (e.type === "tooSoon") {
      showStatus({ remainingMs: e.remainingMs, code: null });
    } else {
      error.textContent = "請重新開始。";
      void begin();
    }
  };

  async function begin() {
    try {
      showStatus(await invoke<Status>("focus_end_begin"));
    } catch (e) {
      fail(e as EarlyEndError);
    }
  }

  end.addEventListener("click", async () => {
    error.textContent = "";
    try {
      await invoke("focus_end_finish", { code: input.value });
      stop();
      onDone("這一輪已提前結束。");
    } catch (e) {
      fail(e as EarlyEndError);
    }
  });
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") end.click();
  });
  cancel.addEventListener("click", () => {
    stop();
    void invoke("focus_end_cancel");
    onCancel();
  });

  void begin();
  return stop;
}
