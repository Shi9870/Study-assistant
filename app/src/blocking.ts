// The blocking-settings window: edit the service library.
// Everything typed by the user is shown with textContent, never as HTML.
import { invoke } from "@tauri-apps/api/core";
import { type DayRule, renderDay } from "./hours-editor";
import { initPrefs } from "./prefs-ui";

type AppMatcher =
  | { kind: "win32"; exe: string; path: string | null; publisher: string | null }
  | { kind: "store"; packageFamilyName: string; publisher: string };
type OpenHours = { weekday: DayRule; weekend: DayRule };
/** Programs only, domains only, or both. */
type Kind = "app" | "web" | "both";
export type Service = {
  id: number | null;
  name: string;
  templateKey: string | null;
  kind: Kind;
  apps: AppMatcher[];
  domains: string[];
  exceptions: string[];
  hours: OpenHours;
};
type Pending = { from: string; service: Service | null };
type Entry = Service & { pending: Pending | null };
type Outcome = { type: "applied"; service: Service | null } | { type: "scheduled"; from: string };
type PreviewGroup = { domain: string; lines: { host: string; blocked: boolean }[] };
type ServiceError = { type: string; value?: string; reason?: string; domain?: string; exe?: string };
type PickedProgram = { matcher: AppMatcher; requiresAdmin: boolean; protected: boolean };
type StoreApp = { name: string; matcher: AppMatcher };

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const form = () => $<HTMLFormElement>("svc-form").elements as unknown as Record<string, HTMLInputElement>;
const lines = (text: string) => text.split("\n").map((s) => s.trim()).filter(Boolean);

const DOMAIN_REASONS: Record<string, string> = {
  empty: "是空的",
  wildcard: "不需要加 *，填 example.com 就已包含所有子網域",
  ipAddress: "不支援 IP 位址，請填網域",
  missingTld: "缺少頂層網域，例如 .com",
  invalidCharacters: "含有網域不允許的字元",
  tooLong: "太長了",
};

function errorText(err: unknown): string {
  const e = err as ServiceError;
  switch (e?.type) {
    case "invalidName": return "名稱需要 1 到 30 個字";
    case "invalidDomain": return `「${e.value}」${DOMAIN_REASONS[e.reason ?? ""] ?? "不是有效的網域"}`;
    case "blockedAndAllowed": return `${e.domain} 不能同時在封鎖與例外清單裡`;
    case "invalidApp": return `程式「${e.exe}」的辨識資訊不完整`;
    case "protectedApp": return `「${e.exe}」是系統程式或本程式，不能加入`;
    case "invalidHours": return "開放時段的時間不正確";
    case "nameTaken": return "已經有同名的服務";
    case "notFound": return "找不到這個服務，可能已被刪除";
    case "noTemplate": return "這個服務不是內建範本，沒有預設值可以還原";
    case "locked": return "專注中或休息中不能修改服務";
    default: return "儲存失敗，請再試一次";
  }
}

const emptyService = (): Service => ({
  id: null,
  name: "",
  templateKey: null,
  kind: "app",
  apps: [],
  domains: [],
  exceptions: [],
  hours: { weekday: { kind: "unrestricted" }, weekend: { kind: "unrestricted" } },
});

let entries: Entry[] = [];
/** The service being edited; `id: null` for a new one. */
let draft: Service = emptyService();

function current(): Entry | undefined {
  return entries.find((e) => e.id === draft.id);
}

function renderList() {
  $("svc-list").replaceChildren(
    ...entries.map((e) => {
      const li = document.createElement("li");
      const b = document.createElement("button");
      b.type = "button";
      b.setAttribute("aria-current", String(e.id === draft.id));
      const name = document.createElement("span");
      name.textContent = e.name;
      b.append(name);
      if (e.pending) {
        const badge = document.createElement("span");
        badge.className = "svc-badge";
        badge.textContent = e.pending.service ? "明天起修改" : "明天起刪除";
        b.append(badge);
      }
      b.addEventListener("click", () => select(e));
      li.append(b);
      return li;
    }),
  );
}

function appText(a: AppMatcher): [string, string] {
  if (a.kind === "store") return ["Microsoft Store 版", `${a.packageFamilyName}`];
  const where = a.path ?? "任何資料夾";
  const signer = a.publisher ? `簽章：${a.publisher}` : "沒有簽章，以完整路徑辨識";
  return [a.exe, `${signer}；位置：${where}`];
}

function sameApp(a: AppMatcher, b: AppMatcher): boolean {
  if (a.kind === "store" && b.kind === "store") return a.packageFamilyName === b.packageFamilyName;
  if (a.kind === "win32" && b.kind === "win32") {
    return (
      a.exe.toLowerCase() === b.exe.toLowerCase() &&
      (a.path ?? "").toLowerCase() === (b.path ?? "").toLowerCase() &&
      a.publisher === b.publisher
    );
  }
  return false;
}

/** Adds a program to the draft; false if it is already listed. */
function addApp(m: AppMatcher): boolean {
  if (draft.apps.some((a) => sameApp(a, m))) {
    $("svc-apps-msg").textContent = "這個程式已經在清單中。";
    return false;
  }
  draft.apps.push(m);
  renderApps();
  applyKind();
  return true;
}

async function pickExe() {
  const msg = $("svc-apps-msg");
  msg.textContent = "";
  try {
    const picked = await invoke<PickedProgram | null>("pick_program");
    if (!picked || picked.matcher.kind !== "win32") return;
    const exe = picked.matcher.exe;
    if (picked.protected) {
      msg.textContent = `「${exe}」是系統程式或本程式，不能加入。`;
      return;
    }
    if (!addApp(picked.matcher)) return;
    const unsigned = picked.matcher.publisher
      ? ""
      : "它沒有數位簽章，只能用完整路徑辨識，程式更新後若換了位置需要重新加入。";
    const admin = picked.requiresAdmin
      ? `「${exe}」需要系統管理員權限，本程式無法直接關閉它，只能用全螢幕提示攔截；建議同時加入它的啟動器。`
      : "";
    msg.textContent = `${admin}${unsigned}` || `已加入「${exe}」，記得按儲存。`;
  } catch {
    msg.textContent = "無法讀取這個程式。";
  }
}

let storeApps: StoreApp[] | null = null;

function renderStoreList() {
  const q = $<HTMLInputElement>("store-filter").value.trim().toLowerCase();
  const shown = (storeApps ?? []).filter((a) => a.name.toLowerCase().includes(q));
  $("store-msg").textContent = storeApps && !shown.length ? "找不到符合的程式。" : "";
  $("store-list").replaceChildren(
    ...shown.map((a) => {
      const li = document.createElement("li");
      const b = document.createElement("button");
      b.type = "button";
      const detail = document.createElement("span");
      detail.className = "detail";
      detail.textContent = a.matcher.kind === "store" ? a.matcher.packageFamilyName : "";
      b.append(document.createTextNode(a.name), detail); // names come from installed packages
      b.addEventListener("click", () => {
        $<HTMLDialogElement>("store-dialog").close();
        if (addApp(a.matcher)) $("svc-apps-msg").textContent = `已加入「${a.name}」，記得按儲存。`;
      });
      li.append(b);
      return li;
    }),
  );
}

async function pickStore() {
  $("svc-apps-msg").textContent = "";
  const dialog = $<HTMLDialogElement>("store-dialog");
  $<HTMLInputElement>("store-filter").value = "";
  dialog.showModal();
  if (!storeApps) {
    $("store-msg").textContent = "讀取已安裝的程式…";
    try {
      storeApps = await invoke<StoreApp[]>("store_apps_list");
    } catch {
      $("store-msg").textContent = "無法讀取已安裝的 Microsoft Store 程式。";
      return;
    }
  }
  renderStoreList();
}

function renderApps() {
  $("svc-apps").replaceChildren(
    ...draft.apps.map((a, i) => {
      const li = document.createElement("li");
      const text = document.createElement("span");
      const [title, detail] = appText(a);
      const small = document.createElement("span");
      small.className = "detail";
      small.textContent = detail;
      text.append(document.createTextNode(title), small);
      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "ghost small";
      remove.textContent = "移除";
      remove.addEventListener("click", () => {
        draft.apps = draft.apps.filter((_, j) => j !== i);
        renderApps();
      });
      li.append(text, remove);
      return li;
    }),
  );
  $("svc-apps-empty").hidden = draft.apps.length > 0;
}

function renderPending() {
  const p = current()?.pending;
  $("svc-pending").hidden = !p;
  if (p) {
    $("svc-pending-text").textContent = p.service
      ? `下面顯示的是放寬後的版本，${p.from} 起生效；在那之前照原本的設定。`
      : `這個服務將在 ${p.from} 起刪除；在那之前照原本的設定。`;
  }
}

async function updatePreview() {
  const f = form();
  const msg = $("svc-preview-msg");
  const box = $("svc-preview");
  try {
    const groups = await invoke<PreviewGroup[]>("service_preview", {
      domains: lines(f.domains.value),
      exceptions: lines(f.exceptions.value),
    });
    msg.textContent = groups.length ? "" : "沒有封鎖的網域。";
    box.replaceChildren(
      ...groups.map((g) => {
        const ul = document.createElement("ul");
        for (const l of g.lines) {
          const li = document.createElement("li");
          const host = document.createElement("span");
          host.className = "host";
          host.textContent = l.host;
          const verdict = document.createElement("span");
          verdict.className = l.blocked ? "blocked" : "open";
          verdict.textContent = l.blocked ? "會擋" : "不擋";
          li.append(host, verdict);
          ul.append(li);
        }
        return ul;
      }),
    );
  } catch (err) {
    msg.textContent = errorText(err);
    box.replaceChildren();
  }
}

function fill(s: Service) {
  draft = structuredClone(s);
  const f = form();
  f.name.value = s.name;
  kindInput().value = s.kind;
  f.domains.value = s.domains.join("\n");
  f.exceptions.value = s.exceptions.join("\n");
  applyKind();
  $<HTMLButtonElement>("svc-delete").hidden = s.id === null;
  $<HTMLButtonElement>("svc-restore").hidden = s.templateKey === null;
  $("svc-msg").textContent = "";
  $("svc-apps-msg").textContent = "";
  renderList();
  renderApps();
  renderHours();
  renderPending();
  void updatePreview();
}

function renderHours() {
  renderDay($("hours-weekday"), "平日（週一到週五）", () => draft.hours.weekday, (r) => {
    draft.hours.weekday = r;
  });
  renderDay($("hours-weekend"), "假日（週六、週日）", () => draft.hours.weekend, (r) => {
    draft.hours.weekend = r;
  });
}

/** Shows the pending version if there is one, so editing continues from it. */
function select(e: Entry) {
  const { pending, ...service } = e;
  fill(pending?.service ?? service);
}

function kindInput(): RadioNodeList {
  return $<HTMLFormElement>("svc-form").elements.namedItem("kind") as RadioNodeList;
}

/** Shows only the lists the kind uses, and warns before hidden lists are dropped. */
function applyKind() {
  const kind = kindInput().value as Kind;
  $("svc-apps-section").hidden = kind === "web";
  $("svc-web-section").hidden = kind === "app";
  const lost: string[] = [];
  if (kind === "web" && draft.apps.length) lost.push("程式");
  const f = form();
  if (kind === "app" && lines(f.domains.value + "\n" + f.exceptions.value).length) lost.push("網域");
  const warn = $("svc-kind-warn");
  warn.hidden = lost.length === 0;
  warn.textContent = `儲存後會移除這個服務的${lost.join("和")}。`;
}

function readForm(): Service {
  const f = form();
  return {
    ...draft,
    name: f.name.value,
    kind: kindInput().value as Kind,
    domains: lines(f.domains.value),
    exceptions: lines(f.exceptions.value),
  };
}

async function reload(selectId: number | null) {
  entries = await invoke<Entry[]>("services_list");
  const e = entries.find((x) => x.id === selectId) ?? entries[0];
  if (e) select(e);
  else fill(emptyService());
}

function report(out: Outcome, what: string) {
  $("svc-msg").textContent =
    out.type === "scheduled" ? `這是放寬的修改，${out.from} 起生效。` : `已${what}。`;
}

// ---- consent to read the running-program list (default: not given) ----

const CAPABILITY = { capability: "processMonitor" };

async function renderConsent() {
  let on = false;
  try {
    on = await invoke<boolean>("consent_get", CAPABILITY);
  } catch {
    // Treat an unreadable setting as "not agreed".
  }
  $("consent-bar").dataset.on = String(on);
  $("consent-state").textContent = on
    ? "程式封鎖：已同意讀取執行中的程式清單。"
    : "程式封鎖：尚未同意讀取執行中的程式清單，目前停用。";
  $("consent-open").textContent = on ? "停用" : "了解並啟用…";
  return on;
}

async function setConsent(agree: boolean) {
  try {
    await invoke("consent_set", { ...CAPABILITY, agree });
  } catch {
    $("svc-msg").textContent = "無法儲存設定，請再試一次。";
  }
  await renderConsent();
}

function initConsent() {
  const dialog = $<HTMLDialogElement>("consent-dialog");
  $("consent-open").addEventListener("click", async () => {
    if ($("consent-bar").dataset.on === "true") await setConsent(false);
    else dialog.showModal();
  });
  $("consent-yes").addEventListener("click", async () => {
    dialog.close();
    await setConsent(true);
  });
  $("consent-no").addEventListener("click", async () => {
    dialog.close();
    await setConsent(false);
  });
  void renderConsent();
}

async function init() {
  initConsent();
  initPrefs();
  await reload(null);

  let typing: number | undefined;
  for (const name of ["domains", "exceptions"]) {
    form()[name].addEventListener("input", () => {
      clearTimeout(typing);
      typing = window.setTimeout(updatePreview, 300);
    });
  }

  for (const radio of kindInput()) radio.addEventListener("change", applyKind);
  $("svc-add-exe").addEventListener("click", pickExe);
  $("svc-add-store").addEventListener("click", pickStore);
  $("store-filter").addEventListener("input", renderStoreList);
  $("store-cancel").addEventListener("click", () => $<HTMLDialogElement>("store-dialog").close());

  $("svc-new").addEventListener("click", () => {
    fill(emptyService());
    form().name.focus();
  });

  $<HTMLFormElement>("svc-form").addEventListener("submit", async (ev) => {
    ev.preventDefault();
    try {
      const out = await invoke<Outcome>("service_save", { service: readForm() });
      const id = out.type === "applied" ? (out.service?.id ?? null) : draft.id;
      await reload(id);
      report(out, "儲存");
    } catch (err) {
      $("svc-msg").textContent = errorText(err);
    }
  });

  // Two-step delete: the first click arms the button, the second deletes.
  const del = $<HTMLButtonElement>("svc-delete");
  del.addEventListener("click", async () => {
    if (!del.dataset.armed) {
      del.dataset.armed = "1";
      del.textContent = "再按一次確認刪除";
      return;
    }
    del.dataset.armed = "";
    del.textContent = "刪除";
    try {
      const id = draft.id;
      const out = await invoke<Outcome>("service_delete", { id });
      await reload(out.type === "scheduled" ? id : null);
      report(out, "刪除");
    } catch (err) {
      $("svc-msg").textContent = errorText(err);
    }
  });
  $<HTMLFormElement>("svc-form").addEventListener("input", () => {
    del.dataset.armed = "";
    del.textContent = "刪除";
  });

  $("svc-restore").addEventListener("click", async () => {
    try {
      const out = await invoke<Outcome>("service_restore", { id: draft.id });
      await reload(draft.id);
      report(out, "還原預設");
    } catch (err) {
      $("svc-msg").textContent = errorText(err);
    }
  });

  $("svc-pending-cancel").addEventListener("click", async () => {
    try {
      await invoke("service_cancel_pending", { id: draft.id });
      await reload(draft.id);
      $("svc-msg").textContent = "已取消，維持原本的設定。";
    } catch (err) {
      $("svc-msg").textContent = errorText(err);
    }
  });
}

void init();
