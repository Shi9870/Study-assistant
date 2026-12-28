// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { twoStep } from "../src/two-step.ts";

/** A button that records its listeners, so a test can press it. */
function fakeButton(text: string) {
  const listeners: Record<string, (() => void)[]> = {};
  const button = {
    textContent: text as string | null,
    dataset: {} as Record<string, string | undefined>,
    addEventListener(type: "click" | "blur", fn: () => void) {
      (listeners[type] ??= []).push(fn);
    },
  };
  const fire = (type: string) => (listeners[type] ?? []).forEach((fn) => fn());
  return { button, press: () => fire("click"), leave: () => fire("blur") };
}

const LABELS = { idle: "還原預設", armed: "再按一次確認還原" };

test("the first press only asks; the second does it and starts over", () => {
  const b = fakeButton("還原預設");
  let runs = 0;
  twoStep(b.button, LABELS, () => void runs++);
  b.press();
  assert.equal(runs, 0);
  assert.equal(b.button.textContent, "再按一次確認還原");
  b.press();
  assert.equal(runs, 1);
  assert.equal(b.button.textContent, "還原預設");
  b.press();
  assert.equal(runs, 1, "after it ran, it asks again");
});

test("pressing anything else puts it back", () => {
  const b = fakeButton("還原預設");
  let runs = 0;
  twoStep(b.button, LABELS, () => void runs++);
  b.press();
  b.leave();
  assert.equal(b.button.textContent, "還原預設");
  b.press();
  assert.equal(runs, 0, "one press after leaving only asks");
});

test("the returned function puts it back, as when another item is shown", () => {
  const b = fakeButton("刪除");
  let runs = 0;
  const reset = twoStep(b.button, { idle: "刪除", armed: "再按一次確認刪除" }, () => void runs++);
  b.press();
  reset();
  assert.equal(b.button.textContent, "刪除");
  b.press();
  assert.equal(runs, 0);
});

test("restoring a service, deleting it and clearing the phone key ask twice", () => {
  const blocking = readFileSync(new URL("../src/blocking.ts", import.meta.url), "utf8");
  const phone = readFileSync(new URL("../src/phone-ui.ts", import.meta.url), "utf8");
  for (const [text, id] of [
    [blocking, "svc-delete"],
    [blocking, "svc-restore"],
    [phone, "phone-token-clear"],
  ]) {
    assert.match(text, new RegExp(`twoStep\\(\\s*\\$<HTMLButtonElement>\\("${id}"\\)`), id);
    assert.doesNotMatch(text, new RegExp(`\\$\\("${id}"\\)\\.addEventListener\\(\\s*"click"`), id);
  }
  // Showing another service puts both buttons back (fill()).
  assert.match(blocking, /function fill\(s: Service\) \{[^}]*resetDelete\(\);\s*resetRestore\(\);/);
});
