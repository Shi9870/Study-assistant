// The Discord bot key is typed into a masked field, leaves the window as
// soon as it is saved, and never comes back from the app.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");

test("the bot key field is masked and not remembered or spell-checked", () => {
  const m = /<input id="phone-token"[^>]*>/.exec(read("app/settings.html"));
  assert.ok(m, "the bot key field");
  for (const attr of ['type="password"', 'autocomplete="off"', 'spellcheck="false"']) {
    assert.ok(m[0].includes(attr), attr);
  }
});

test("the field is emptied once the key is saved", () => {
  const ui = read("app/src/phone-ui.ts");
  assert.match(
    ui,
    /await run\("phone_set_token", \{ token: token\.value \}, [^)]*\);\n\s*token\.value = "";/,
  );
});

test("the app tells the window only whether a key is saved", () => {
  const phone = read("app/src-tauri/src/phone.rs");
  const status = /pub struct Status \{([\s\S]*?)\n\}/.exec(phone);
  assert.ok(status, "phone::Status");
  assert.match(status[1], /has_token: bool,/);
  assert.doesNotMatch(status[1], /\btoken: /);
  assert.match(phone, /pub fn phone_set_token\(token: String\) -> Result<\(\), PhoneError>/);
});
