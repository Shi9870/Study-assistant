// The uninstaller removes what the app leaves outside its install folder
// (docs/adr/0022-uninstall-cleanup.md). NSIS only runs in the release build,
// so these tests check the hook against the code that writes each item.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");
const src = "app/src-tauri/src/";
const rust = (file: string) => read(src + file);
const hooks = read("app/src-tauri/windows/hooks.nsh");

/** The text of a `const NAME: &str = "…";` (raw strings too) in a Rust file. */
function constant(file: string, name: string): string {
  const m = new RegExp(`const ${name}: &str = r?"([^"]+)";`).exec(rust(file));
  assert.ok(m, `${name} in ${file}`);
  return m[1];
}

/** The body of the POSTUNINSTALL macro, inside its "not an upgrade" guard. */
function uninstallBody(): string {
  const m = /!macro NSIS_HOOK_POSTUNINSTALL\n([\s\S]*?)!macroend/.exec(hooks);
  assert.ok(m, "the POSTUNINSTALL macro");
  const body = m[1].replace(/^\s*;.*$/gm, "").trim();
  assert.match(body, /^\$\{If\} \$UpdateMode <> 1\n[\s\S]*\n\s*\$\{EndIf\}$/);
  return body;
}

test("tauri.conf.json points the NSIS bundle at the hooks file", () => {
  const conf = JSON.parse(read("app/src-tauri/tauri.conf.json"));
  assert.deepEqual(conf.bundle.targets, ["nsis"]);
  assert.equal(conf.bundle.windows.nsis.installerHooks, "windows/hooks.nsh");
});

test("CI builds the NSIS installer, so the hooks compile on every pull request", () => {
  const ci = read(".github/workflows/ci.yml");
  assert.match(ci, /^\s*- run: npm run tauri -w app -- build --bundles nsis$/m);
  assert.doesNotMatch(ci, /--no-bundle/);
});

/**
 * The part that runs only when "Delete the application data" is ticked, and
 * the rest of the uninstall body. Upgrading by hand runs the old uninstaller
 * without /UPDATE, so only the checkbox keeps user data through an upgrade.
 */
function checkboxParts(): { ticked: string; always: string } {
  const body = uninstallBody();
  const m = /\n(\s*)\$\{If\} \$DeleteAppDataCheckboxState = 1\n([\s\S]*?)\n\1\$\{EndIf\}/.exec(
    body,
  );
  assert.ok(m, "a block for the checkbox");
  return { ticked: m[2], always: body.replace(m[0], "") };
}

test("uninstalling removes the browser extension link, ticked or not", () => {
  const { ticked, always } = checkboxParts();
  const key = `${constant("browser_link.rs", "CHROME_KEY")}\\${constant("native.rs", "HOST_NAME")}`;
  assert.ok(always.includes(`DeleteRegKey HKCU "${key}"`), key);
  // The manifest the key points at, in the app's data folder.
  const identifier = JSON.parse(read("app/src-tauri/tauri.conf.json")).identifier as string;
  assert.ok(rust("browser_link.rs").includes(`data_dir.join("native-host.json")`));
  assert.ok(always.includes(`Delete "$APPDATA\\${identifier}\\native-host.json"`));
  assert.doesNotMatch(ticked, /DeleteRegKey|native-host\.json/);
  // The app registers the link again on its next start, if the user consents.
  assert.match(rust("consent.rs"), /pub fn sync_browser_link\(/);
  assert.match(rust("lib.rs"), /consent::sync_browser_link\(/);
});

test("the bot key goes only with the app data checkbox, so upgrading by hand keeps it", () => {
  const { ticked, always } = checkboxParts();
  assert.doesNotMatch(always, /CredDeleteW/);
  const body = ticked;
  const secrets = rust("secrets.rs");
  // Every target outside #[cfg(test)], from Secret::target().
  const fn = /fn target\(self\) -> &'static str \{([\s\S]*?)\n {4}\}/.exec(secrets);
  assert.ok(fn, "Secret::target");
  const targets = [...fn[1].matchAll(/(#\[cfg\(test\)\]\s*)?Self::\w+ => "([^"]+)"/g)]
    .filter((m) => !m[1])
    .map((m) => m[2]);
  assert.deepEqual(targets, ["StudyAssistant/discord-bot"]);
  assert.match(secrets, /CRED_TYPE_GENERIC/);
  for (const target of targets) {
    // CRED_TYPE_GENERIC is 1.
    assert.ok(body.includes(`advapi32::CredDeleteW(w "${target}", i 1, i 0)`), target);
  }
});

test("the extension link and the bot key are the only things written outside the app's folders", () => {
  // If another place starts writing to the registry or Credential Manager,
  // the uninstaller must learn to remove it: this test then fails on purpose.
  const writers: string[] = [];
  for (const file of readdirSync(new URL(src, root))) {
    if (!file.endsWith(".rs") || file.endsWith("_tests.rs")) continue;
    const text = rust(file);
    if (/RegSetValueExW\(|RegCreateKeyExW\(|CredWriteW\(/.test(text)) writers.push(file);
  }
  assert.deepEqual(writers.sort(), ["browser_link.rs", "secrets.rs"]);
  // Inside browser_link.rs, only the extension link uses the registry writer.
  const calls = [
    ...rust("browser_link.rs").matchAll(/registry::set_default\(\s*&format!\(r"([^"]+)"/g),
  ];
  assert.deepEqual(
    calls.map((m) => m[1]),
    ["{CHROME_KEY}\\{HOST_NAME}"],
  );
  // No other crate file calls it, apart from tests.
  for (const file of readdirSync(new URL(src, root))) {
    if (!file.endsWith(".rs") || file.endsWith("_tests.rs") || file === "browser_link.rs") continue;
    assert.doesNotMatch(rust(file), /registry::set_default/, file);
  }
});
