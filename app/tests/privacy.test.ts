// The consent texts: one per capability the app has, and the plugin text
// in step with what the read-only channel (observe.rs) actually sends.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { CAPABILITIES } from "../src/privacy.ts";

const rust = (file: string) =>
  readFileSync(new URL(`../src-tauri/src/${file}`, import.meta.url), "utf8");

/** The body of `pub enum|struct <name> { ... }`, with comments removed. */
function body(source: string, head: string): string {
  const start = source.indexOf(`${head} {`);
  assert.ok(start >= 0, `${head} is in the source`);
  const end = source.indexOf("\n}", start);
  return source
    .slice(start + head.length + 2, end)
    .split("\n")
    .filter((l) => !l.trim().startsWith("//"))
    .join("\n");
}

const camel = (s: string) => s[0].toLowerCase() + s.slice(1);
const snakeToCamel = (s: string) => s.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());

test("every capability the app knows has a switch and an explanation, and no other", () => {
  const variants = [
    ...body(rust("consent.rs"), "pub enum Capability").matchAll(/^\s*(\w+),/gm),
  ].map((m) => camel(m[1]));
  assert.deepEqual([...variants].sort(), Object.keys(CAPABILITIES).sort());
});

test("both blocking permissions explain where a strict unlock reason goes", () => {
  for (const info of [CAPABILITIES.processMonitor, CAPABILITIES.browserExtension]) {
    const body = info.paragraphs.join("\n");
    assert.match(body, /嚴格模式的解鎖理由只存在本機/);
    assert.match(body, /設定 → 隱私權限/);
  }
  assert.match(CAPABILITIES.browserExtension.paragraphs.join("\n"), /傳給桌面程式/);
});

test("blocking directions name the actual permission switches", () => {
  const page = (file: string) => readFileSync(new URL(file, import.meta.url), "utf8");
  const profile = page("../index.html");
  assert.ok(profile.includes(`「${CAPABILITIES.processMonitor.label}」`));
  for (const html of [
    profile,
    page("../blocking.html"),
    page("../../extension/public/blocked.html"),
  ]) {
    assert.ok(html.includes(`「${CAPABILITIES.browserExtension.label}」`));
    assert.ok(html.includes("設定 → 隱私權限"));
  }
});

test("idle choices match the consent explanation and the timer", () => {
  const page = readFileSync(new URL("../index.html", import.meta.url), "utf8");
  assert.match(page, /id="idle-resume"[^>]*>從暫停處繼續</);
  assert.match(page, /id="idle-here"[^>]*>剛才也算專注</);
  assert.match(
    CAPABILITIES.idleDetection.paragraphs.join("\n"),
    /「剛才也算專注」可恢復原本的倒數/,
  );
});

const plugin = CAPABILITIES.pluginObserve;
const text = plugin.paragraphs.join("\n");

test("the plugin text names every state a plugin can see", () => {
  const states = [
    ...body(rust("observe.rs"), "pub enum ObservedState").matchAll(/^\s*(\w+),/gm),
  ].map((m) => m[1]);
  const words: Record<string, string> = {
    Idle: "閒置",
    Focus: "專注",
    ShortBreak: "短休息",
    LongBreak: "長休息",
    Paused: "暫停",
    AwaitingStart: "等待開始",
    Away: "離開一下",
  };
  assert.deepEqual(states, Object.keys(words));
  for (const w of Object.values(words)) assert.ok(text.includes(w), w);
  for (const w of ["上廁所", "洗澡", "吃飯", "其他"]) assert.ok(text.includes(w), w);
});

test("a new field for plugins needs a new explanation", () => {
  // What a plugin can read. Adding to it changes what the user agreed to:
  // say so in the text and bump PluginObserve's version in consent.rs.
  const fields = [...body(rust("observe.rs"), "pub struct Observed").matchAll(/pub (\w+):/g)].map(
    (m) => snakeToCamel(m[1]),
  );
  assert.deepEqual(fields, ["state", "remainingMs", "totalMs", "away", "idlePaused"]);
  const away = [...body(rust("observe.rs"), "pub struct ObservedAway").matchAll(/pub (\w+):/g)].map(
    (m) => snakeToCamel(m[1]),
  );
  assert.deepEqual(away, ["reason", "timeUp"]);
});

test("the plugin text says what it cannot do and where it reaches", () => {
  for (const phrase of [
    "總時長",
    "剩餘時間",
    "你帳號下的任何程式",
    "讀不到任務、行事曆",
    "不能操作本程式",
    "不能解鎖",
    "不經過網路",
    "你自己的 Windows 帳號",
    "請只執行你信任的外掛",
    "已連線的外掛會立刻被中斷",
  ]) {
    assert.ok(text.includes(phrase), phrase);
  }
  assert.match(plugin.summary, /關閉時外掛讀不到任何資料/);
});
