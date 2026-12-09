// Study Assistant extension service worker (Phase 0 skeleton).
//
// Planned responsibilities (see docs/ scoping document):
//   F4  Site blocking via declarativeNetRequest dynamic rules, only while focusing.
//   F5  AI wait mode: content scripts on the AI domains report "generating" state
//       (button state only, never conversation content).
//   Native Messaging to the desktop app, which is the single source of truth for state.

export const NATIVE_HOST = "dev.shi9870.studyassistant";

chrome.runtime.onInstalled.addListener(() => {
  console.info("Study Assistant extension installed");
});
