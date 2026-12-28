// 幫我排 in the calendar window: shows the app's proposal grouped by day,
// with why each block is where it is, and lets the user accept some of it
// or none. The window sends only which blocks to accept; the app keeps the
// proposal and checks it again. Closing without accepting rejects it.

import { invoke } from "@tauri-apps/api/core";
import {
  type ProposalView,
  type TitleOf,
  blockTime,
  groupByDay,
  proposalErrorText,
  reasonTexts,
  shortfallText,
  titleLookup,
} from "./proposal-model.ts";

export type ProposeDeps = {
  toast: (text: string) => void;
  /** After blocks were accepted. */
  changed: () => void;
};

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "") => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
};

let deps: ProposeDeps;
/** The proposal on screen; null once answered or gone. */
let view: ProposalView | null = null;
let busy = false;

const dialog = () => $<HTMLDialogElement>("propose-dialog");
const boxes = () => [
  ...$("propose-days").querySelectorAll<HTMLInputElement>("input[type=checkbox]"),
];

function updateAccept() {
  const accept = $<HTMLButtonElement>("propose-accept");
  if (!view) {
    accept.textContent = "重新排";
    accept.disabled = busy;
    return;
  }
  const n = boxes().filter((b) => b.checked).length;
  accept.textContent = `接受勾選的（${n}）`;
  accept.disabled = busy || n === 0;
}

function dayList(v: ProposalView, title: TitleOf): HTMLElement[] {
  return groupByDay(v.blocks).map((g) => {
    const section = el("section", "propose-day");
    section.append(el("h3", "", g.label));
    const list = el("ul", "propose-list");
    for (const { index, block } of g.items) {
      const li = el("li");
      const label = el("label", "propose-item");
      const box = el("input");
      box.type = "checkbox";
      box.checked = true;
      box.dataset.index = String(index);
      box.addEventListener("change", updateAccept);
      const body = el("span", "propose-body");
      const head = el("span", "propose-head");
      head.append(
        el("span", "propose-time", blockTime(block)),
        el("span", "propose-title", title(block.taskId)),
        el("span", "propose-rounds", `${block.rounds} 輪`),
      );
      const reasons = el("ul", "propose-reasons");
      reasons.append(...reasonTexts(block, title).map((r) => el("li", "", r)));
      body.append(head, reasons);
      label.append(box, body);
      li.append(label);
      list.append(li);
    }
    section.append(list);
    return section;
  });
}

function render(v: ProposalView) {
  const title = titleLookup(v);
  $("propose-msg").textContent = "";
  $("propose-days").replaceChildren(...dayList(v, title));
  const nothing = !v.blocks.length && !v.shortfalls.length;
  $("propose-empty").hidden = !nothing;
  $("propose-short").hidden = !v.shortfalls.length;
  $("propose-short-list").replaceChildren(
    ...v.shortfalls.map((s) => el("li", "", shortfallText(s, title))),
  );
  $("propose-accept").hidden = !v.blocks.length;
  $("propose-reject").textContent = v.blocks.length ? "全部拒絕" : "關閉";
  updateAccept();
}

async function open() {
  if (busy) return;
  busy = true;
  try {
    view = await invoke<ProposalView>("plan_propose");
  } catch (e) {
    busy = false;
    if (dialog().open) {
      $("propose-msg").textContent = proposalErrorText(e);
      updateAccept();
    } else {
      deps.toast(proposalErrorText(e));
    }
    return;
  }
  busy = false;
  render(view);
  if (!dialog().open) dialog().showModal();
}

/** The proposal can no longer be accepted: keep it on screen, offer a new one. */
function expire(text: string) {
  view = null;
  for (const b of boxes()) b.disabled = true;
  $("propose-msg").textContent = text;
  $("propose-reject").textContent = "關閉";
  $("propose-accept").hidden = false;
  updateAccept();
}

async function accept() {
  if (!view) return void open();
  const chosen = boxes()
    .filter((b) => b.checked)
    .map((b) => Number(b.dataset.index));
  if (!chosen.length) return;
  busy = true;
  updateAccept();
  try {
    const n = await invoke<number>("plan_accept", { chosen });
    view = null;
    dialog().close();
    deps.toast(`已排入 ${n} 個時段`);
    deps.changed();
  } catch (e) {
    const type = (e as { type?: string } | null)?.type;
    const text = proposalErrorText(e);
    // The app dropped the proposal whatever the reason.
    expire(
      type === "stale" || type === "noProposal"
        ? text
        : `${text.replace(/。$/, "")}；這份提案已失效，請重新排一次。`,
    );
  } finally {
    busy = false;
    updateAccept();
  }
}

/** 全部拒絕, 關閉 or Esc: nothing is accepted. */
async function reject() {
  const had = view !== null && view.blocks.length > 0;
  view = null;
  dialog().close();
  await invoke<boolean>("plan_reject").catch(() => false);
  if (had) deps.toast("已全部拒絕，沒有排入任何時段");
}

export function mountPropose(d: ProposeDeps) {
  deps = d;
  $("plan-propose").addEventListener("click", () => void open());
  $("propose-accept").addEventListener("click", () => void accept());
  $("propose-reject").addEventListener("click", () => void reject());
  dialog().addEventListener("cancel", (e) => {
    e.preventDefault();
    if (!busy) void reject();
  });
}
