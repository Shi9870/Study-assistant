import assert from "node:assert/strict";
import { test } from "node:test";
import { describeDay, reasonText, remaining, when } from "../src/format.ts";

test("days are described like the app's intercept window", () => {
  assert.equal(describeDay({ kind: "unrestricted" }), "不限時段");
  assert.equal(describeDay({ kind: "windows", windows: [] }), "整天不開放");
  assert.equal(
    describeDay({
      kind: "windows",
      windows: [
        { startMin: 1080, endMin: 120 },
        { startMin: 720, endMin: 1440 },
      ],
    }),
    "18:00–02:00（到隔天）、12:00–24:00",
  );
});

test("next opening is relative to today", () => {
  const now = new Date(2025, 0, 3, 10, 0); // a Friday
  assert.equal(when(new Date(2025, 0, 3, 18, 0).getTime(), now), "今天 18:00");
  assert.equal(when(new Date(2025, 0, 4, 9, 5).getTime(), now), "明天 09:05");
  assert.equal(when(new Date(2025, 0, 6, 18, 0).getTime(), now), "1/6（週一）18:00");
});

test("reasons and waits", () => {
  assert.equal(reasonText(true, false), "這個網站在專注時會封鎖。請在這一輪結束後再試。");
  assert.equal(reasonText(true, true), "目前正在專注，也不在開放時段。兩項限制都解除後才能開啟。");
  assert.equal(reasonText(false, true), "目前不在開放時段。");
  assert.equal(reasonText(false, false), "現在可以開啟了。");
  assert.equal(remaining(9_001), "10 秒");
  assert.equal(remaining(299_000), "4:59");
  assert.equal(remaining(-5), "0 秒");
});
