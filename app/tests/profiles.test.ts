// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { aiWarningText, LOCK_REASON, type Profile, pickState } from "../src/profiles-ui.ts";

test("the blocking warning lists just the affected sites, with one separator between names", () => {
  assert.equal(aiWarningText([]), "");
  assert.equal(
    aiWarningText(["a.example", "b.example"]),
    "這份設定檔會封鎖等待 AI 回覆時要用的網站（a.example、b.example）。",
  );
});

const profile = (id: number, name: string): Profile => ({
  id,
  name,
  builtin: false,
  timer: { focusMs: 1, shortBreakMs: 1, longBreakMs: 1, longBreakEvery: 1, autoStartFocus: false },
  blockedServices: [],
  otherDomains: [],
  aiWait: "predict",
});

test("the active profile is marked and never blocked", () => {
  const s = pickState(profile(1, "讀書"), 1, true);
  assert.deepEqual(s, { current: true, blocked: false, title: "使用中" });
});

test("others can be picked when idle, and say why not during a round", () => {
  assert.deepEqual(pickState(profile(2, "寫程式"), 1, false), {
    current: false,
    blocked: false,
    title: "切換到「寫程式」",
  });
  assert.deepEqual(pickState(profile(2, "寫程式"), 1, true), {
    current: false,
    blocked: true,
    title: LOCK_REASON,
  });
});
