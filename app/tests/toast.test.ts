// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { makeToast } from "../src/toast.ts";

/** Timers that run only when told to. */
function fakeTimers() {
  let next = 0;
  const pending = new Map<number, () => void>();
  return {
    set: (fn: () => void) => {
      pending.set(++next, fn);
      return next;
    },
    clear: (h: unknown) => void pending.delete(h as number),
    runAll: () => {
      for (const [h, fn] of [...pending]) {
        pending.delete(h);
        fn();
      }
    },
    count: () => pending.size,
  };
}

test("a toast shows the message, then hides by itself", () => {
  const el = { textContent: "", hidden: true };
  const timers = fakeTimers();
  const toast = makeToast(el, 2500, timers);
  toast("目前狀態不能這樣操作");
  assert.equal(el.textContent, "目前狀態不能這樣操作");
  assert.equal(el.hidden, false);
  timers.runAll();
  assert.equal(el.hidden, true);
});

test("a new toast replaces the one showing and restarts the clock", () => {
  const el = { textContent: "", hidden: true };
  const timers = fakeTimers();
  const toast = makeToast(el, 2500, timers);
  toast("第一則");
  toast("第二則");
  assert.equal(timers.count(), 1); // the first hide was cancelled
  assert.equal(el.textContent, "第二則");
  timers.runAll();
  assert.equal(el.hidden, true);
});
