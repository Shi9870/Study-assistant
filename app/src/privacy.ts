// Privacy consent, shared by every window. Each privacy-sensitive capability
// is off until the user has read what it does and agreed (SPEC "隱私原則").
// Turning one on always shows its explanation first; turning it off is
// immediate. The explanation lives only here, so every window shows the same
// text: when it changes in substance, bump the version in consent.rs.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Capability = "processMonitor" | "browserExtension";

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
    summary: "程式封鎖需要它。關閉時程式封鎖停用。",
    heading: "程式封鎖需要你的同意",
    paragraphs: [
      "啟用後，本程式會每半秒讀取一次目前執行中的程式清單，用來比對服務庫裡的程式，在受限制的程式啟動當下把它關閉。",
      "會讀取：程式的檔案名稱與位置、數位簽章發行者、Microsoft Store 套件名稱。",
      "不會做的事：不記錄你開過哪些程式、不讀取程式或視窗的內容、不注入或修改其他程式、不連網、不上傳任何資料。",
      "只會記錄：每次攔截與解鎖的時間和服務名稱，存在這台電腦上，用於週統計。",
      "你可以隨時在「設定」的隱私權限關閉它。不同意的話，程式封鎖不會啟用，其他功能照常使用。",
    ],
  },
  browserExtension: {
    label: "Chrome 擴充功能連線",
    summary: "網站封鎖需要它。關閉時擴充功能不封鎖任何網站。",
    heading: "網站封鎖需要你的同意",
    paragraphs: [
      "啟用後，本程式會在 Windows 登錄檔中你自己的帳號底下登記一筆設定，讓 Chrome 的 Study Assistant 擴充功能可以跟本程式連線。不需要系統管理員權限，只有這個擴充功能能連線。",
      "擴充功能每 2 秒向本程式詢問一次目前要封鎖的網域，並把這些網站導到說明頁。封鎖生效時，已開啟且在封鎖範圍內的分頁也會被導到說明頁。",
      "Chrome 要求擴充功能有「讀取和變更網站資料」的權限，才能把網站導到說明頁。擴充功能不讀取網頁內容、不記錄瀏覽紀錄、不連網；它只會找出網址屬於被封鎖網域的分頁。",
      "本程式只把封鎖規則（網域與原因）傳給擴充功能，不接收你的瀏覽資料。",
      "你可以隨時在「設定」的隱私權限關閉它：登記會被移除，擴充功能就不再封鎖。不同意的話，網站封鎖不會啟用，其他功能照常使用。",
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
