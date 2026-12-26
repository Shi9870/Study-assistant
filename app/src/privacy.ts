// Privacy consent, shared by every window. Each privacy-sensitive capability
// is off until the user has read what it does and agreed (SPEC "隱私原則").
// Turning one on always shows its explanation first; turning it off is
// immediate. The explanation lives only here, so every window shows the same
// text: when it changes in substance, bump the version in consent.rs.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Capability =
  "processMonitor" | "browserExtension" | "phoneReminder" | "idleDetection" | "pluginObserve";

type Info = {
  /** Switch label. */
  label: string;
  /** One line under the switch. */
  summary: string;
  /** Explanation dialog. */
  heading: string;
  paragraphs: string[];
};

/** Only capabilities that exist; new ones are added as they are built. */
export const CAPABILITIES: Record<Capability, Info> = {
  processMonitor: {
    label: "讀取執行中的程式清單",
    summary: "關閉後，無法封鎖程式。",
    heading: "程式封鎖需要你的同意",
    paragraphs: [
      "每半秒檢查一次執行中的程式。比對封鎖清單後，會嘗試關閉受限制的程式。",
      "讀取範圍包括程式檔名、位置、數位簽章發行者及 Microsoft Store 套件名稱。",
      "不保存執行中的程式清單，不讀取視窗或程式內容，不注入或修改程式，也不連網或上傳資料。",
      "攔截紀錄只存在本機，包含時間、服務、攔截原因和關閉結果，供週統計使用。",
      "解鎖時間、服務、門檻、有效期限及嚴格模式的解鎖理由只存在本機。",
      "可隨時到「設定 → 隱私權限」關閉。不同意只會停用程式封鎖。",
    ],
  },
  browserExtension: {
    label: "Chrome 擴充功能連線",
    summary: "關閉後，擴充功能不會封鎖網站。",
    heading: "網站封鎖需要你的同意",
    paragraphs: [
      "Study Assistant 會在你的 Windows 帳號下新增登錄設定，只讓指定的 Chrome 擴充功能連線。無需系統管理員權限。",
      "擴充功能每 2 秒向桌面程式查詢封鎖規則。符合的網站會轉到說明頁，包括已開啟的分頁。",
      "Chrome 要求「讀取和變更網站資料」權限才能轉址。擴充功能比對分頁網址，不讀取網頁內容、不記錄瀏覽紀錄，也不連網。",
      "桌面程式提供封鎖網域與原因。說明頁可查詢服務、開放時段、今日專注輪數和解鎖門檻，也能要求開始專注、解鎖或提前結束。",
      "擴充功能將你的操作和解鎖理由傳給桌面程式，不傳送瀏覽紀錄。解鎖時間、服務、門檻、有效期限及嚴格模式的解鎖理由只存在本機。",
      "到「設定 → 隱私權限」關閉後會移除登錄設定，停止封鎖網站。不同意不影響其他功能。",
    ],
  },
  idleDetection: {
    label: "閒置偵測",
    summary: "專注時閒置過久會暫停。離開後再操作鍵盤或滑鼠，會提醒你回來。關閉後不偵測。",
    heading: "閒置偵測需要你的同意",
    paragraphs: [
      "每秒只讀取上次使用鍵盤或滑鼠的時間。不讀取按鍵、輸入的文字或滑鼠位置。",
      "專注時若超過設定時間未操作（預設 5 分鐘），會暫停並補回閒置時間。若剛才仍在讀書，按「剛才也算專注」可恢復原本的倒數。",
      "使用「離開一下」超過 1 分鐘後，操作鍵盤或滑鼠會叫出主視窗。按「我回來了」才會結束離開狀態。",
      "不記錄輸入時間，不連網，也不上傳資料。",
      "可隨時到「設定 → 隱私權限」關閉。不同意只會停用閒置偵測。",
    ],
  },
  phoneReminder: {
    label: "手機提醒（Discord）",
    summary: "離開時間到時，用你的 Discord Bot 傳私訊。關閉後不連網。",
    heading: "手機提醒需要你的同意",
    paragraphs: [
      "離開時間到時，你的 Discord Bot 會傳送固定的私訊並加上 ⏩。訊息不含離開原因或其他個人資料。",
      "按 ⏩ 可延長 5 分鐘，每次離開最多延長 2 次。提醒送出後，每 5 秒向 Discord 查詢這則訊息的 ⏩ 回應，直到你回來、延長時間或滿 2 小時。",
      "只有離開時間到或按「送出測試訊息」時才會連線到 discord.com，不接受外部連入。",
      "Discord 能看到提醒內容與傳送時間。使用者 ID 存在本機設定。Bot 金鑰只存於 Windows 認證管理員，不寫入設定檔或紀錄。",
      "在「設定 → 隱私權限」關閉後，立即停止連線。按「清除金鑰」可從認證管理員移除金鑰。不同意只會停用手機提醒。",
    ],
  },
  pluginObserve: {
    label: "外掛讀取計時狀態",
    summary: "讓桌面小精靈等外掛跟著計時器播放動畫。關閉時外掛讀不到任何資料。",
    heading: "外掛讀取計時狀態需要你的同意",
    paragraphs: [
      "這台電腦上的外掛（如桌面小精靈）可以讀取計時狀態，播放對應動畫。",
      "外掛可讀取目前狀態（閒置、專注、短休息、長休息、暫停、等待開始、離開一下）、總時長和剩餘時間。閒置或等待開始時，總時長是下一輪的專注時間。",
      "外掛也能知道是否因閒置而暫停、離開原因（上廁所、洗澡、吃飯或其他）及離開時間是否已到。",
      "外掛讀不到任務、行事曆、封鎖清單、設定檔或你輸入的文字。外掛不能操作本程式，不能開始或暫停專注、不能解鎖或提前結束。",
      "只限這台電腦上你自己的 Windows 帳號，最多 4 個外掛同時連線。不經過網路，也不接受網路連入。",
      "本程式無法辨識外掛身分。你帳號下的任何程式都能讀取這些狀態。請只執行你信任的外掛。",
      "到「設定 → 隱私權限」關閉後，已連線的外掛會立刻被中斷。不同意時外掛無法讀取，其他功能照常。",
    ],
  },
};

export async function getConsent(capability: Capability): Promise<boolean> {
  try {
    return await invoke<boolean>("consent_get", { capability });
  } catch {
    return false; // an unreadable setting counts as "not agreed"
  }
}

/** Records the choice. Every window is told through "consent:changed". */
export async function setConsent(capability: Capability, agree: boolean): Promise<boolean> {
  try {
    await invoke("consent_set", { capability, agree });
    return true;
  } catch {
    return false;
  }
}

/** Shows the explanation. Resolves true only if the user agreed (and it was saved). */
export function askConsent(capability: Capability): Promise<boolean> {
  const info = CAPABILITIES[capability];
  const dialog = document.createElement("dialog");
  dialog.className = "consent-dialog";
  const h2 = document.createElement("h2");
  h2.textContent = info.heading;
  const text = document.createElement("div");
  text.className = "consent-text";
  for (const p of info.paragraphs) {
    const el = document.createElement("p");
    el.textContent = p;
    text.append(el);
  }
  const no = document.createElement("button");
  no.type = "button";
  no.className = "ghost";
  no.textContent = "不同意";
  const yes = document.createElement("button");
  yes.type = "button";
  yes.className = "primary";
  yes.textContent = "同意並啟用";
  const actions = document.createElement("div");
  actions.className = "dialog-actions";
  actions.append(no, yes);
  dialog.append(h2, text, actions);
  document.body.append(dialog);

  return new Promise((resolve) => {
    let agreed = false;
    yes.addEventListener("click", () => {
      agreed = true;
      dialog.close();
    });
    no.addEventListener("click", () => dialog.close());
    // Closing in any way other than 同意 (including Esc) means no.
    dialog.addEventListener("close", async () => {
      dialog.remove();
      resolve(agreed && (await setConsent(capability, true)));
    });
    dialog.showModal();
  });
}

export function onConsentChanged(cb: () => void) {
  void listen("consent:changed", cb);
}

/** One on/off switch per capability, rendered into `box`. */
export async function renderPrivacySwitches(box: HTMLElement) {
  const rows = await Promise.all(
    (Object.keys(CAPABILITIES) as Capability[]).map(async (cap) => {
      const info = CAPABILITIES[cap];
      const on = await getConsent(cap);
      const row = document.createElement("div");
      row.className = "privacy-row";
      const text = document.createElement("div");
      const label = document.createElement("span");
      label.className = "privacy-label";
      label.textContent = info.label;
      const summary = document.createElement("span");
      summary.className = "hint left";
      summary.textContent = info.summary;
      text.append(label, summary);

      const toggle = document.createElement("input");
      toggle.type = "checkbox";
      toggle.className = "switch";
      toggle.setAttribute("role", "switch");
      toggle.setAttribute("aria-label", info.label);
      toggle.checked = on;
      toggle.addEventListener("change", async () => {
        const want = toggle.checked;
        toggle.checked = !want; // shows the real state until it is saved
        toggle.disabled = true;
        const ok = want ? await askConsent(cap) : await setConsent(cap, false);
        toggle.checked = ok ? want : !want;
        toggle.disabled = false;
      });
      row.append(text, toggle);
      return row;
    }),
  );
  box.replaceChildren(...rows);
}
