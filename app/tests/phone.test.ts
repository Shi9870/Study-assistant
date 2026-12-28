// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { failureText, phoneErrorText, statusText } from "../src/phone-ui.ts";

const base = { consent: true, hasToken: true, userId: "123456789012345678", lastFailure: null };

test("the status line says what is missing, or what went wrong last", () => {
  assert.match(statusText({ ...base, consent: false }), /^未啟用/);
  assert.equal(
    statusText({ ...base, hasToken: false, userId: null }),
    "還差：Bot 金鑰、使用者 ID。",
  );
  assert.equal(statusText({ ...base, userId: null }), "還差：使用者 ID。");
  assert.match(statusText(base), /^已設定/);
  assert.match(
    statusText({ ...base, lastFailure: { type: "cannotDm" } }),
    /^上次提醒沒有送出：Bot 無法私訊你/,
  );
});

test("every failure gets a readable message", () => {
  assert.match(failureText({ type: "rateLimited", retryMs: 1500 }), /約 2 秒/);
  assert.equal(
    failureText({ type: "other", status: 500, code: null }),
    "Discord 回傳錯誤（500）。",
  );
  assert.equal(
    failureText({ type: "other", status: 403, code: 50001 }),
    "Discord 回傳錯誤（403，代碼 50001）。",
  );
  assert.match(phoneErrorText({ type: "discord", failure: { type: "badToken" } }), /金鑰不對/);
  assert.match(phoneErrorText({ type: "notAgreed" }), /隱私權限/);
  assert.equal(phoneErrorText("something else"), "發生錯誤，請再試一次。");
  assert.equal(phoneErrorText(null), "發生錯誤，請再試一次。");
});
