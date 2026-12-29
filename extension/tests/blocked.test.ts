// The blocked page must not work inside another site's frame: that site
// could hide it and trick a click on its buttons. Chrome only redirects
// whole tabs here (rules.test.ts checks the rules match main frames only),
// so a framed copy is never the real one.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const page = readFileSync(new URL("../src/blocked.ts", import.meta.url), "utf8");

test("a framed blocked page wires no button and never asks the app", () => {
  const guard = page.indexOf("if (window.top !== window) {");
  const wired = page.indexOf("} else {", guard);
  assert.ok(guard > 0 && wired > guard, "the frame check comes first");
  // Before the check only functions are defined: nothing is wired or asked.
  const top = page.slice(0, guard);
  assert.doesNotMatch(top, /^\S.*addEventListener/m);
  assert.doesNotMatch(top, /^void load\(\)/m);
  // Every listener and the first load sit in the branch for a whole tab.
  const framed = page.slice(guard, wired);
  assert.doesNotMatch(framed, /addEventListener|ask\(|load\(\)/);
  const rest = page.slice(wired);
  assert.equal(page.split("addEventListener(").length, rest.split("addEventListener(").length);
  assert.match(rest, /\n {2}void load\(\);/);
});
