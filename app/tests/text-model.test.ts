import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { cleanText, requiredText, textLength } from "../src/text-model.ts";

type Case = {
  name: string;
  input: string;
  times?: number;
  max: number;
  expect?: string | null;
  expectLength?: number;
};

const fixture = JSON.parse(
  readFileSync(new URL("./fixtures/clean-text.json", import.meta.url), "utf8"),
) as { cases: Case[] };

test("the shared cases give what the app gives", () => {
  assert.ok(fixture.cases.length > 10);
  for (const c of fixture.cases) {
    const got = cleanText(c.input.repeat(c.times ?? 1), c.max);
    if (c.expectLength !== undefined) {
      assert.notEqual(got, null, c.name);
      assert.equal(textLength(got!), c.expectLength, c.name);
    } else {
      assert.equal(got, c.expect, c.name);
    }
  }
});

test("length counts code points, not UTF-16 units or what a reader sees", () => {
  assert.equal(textLength("🍅"), 1);
  assert.equal("🍅".length, 2);
  assert.equal(textLength("👍🏽"), 2);
  assert.equal(textLength("👩‍💻"), 3);
  assert.equal(textLength("讀論文"), 3);
});

test("a required field is cleaned, then 1 to max", () => {
  assert.deepEqual(requiredText("  補記  ", 10), { ok: "補記" });
  assert.deepEqual(requiredText("\n\u{202E} ", 10), { error: "empty" });
  assert.deepEqual(requiredText("🍅".repeat(200), 200), { ok: "🍅".repeat(200) });
  assert.deepEqual(requiredText("🍅".repeat(201), 200), { error: "tooLong" });
});
