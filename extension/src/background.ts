// Study Assistant extension service worker: site blocking (SPEC F4).
//
// The desktop app decides everything. This worker connects to it through
// Native Messaging, asks for the rules every 2 seconds, and applies them as
// declarativeNetRequest redirects to blocked.html. When the app is not
// running or the user has not agreed, nothing is blocked.
//
// It never reads page content. It only looks up tabs whose address is on a
// blocked domain, to send them to blocked.html when a block starts.

import { type SiteRule, blockedPath, ruleFor, tabPatterns, toDnr } from "./rules.js";

export const NATIVE_HOST = "dev.shi9870.studyassistant";
const PROTOCOL = 1;
const POLL_MS = 2_000;
const RETRY_MS = 15_000;

type Response =
  | { type: "hello"; protocol: number }
  | { type: "rules"; rules: SiteRule[] }
  | { type: "unchanged" }
  | { type: "disabled" }
  | { type: "error"; message: string };

let port: chrome.runtime.Port | null = null;
let poll: ReturnType<typeof setTimeout> | undefined;

let applied: string | null = null;

async function apply(rules: SiteRule[]) {
  const key = JSON.stringify(rules);
  if (key === applied) return;
  applied = key;
  const old = await chrome.declarativeNetRequest.getDynamicRules();
  await chrome.declarativeNetRequest.updateDynamicRules({
    removeRuleIds: old.map((r) => r.id),
    addRules: toDnr(rules),
  });
  if (rules.length) await sendAwayOpenTabs(rules);
}

/** Tabs already open on a site that just became blocked go to blocked.html. */
async function sendAwayOpenTabs(rules: SiteRule[]) {
  const tabs = await chrome.tabs.query({ url: tabPatterns(rules) });
  for (const tab of tabs) {
    if (tab.id === undefined || !tab.url) continue;
    let host: string;
    try {
      host = new URL(tab.url).hostname;
    } catch {
      continue;
    }
    const rule = ruleFor(rules, host);
    if (rule) await chrome.tabs.update(tab.id, { url: chrome.runtime.getURL(blockedPath(rule)) });
  }
}

function ask() {
  port?.postMessage({ type: "rules" });
}

function onMessage(msg: Response) {
  switch (msg.type) {
    case "rules":
      void apply(msg.rules);
      break;
    case "disabled":
      void apply([]);
      break;
    case "error":
      console.warn("Study Assistant:", msg.message);
      break;
  }
  clearTimeout(poll);
  poll = setTimeout(ask, POLL_MS);
}

function connect() {
  if (port) return;
  try {
    port = chrome.runtime.connectNative(NATIVE_HOST);
  } catch {
    port = null;
    setTimeout(connect, RETRY_MS);
    return;
  }
  port.onMessage.addListener(onMessage);
  port.onDisconnect.addListener(() => {
    // The app quit, is not installed, or consent was withdrawn: block nothing.
    port = null;
    clearTimeout(poll);
    void apply([]);
    setTimeout(connect, RETRY_MS);
  });
  port.postMessage({ type: "hello", protocol: PROTOCOL });
  ask();
}

// A service worker may be stopped while the app is not running; the alarm
// wakes it to try again.
chrome.alarms.create("reconnect", { periodInMinutes: 0.5 });
chrome.alarms.onAlarm.addListener(() => connect());
chrome.runtime.onStartup.addListener(() => connect());
chrome.runtime.onInstalled.addListener(() => connect());
connect();
