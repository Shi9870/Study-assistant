import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { MAX_EVENT_LOCATION, MAX_EVENT_TITLE } from "../src/calendar-model.ts";
import {
  type ProtectedForm,
  type Task,
  type TaskForm,
  LUNCH_EXAMPLE,
  MAX_PROTECTED,
  MAX_PROTECTED_NAME,
  MAX_TITLE,
  MIN_KEEP_MIN,
  exceptionText,
  formForTask,
  planErrorText,
  PREF_FIELDS,
  prefsDiffer,
  prefsPayload,
  protectedForm,
  protectedPayload,
  protectedText,
  taskMeta,
  taskPayload,
} from "../src/plan-model.ts";

const form = (over: Partial<TaskForm> = {}): TaskForm => ({ ...formForTask(null), ...over });

const task = (over: Partial<Task> = {}): Task => ({
  id: 1,
  title: "作業三",
  rounds: 3,
  priority: "high",
  deadlineDate: null,
  deadlineTime: null,
  profileId: null,
  preferred: null,
  createdMs: 0,
  doneMs: null,
  ...over,
});

test("a new task starts with two rounds at medium priority and nothing else", () => {
  assert.deepEqual(formForTask(null), {
    title: "",
    rounds: "2",
    priority: "medium",
    deadlineDate: "",
    deadlineTime: "",
    profileId: "",
    preferred: "",
  });
});

test("an existing task fills the form and comes back unchanged", () => {
  const t = task({
    deadlineDate: "2027-01-20",
    deadlineTime: "23:59",
    profileId: 4,
    preferred: "evening",
  });
  const r = taskPayload(formForTask(t));
  assert.deepEqual(r, {
    ok: {
      title: "作業三",
      rounds: 3,
      priority: "high",
      deadlineDate: "2027-01-20",
      deadlineTime: "23:59",
      profileId: 4,
      preferred: "evening",
    },
  });
});

test("the task form is checked before it is sent", () => {
  assert.deepEqual(taskPayload(form({ title: "  " })), { error: "請輸入標題" });
  assert.deepEqual(taskPayload(form({ title: "字".repeat(101) })), { error: "標題最多 100 字" });
  for (const rounds of ["0", "101", "2.5", ""]) {
    assert.deepEqual(taskPayload(form({ title: "x", rounds })), { error: "預估輪數請填 1 到 100" });
  }
  assert.deepEqual(taskPayload(form({ title: "x", deadlineDate: "2027-02-30" })), {
    error: "請輸入有效的截止日期",
  });
  assert.deepEqual(taskPayload(form({ title: "x", deadlineTime: "09:00" })), {
    error: "有填截止時間時，請一併填寫日期",
  });
  assert.deepEqual(
    taskPayload(form({ title: "x", deadlineDate: "2027-01-20", deadlineTime: "24:00" })),
    {
      error: "請輸入有效的截止時間（如 18:30）",
    },
  );
});

test("blank optional fields are sent as none", () => {
  const r = taskPayload(form({ title: " 讀論文 ", rounds: "4" }));
  assert.deepEqual(r, {
    ok: {
      title: "讀論文",
      rounds: 4,
      priority: "medium",
      deadlineDate: null,
      deadlineTime: null,
      profileId: null,
      preferred: null,
    },
  });
});

test("a task's line says rounds, priority, deadline, time of day and profile", () => {
  const name = (id: number) => (id === 4 ? "考試週" : null);
  const now = new Date(2027, 0, 14, 12).getTime();
  assert.equal(taskMeta(task(), name, now), "3 輪・高優先");
  assert.equal(
    taskMeta(
      task({
        deadlineDate: "2027-01-20",
        deadlineTime: "23:59",
        preferred: "evening",
        profileId: 4,
      }),
      name,
      now,
    ),
    "3 輪・高優先・截止 1/20（三） 23:59・晚上・考試週",
  );
  // A deleted profile is left out.
  assert.equal(taskMeta(task({ profileId: 9 }), name, now), "3 輪・高優先");
});

test("a missed deadline is pointed out until the task is done", () => {
  const name = () => null;
  const t = task({ deadlineDate: "2027-01-14" });
  // A date alone lasts the whole day.
  assert.equal(
    taskMeta(t, name, new Date(2027, 0, 14, 23, 59).getTime()),
    "3 輪・高優先・截止 1/14（四）",
  );
  assert.equal(
    taskMeta(t, name, new Date(2027, 0, 15, 0, 0).getTime()),
    "3 輪・高優先・已過截止 1/14（四）",
  );
  const timed = task({ deadlineDate: "2027-01-14", deadlineTime: "09:00" });
  assert.equal(
    taskMeta(timed, name, new Date(2027, 0, 14, 9, 1).getTime()),
    "3 輪・高優先・已過截止 1/14（四） 09:00",
  );
  assert.equal(
    taskMeta({ ...timed, doneMs: 1 }, name, new Date(2027, 0, 15).getTime()),
    "3 輪・高優先・截止 1/14（四） 09:00",
  );
});

test("preferences must be whole numbers in range", () => {
  const ok = {
    dailyMaxRounds: "8",
    gapMin: "0",
    eventBufferMin: "15",
    blockMaxRounds: "4",
    minFreeMin: "0",
    minBlockMin: "45",
  };
  assert.deepEqual(prefsPayload(ok), {
    ok: {
      dailyMaxRounds: 8,
      gapMin: 0,
      eventBufferMin: 15,
      blockMaxRounds: 4,
      minFreeMin: 0,
      minBlockMin: 45,
    },
  });
  assert.deepEqual(prefsPayload({ ...ok, minBlockMin: "0" }), {
    ok: {
      dailyMaxRounds: 8,
      gapMin: 0,
      eventBufferMin: 15,
      blockMaxRounds: 4,
      minFreeMin: 0,
      minBlockMin: 0,
    },
  });
  assert.deepEqual(prefsPayload({ ...ok, eventBufferMin: "121" }), {
    error: "「行程前後緩衝」請填 0 到 120 分鐘",
  });
  assert.deepEqual(prefsPayload({ ...ok, minBlockMin: "241" }), {
    error: "「每段至少」請填 0 到 240 分鐘",
  });
  assert.deepEqual(prefsPayload({ ...ok, dailyMaxRounds: "25" }), {
    error: "「每天最多」請填 1 到 24 輪",
  });
  assert.deepEqual(prefsPayload({ ...ok, gapMin: "" }), {
    error: "「讀書時段之間至少間隔」請填 0 到 120 分鐘",
  });
  assert.deepEqual(prefsPayload({ ...ok, minFreeMin: "30.5" }), {
    error: "「每天至少保留自由時間」請填 0 到 720 分鐘",
  });
});

test("preferences differ by value, not by the order the fields came in", () => {
  const a = {
    dailyMaxRounds: 8,
    gapMin: 10,
    eventBufferMin: 15,
    blockMaxRounds: 4,
    minFreeMin: 60,
    minBlockMin: 45,
  };
  const reordered = {
    minBlockMin: 45,
    minFreeMin: 60,
    blockMaxRounds: 4,
    eventBufferMin: 15,
    gapMin: 10,
    dailyMaxRounds: 8,
  };
  assert.equal(prefsDiffer(a, reordered), false);
  for (const f of PREF_FIELDS) {
    assert.equal(prefsDiffer(a, { ...a, [f.key]: a[f.key] + 1 }), true, f.key);
  }
});

test("the form's preference ranges are the ones the app checks", () => {
  const rust = readFileSync(new URL("../src-tauri/src/plan_settings.rs", import.meta.url), "utf8");
  const consts = Object.fromEntries(
    [...rust.matchAll(/pub const (\w+): \(u32, u32\) = \((\d+), (\d+)\);/g)].map((m) => [
      m[1],
      [Number(m[2]), Number(m[3])],
    ]),
  );
  const checked = [...rust.matchAll(/\("(\w+)", p\.\w+, (\w+)\)/g)].map((m) => [m[1], m[2]]);
  assert.deepEqual(
    checked.map(([field]) => field),
    PREF_FIELDS.map((f) => f.key),
  );
  for (const [field, name] of checked) {
    const f = PREF_FIELDS.find((p) => p.key === field);
    assert.deepEqual([f?.min, f?.max], consts[name], field);
  }
  assert.equal(
    planErrorText({ type: "outOfRange", field: "minBlockMin", min: 0, max: 240 }),
    "「每段至少」請填 0 到 240",
  );
});

test("date exceptions read as a date and what differs", () => {
  assert.equal(exceptionText({ date: "2027-01-20", windows: [] }), "1/20（三）這天不排");
  assert.equal(
    exceptionText({
      date: "2027-01-21",
      windows: [
        { startMin: 600, endMin: 720 },
        { startMin: 1320, endMin: 60 },
      ],
    }),
    "1/21（四）10:00–12:00、22:00–01:00（到隔天）",
  );
});

test("planning errors have their own words, others fall back to the calendar's", () => {
  assert.equal(planErrorText({ type: "invalidRounds", max: 100 }), "預估輪數請填 1 到 100");
  assert.equal(
    planErrorText({ type: "outOfRange", field: "gapMin", min: 0, max: 120 }),
    "「讀書時段之間至少間隔」請填 0 到 120",
  );
  assert.equal(planErrorText({ type: "invalidDate", maxDays: 366 }), "日期要在今天到 366 天後之間");
  assert.equal(planErrorText({ type: "invalidDate" }), "請輸入有效日期");
  assert.equal(planErrorText({ type: "invalidTitle", max: 100 }), "請輸入標題（最多 100 字）");
  assert.equal(planErrorText({ type: "storage", message: "x" }), "存檔失敗，請再試一次");
});

test("task titles count code points, cleaned as the app does", () => {
  const ok = (r: ReturnType<typeof taskPayload>) => {
    assert.ok("ok" in r, JSON.stringify(r));
    return r.ok;
  };
  assert.equal(ok(taskPayload(form({ title: "🍅".repeat(100) }))).title, "🍅".repeat(100));
  assert.deepEqual(taskPayload(form({ title: "🍅".repeat(101) })), { error: "標題最多 100 字" });
  assert.equal(ok(taskPayload(form({ title: " 讀\u{202E}論文\n" }))).title, "讀論文");
  assert.deepEqual(taskPayload(form({ title: "\u{202E} \t" })), { error: "請輸入標題" });
});

test("the title boxes never stop a title the app would take", () => {
  // maxlength counts UTF-16 units: a code point takes at most 2.
  const html = readFileSync(new URL("../calendar.html", import.meta.url), "utf8");
  const maxlength = (id: string) =>
    Number(new RegExp(`id="${id}"[^>]*maxlength="(\\d+)"`).exec(html)?.[1]);
  assert.equal(maxlength("task-title"), 2 * MAX_TITLE);
  assert.equal(maxlength("own-title"), 2 * MAX_EVENT_TITLE);
  assert.equal(maxlength("own-location"), 2 * MAX_EVENT_LOCATION);
});

test("the planning settings' hints name the fields by their labels", () => {
  const html = readFileSync(new URL("../calendar.html", import.meta.url), "utf8");
  const prefs = /<h3>排程偏好<\/h3>([\s\S]*?)<h3>/.exec(html)?.[1] ?? "";
  const named = [...prefs.matchAll(/「([^」]+)」/g)].map((m) => m[1]);
  const labels = PREF_FIELDS.map((f) => f.label);
  assert.ok(named.includes("行程前後緩衝"), prefs);
  for (const name of named) assert.ok(labels.includes(name), name);
});

test("protected times read as their days, range and minutes", () => {
  assert.equal(protectedText(LUNCH_EXAMPLE), "午餐：每天 11:30–13:30 至少留 40 分鐘");
  assert.equal(
    protectedText({ name: "", days: "weekday", startMin: 720, endMin: 780, keepMin: 60 }),
    "平日 12:00–13:00 整段不排",
  );
  assert.equal(
    protectedText({ name: "晚餐", days: "dayOff", startMin: 1380, endMin: 1440, keepMin: 30 }),
    "晚餐：假日 23:00–24:00 至少留 30 分鐘",
  );
});

test("a protected time from the form is checked as the app checks it", () => {
  const ok: ProtectedForm = {
    name: " 午餐 ",
    days: "every",
    start: "11:30",
    end: "13:30",
    keep: "40",
  };
  assert.deepEqual(protectedPayload(ok), { ok: LUNCH_EXAMPLE });
  // An end of 00:00 is midnight at the day's end; the range may be kept whole.
  assert.deepEqual(protectedPayload({ ...ok, start: "23:00", end: "00:00", keep: "60" }), {
    ok: { name: "午餐", days: "every", startMin: 1380, endMin: 1440, keepMin: 60 },
  });
  assert.ok("ok" in protectedPayload({ ...ok, keep: "5" }));
  const error = (over: Partial<ProtectedForm>) => {
    const r = protectedPayload({ ...ok, ...over });
    return "error" in r ? r.error : null;
  };
  assert.equal(error({ name: "午".repeat(21) }), "名稱最多 20 字");
  assert.equal(error({ name: "午".repeat(20) }), null);
  assert.equal(error({ days: "holiday" }), "請選擇適用的日子");
  assert.equal(error({ days: "toString" }), "請選擇適用的日子");
  assert.equal(error({ start: "" }), "請填開始和結束時間");
  assert.equal(error({ end: "24:30" }), "請填開始和結束時間");
  assert.equal(error({ start: "13:30", end: "11:30" }), "結束要晚於開始，不能跨過午夜");
  assert.equal(error({ end: "11:30" }), "結束要晚於開始，不能跨過午夜");
  assert.equal(error({ keep: "4" }), "至少留的時間請填 5 到 120 分鐘");
  assert.equal(error({ keep: "121" }), "至少留的時間請填 5 到 120 分鐘");
  assert.equal(error({ keep: "40.5" }), "至少留的時間請填 5 到 120 分鐘");
  assert.equal(error({ keep: "" }), "至少留的時間請填 5 到 120 分鐘");
  assert.equal(error({ keep: "120" }), null);
});

test("a protected time goes into the form and back unchanged", () => {
  for (const p of [
    LUNCH_EXAMPLE,
    { name: "", days: "dayOff" as const, startMin: 1380, endMin: 1440, keepMin: 60 },
  ]) {
    assert.deepEqual(protectedPayload(protectedForm(p)), { ok: p });
  }
});

test("protected time limits and errors are the app's", () => {
  const rust = readFileSync(new URL("../src-tauri/src/plan_settings.rs", import.meta.url), "utf8");
  const value = (name: string) =>
    Number(new RegExp(`pub const ${name}: \\w+ = (\\d+);`).exec(rust)?.[1]);
  assert.equal(MAX_PROTECTED, value("MAX_PROTECTED"));
  assert.equal(MAX_PROTECTED_NAME, value("MAX_PROTECTED_NAME"));
  assert.equal(MIN_KEEP_MIN, value("MIN_KEEP_MIN"));
  assert.equal(planErrorText({ type: "tooManyProtected", max: 6 }), "保留時間最多 6 條");
  assert.equal(
    planErrorText({ type: "invalidProtected", minKeep: 5 }),
    "保留時間不能跨午夜。結束須晚於開始，請在這段時間內至少留 5 分鐘",
  );
  assert.equal(
    planErrorText({ type: "protectedNameTooLong", max: 20 }),
    "保留時間的名稱最多 20 字",
  );
  // The name box never stops a name the app would take.
  const html = readFileSync(new URL("../calendar.html", import.meta.url), "utf8");
  const maxlength = /id="plan-protected-name"[^>]*maxlength="(\d+)"/.exec(html)?.[1];
  assert.equal(Number(maxlength), 2 * MAX_PROTECTED_NAME);
  assert.ok(html.includes(`加入午餐範例（11:30–13:30 保留 ${LUNCH_EXAMPLE.keepMin} 分鐘）`));
});
test("calendar warns about replacement and names the actual proposal actions", () => {
  const html = readFileSync(new URL("../calendar.html", import.meta.url), "utf8");
  assert.match(html, /「更新」.*取代該行事曆的所有行程/);
  const label = html.match(/id="propose-accept"[^>]*>([^<]+)</)?.[1];
  assert.equal(label, "排入計畫");
  assert.ok(html.includes(`再按「${label}」`));
  assert.match(html, /id="propose-reject"[^>]*>捨棄提案</);
});
