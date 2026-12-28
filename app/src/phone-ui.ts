// Phone reminder settings (Discord bot) in the main window's settings.
// The bot token goes straight to Windows Credential Manager through the
// backend; the UI never gets it back, only whether one is stored.
import { invoke } from "@tauri-apps/api/core";
import { setBlocked } from "./blocked.ts";
import { twoStep } from "./two-step.ts";

export type Failure =
  | { type: "network" | "badToken" | "badUser" | "cannotDm" }
  | { type: "rateLimited"; retryMs: number }
  | { type: "other"; status: number; code: number | null };

export type PhoneError =
  | { type: "notAgreed" | "noToken" | "noUser" | "invalidToken" | "invalidUser" | "storage" }
  | { type: "discord"; failure: Failure };

type Status = {
  consent: boolean;
  hasToken: boolean;
  userId: string | null;
  lastFailure: Failure | null;
};

export function failureText(f: Failure): string {
  switch (f.type) {
    case "network":
      return "連不上 Discord，請確認網路。";
    case "badToken":
      return "Bot 金鑰不對，請重新複製並儲存。";
    case "badUser":
      return "找不到這個使用者 ID，請確認貼的是你自己的 ID。";
    case "cannotDm":
      return "Bot 無法私訊你。請確認你和 Bot 在同一個伺服器，且已允許成員私訊。";
    case "rateLimited":
      return `Discord 要求稍後再試（約 ${Math.ceil(f.retryMs / 1000)} 秒）。`;
    case "other":
      return `Discord 回傳錯誤（${f.status}${f.code != null ? `，代碼 ${f.code}` : ""}）。`;
  }
}

export function phoneErrorText(e: unknown): string {
  const err = e as PhoneError | null;
  switch (err?.type) {
    case "notAgreed":
      return "請先在「隱私權限」開啟「手機提醒（Discord）」。";
    case "noToken":
      return "還沒有儲存 Bot 金鑰。";
    case "noUser":
      return "還沒有儲存你的使用者 ID。";
    case "invalidToken":
      return "請移除金鑰中的空白或換行。";
    case "invalidUser":
      return "使用者 ID 請填 17 到 20 位數字。";
    case "storage":
      return "無法讀寫設定或認證管理員，請再試一次。";
    case "discord":
      return failureText(err.failure);
    default:
      return "發生錯誤，請再試一次。";
  }
}

/** The line under the heading. */
export function statusText(s: Status): string {
  if (!s.consent) return "未啟用。請先在「隱私權限」開啟「手機提醒（Discord）」。";
  const missing = [!s.hasToken && "Bot 金鑰", !s.userId && "使用者 ID"].filter(Boolean);
  if (missing.length) return `還差：${missing.join("、")}。`;
  if (s.lastFailure) return `上次提醒沒有送出：${failureText(s.lastFailure)}`;
  return "已設定。離開時間到時會收到 Discord 私訊。";
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/** Fills the section from the backend's current state. */
export async function refreshPhone() {
  let s: Status;
  try {
    s = await invoke<Status>("phone_status");
  } catch {
    $("phone-state").textContent = "無法讀取手機提醒的設定。";
    return;
  }
  $("phone-state").textContent = statusText(s);
  $<HTMLFieldSetElement>("phone-fields").disabled = !s.consent;
  $("phone-token-state").textContent = s.hasToken
    ? "金鑰已存在 Windows 認證管理員。"
    : "尚未儲存金鑰。";
  setBlocked(
    $("phone-token-clear"),
    s.hasToken ? null : "尚未儲存金鑰",
    (r) => ($("phone-msg").textContent = r),
  );
  $<HTMLInputElement>("phone-user").value = s.userId ?? "";
}

async function run(command: string, args: Record<string, unknown>, done: string) {
  $("phone-msg").textContent = "";
  try {
    await invoke(command, args);
    $("phone-msg").textContent = done;
  } catch (e) {
    $("phone-msg").textContent = phoneErrorText(e);
  }
  await refreshPhone();
}

/** Wires the buttons once. Enter in a field saves that field, not the timer settings. */
export function mountPhone() {
  const token = $<HTMLInputElement>("phone-token");
  const saveToken = async () => {
    await run("phone_set_token", { token: token.value }, "金鑰已存到 Windows 認證管理員。");
    token.value = "";
  };
  const saveUser = () =>
    run("phone_set_user", { userId: $<HTMLInputElement>("phone-user").value }, "已儲存。");
  $("phone-token-save").addEventListener("click", () => void saveToken());
  $("phone-user-save").addEventListener("click", () => void saveUser());
  // Clearing the key stops phone reminders until it is entered again.
  twoStep(
    $<HTMLButtonElement>("phone-token-clear"),
    { idle: "清除金鑰", armed: "再按一次確認清除" },
    () => run("phone_clear_token", {}, "金鑰已從認證管理員移除。"),
  );
  $("phone-test").addEventListener("click", async () => {
    const b = $<HTMLButtonElement>("phone-test");
    b.disabled = true;
    $("phone-msg").textContent = "送出中…";
    await run("phone_test", {}, "已送出測試訊息，請查看手機。");
    b.disabled = false;
  });
  for (const [input, save] of [
    [token, saveToken],
    [$<HTMLInputElement>("phone-user"), saveUser],
  ] as const) {
    input.addEventListener("keydown", (e) => {
      if (e.key !== "Enter") return;
      e.preventDefault();
      void save();
    });
  }
}
