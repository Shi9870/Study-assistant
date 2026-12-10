// Study Assistant extension service worker: site blocking (SPEC F4).
//
// The desktop app decides everything. This worker connects to it through
// Native Messaging, asks for the rules every 2 seconds, and applies them as
// declarativeNetRequest redirects to blocked.html. When the app is not
// running or the user has not agreed, nothing is blocked.
//
// blocked.html asks through this worker about a service and acts on it
// (start focus, unlock, end the round early). Only this extension's own
// pages may ask, and only those requests are passed on.
//
// It never reads page content. It only looks up tabs whose address is on a
// blocked domain, to send them to blocked.html when a block starts.

import { type SiteRule, blockedUrl, ruleFor, tabPatterns, toDnr } from "./rules.js";

export const NATIVE_HOST = "dev.shi9870.studyassistant";
const PROTOCOL = 1;
const POLL_MS = 2_000;
const RETRY_MS = 15_000;

type Answer = { type: string; [k: string]: unknown };

/** What blocked.html may ask for; everything else is refused. */
const PAGE_REQUESTS = new Set([
  "info",
  "startFocus",
  "unlockBegin",
  "unlockFinish",
  "focusEndBegin",
  "focusEndStatus",
  "focusEndFinish",
  "focusEndCancel",
]);

let port: chrome.runtime.Port | null = null;
let poll: ReturnType<typeof setTimeout> | undefined;
/** Answers arrive in the order of the requests (the relay handles one at a time). */
const waiting: ((a: Answer) => void)[] = [];

function send(req: object): Promise<Answer> {
  return new Promise((resolve) => {
    if (!port) return resolve({ type: "offline" });
    waiting.push(resolve);
    port.postMessage(req);
  });
}

let applied: string | null = null;

async function apply(rules: SiteRule[]) {
  const key = JSON.stringify(rules);
  if (key === applied) return;
  applied = key;
  const old = await chrome.declarativeNetRequest.getDynamicRules();
  await chrome.declarativeNetRequest.updateDynamicRules({
    removeRuleIds: old.map((r) => r.id),
    addRules: toDnr(rules, chrome.runtime.getURL("")),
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
    if (rule) {
      await chrome.tabs.update(tab.id, {
        url: blockedUrl(chrome.runtime.getURL(""), rule, tab.url),
      });
    }
  }
}

/** Asks for the rules now and applies the answer. */
async function refresh() {
  clearTimeout(poll);
  const a = await send({ type: "rules" });
  if (a.type === "rules") await apply(a.rules as SiteRule[]);
  else if (a.type === "disabled") await apply([]);
  else if (a.type === "error") console.warn("Study Assistant:", a.message);
  clearTimeout(poll); // two refreshes may overlap: keep one timer
  if (port) poll = setTimeout(() => void refresh(), POLL_MS);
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
  port.onMessage.addListener((a: Answer) => waiting.shift()?.(a));
  port.onDisconnect.addListener(() => {
    // The app quit, is not installed, or consent was withdrawn: block nothing.
    port = null;
    clearTimeout(poll);
    for (const resolve of waiting.splice(0)) resolve({ type: "offline" });
    void apply([]);
    setTimeout(connect, RETRY_MS);
  });
  void send({ type: "hello", protocol: PROTOCOL });
  void refresh();
}

// Requests from blocked.html. Only this extension's own pages may ask.
chrome.runtime.onMessage.addListener((msg, sender, reply) => {
  const own = sender.id === chrome.runtime.id && sender.url?.startsWith(chrome.runtime.getURL(""));
  if (!own || typeof msg !== "object" || msg === null) return false;
  if (msg.type === "refresh") {
    // After an unlock or an early end: apply the new rules before the page
    // goes back to the site, or it would be redirected again.
    void refresh().then(() => reply({ type: "ok" }));
    return true;
  }
  if (!PAGE_REQUESTS.has(msg.type)) return false;
  void send(msg).then(reply);
  return true; // answers asynchronously
});

// A service worker may be stopped while the app is not running; the alarm
// wakes it to try again.
chrome.alarms.create("reconnect", { periodInMinutes: 0.5 });
chrome.alarms.onAlarm.addListener(() => connect());
chrome.runtime.onStartup.addListener(() => connect());
chrome.runtime.onInstalled.addListener(() => connect());
connect();
