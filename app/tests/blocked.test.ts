// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { setBlocked } from "../src/blocked.ts";

/** Just enough of a button: one click listener list, attributes, classes. */
function fakeButton(title = "") {
  const listeners: ((e: Event) => void)[] = [];
  const attrs = new Map<string, string>();
  const classes = new Set<string>();
  let acted = 0;
  const el = {
    title,
    dataset: {} as Record<string, string | undefined>,
    addEventListener: (_: "click", fn: (e: Event) => void) => listeners.push(fn),
    setAttribute: (n: string, v: string) => attrs.set(n, v),
    removeAttribute: (n: string) => attrs.delete(n),
    classList: { toggle: (n: string, on: boolean) => (on ? classes.add(n) : classes.delete(n)) },
  };
  const click = () => {
    let stopped = false;
    const e = {
      preventDefault() {},
      stopImmediatePropagation: () => (stopped = true),
    } as unknown as Event;
    for (const fn of listeners) fn(e);
    if (!stopped) acted++; // the control's own action
  };
  return { el, attrs, classes, click, acted: () => acted };
}

test("a blocked control says why on click and does not act", () => {
  const b = fakeButton();
  const said: string[] = [];
  setBlocked(b.el, "已經是本週", (r) => said.push(r));
  b.click();
  assert.deepEqual(said, ["已經是本週"]);
  assert.equal(b.acted(), 0);
  assert.equal(b.el.title, "已經是本週");
  assert.equal(b.attrs.get("aria-disabled"), "true");
  assert.ok(b.classes.has("unusable"));
});

test("unblocked, it acts again and gets its own tooltip back", () => {
  const b = fakeButton("下一週");
  setBlocked(b.el, "已經是本週", () => {});
  setBlocked(b.el, null, () => assert.fail("should not say anything"));
  b.click();
  assert.equal(b.acted(), 1);
  assert.equal(b.el.title, "下一週");
  assert.equal(b.attrs.has("aria-disabled"), false);
  assert.equal(b.classes.has("unusable"), false);
});

test("the reason can change while it stays blocked", () => {
  const b = fakeButton();
  const said: string[] = [];
  setBlocked(b.el, "請等倒數結束", (r) => said.push(r));
  setBlocked(b.el, "請先寫下理由", (r) => said.push(r));
  b.click();
  assert.deepEqual(said, ["請先寫下理由"]);
});
