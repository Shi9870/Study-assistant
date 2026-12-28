// The 桌面小精靈 switch: what it asks, in which order, and what it shows.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  type Status,
  type SwitchDeps,
  errorText,
  exeText,
  switchOff,
  switchOn,
} from "../src/sprite-ui.ts";

const EXE = String.raw`C:\Users\me\AppData\Local\Programs\PomoChibi\pomo-chibi.exe`;
const found: Status = { enabled: false, exe: EXE, found: "installed" };
const missing: Status = { enabled: false, exe: null, found: null };

/** Deps whose calls are written down. */
function fake(
  over: {
    status?: Status;
    consented?: boolean;
    agree?: boolean;
    set?: (on: boolean) => Status;
  } = {},
) {
  const calls: string[] = [];
  const d: SwitchDeps = {
    status: async () => (calls.push("status"), over.status ?? found),
    consented: async () => (calls.push("consented"), over.consented ?? false),
    ask: async () => (calls.push("ask"), over.agree ?? false),
    set: async (on) => {
      calls.push(`set:${on}`);
      return over.set ? over.set(on) : { ...found, enabled: on };
    },
  };
  return { d, calls };
}

test("without consent, the explanation comes first, and agreeing turns both on", async () => {
  const { d, calls } = fake({ agree: true });
  const r = await switchOn(d);
  assert.deepEqual(calls, ["status", "consented", "ask", "set:true"]);
  assert.equal(r.on, true);
  assert.equal(r.message, "已啟動桌面小精靈。");
});

test("refusing the explanation changes nothing", async () => {
  const { d, calls } = fake({ agree: false });
  const r = await switchOn(d);
  assert.deepEqual(calls, ["status", "consented", "ask"]);
  assert.equal(r.on, false);
  assert.match(r.message, /尚未同意讀取計時狀態/);
});

test("with consent already given, it starts at once", async () => {
  const { d, calls } = fake({ consented: true });
  assert.equal((await switchOn(d)).on, true);
  assert.deepEqual(calls, ["status", "consented", "set:true"]);
  // The switch shows what the backend says, not what was asked.
  const withdrawn = fake({ consented: true, set: () => ({ ...found, enabled: false }) });
  assert.equal((await switchOn(withdrawn.d)).on, false);
});

test("nothing to start: nothing is asked, and it says how to find it", async () => {
  const { d, calls } = fake({ status: missing });
  const r = await switchOn(d);
  assert.deepEqual(calls, ["status"]);
  assert.equal(r.on, false);
  assert.match(r.message, /找不到 PomoChibi/);
  assert.match(r.message, /選擇執行檔/);
});

test("a failed start leaves the switch off and says why", async () => {
  const { d } = fake({
    consented: true,
    set: () => {
      throw "無法啟動 PomoChibi：存取被拒";
    },
  });
  const r = await switchOn(d);
  assert.deepEqual([r.on, r.message], [false, "無法啟動 PomoChibi：存取被拒"]);
});

test("turning off asks it to quit; a failure keeps the switch on", async () => {
  const { d, calls } = fake();
  const r = await switchOff(d);
  assert.deepEqual(calls, ["set:false"]);
  assert.deepEqual([r.on, r.message], [false, "已停止跟隨番茄鐘。"]);
  const failing = fake({
    set: () => {
      throw "無法儲存設定";
    },
  });
  assert.deepEqual(await switchOff(failing.d), { on: true, message: "無法儲存設定" });
});

test("the page names the exe it would start, or how to find one", () => {
  assert.equal(exeText(found), `會啟動已安裝的 PomoChibi：${EXE}`);
  assert.equal(exeText({ ...found, found: "picked" }), `會啟動你選的 PomoChibi：${EXE}`);
  assert.match(exeText(missing), /^找不到 PomoChibi/);
  assert.equal(errorText("無法儲存設定"), "無法儲存設定");
  assert.equal(errorText(new Error("x")), "發生錯誤，請再試一次。");
  assert.equal(errorText(""), "發生錯誤，請再試一次。");
});

test("the page shows text only as text, and the backend's commands exist", () => {
  const ui = readFileSync(new URL("../src/sprite-ui.ts", import.meta.url), "utf8");
  assert.doesNotMatch(ui, /innerHTML|insertAdjacentHTML|outerHTML/);
  const lib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
  const commands = [...ui.matchAll(/invoke<[^>]+>\("(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(commands, ["sprite_status", "sprite_set", "sprite_pick"]);
  for (const command of commands) assert.ok(lib.includes(`sprite::${command}`), command);
  const html = readFileSync(new URL("../settings.html", import.meta.url), "utf8");
  for (const id of ["page-sprite", "sprite-enabled", "sprite-exe", "sprite-pick", "sprite-msg"]) {
    assert.ok(html.includes(`id="${id}"`), id);
  }
});
