// How the week grid draws timed pieces: boxes keep the clock's scale, short
// ones become bars instead of growing over their neighbours, and the text a
// block shows follows its height.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  type Segment,
  type ShownEvent,
  FIT_MIN_PX,
  PX_PER_HOUR,
  boxes,
  fitFor,
  timedSegments,
} from "../src/calendar-model.ts";

const MONDAY = new Date(2027, 0, 11);
const at = (h: number, min = 0, day = 0) => new Date(2027, 0, 11 + day, h, min).getTime();

function timed(id: number, start: number, end: number): ShownEvent {
  return {
    id,
    calendarId: 1,
    title: `e${id}`,
    location: "",
    category: "busy",
    takesTime: true,
    editable: false,
    allDay: false,
    startMs: start,
    endMs: end,
    startDate: null,
    endDate: null,
  };
}

const FIRST_HOUR = 8;
const draw = (events: ShownEvent[]) => {
  const segs = timedSegments(events, MONDAY);
  const drawn = boxes(segs, FIRST_HOUR);
  return { segs, drawn, of: (id: number) => drawn[segs.findIndex((s) => s.event.id === id)] };
};
const realPx = (minutes: number) => (minutes / 60) * PX_PER_HOUR;

test("the text a block shows follows its height", () => {
  assert.equal(fitFor(200), "tall");
  assert.equal(fitFor(FIT_MIN_PX.tall), "tall");
  assert.equal(fitFor(FIT_MIN_PX.tall - 0.1), "two");
  assert.equal(fitFor(FIT_MIN_PX.two), "two");
  assert.equal(fitFor(FIT_MIN_PX.two - 0.1), "one");
  assert.equal(fitFor(FIT_MIN_PX.one), "one");
  assert.equal(fitFor(FIT_MIN_PX.one - 0.1), "bar");
  assert.equal(fitFor(0), "bar");
});

test("tops follow the clock and heights the length, less the gap", () => {
  const { of } = draw([
    timed(1, at(10), at(12)),
    timed(2, at(13), at(13, 45)),
    timed(3, at(14), at(14, 20)),
    timed(4, at(15), at(16, 10)),
  ]);
  assert.deepEqual(of(1), { top: realPx(120), height: realPx(120) - 2, fit: "tall" });
  // 45 minutes, the shortest block the planner will make: title and time.
  assert.deepEqual(of(2), { top: realPx(300), height: 34, fit: "two" });
  // 20 minutes: one line, "14:00 title".
  assert.deepEqual(of(3), { top: realPx(360), height: 14, fit: "one" });
  assert.equal(of(4).fit, "tall");
});

test("a block too short to read is a thin bar, not a bigger box", () => {
  // Half a minute, as a 30-second test profile makes them.
  const { of } = draw([timed(1, at(10), at(10, 0) + 30_000), timed(2, at(11), at(11, 10))]);
  assert.deepEqual(of(1), { top: realPx(120), height: 3, fit: "bar" });
  // Ten minutes is 8px: still a bar, drawn to scale.
  assert.equal(of(2).height, 6);
  assert.equal(of(2).fit, "bar");
});

test("a short block never reaches the event right after it", () => {
  // Two minutes (1.6px), then a class at once in the same column.
  const { segs, of } = draw([timed(1, at(10, 58), at(11)), timed(2, at(11), at(12))]);
  assert.deepEqual(
    segs.map((s) => [s.lane, s.lanes]),
    [
      [0, 1],
      [0, 1],
    ],
  );
  const a = of(1);
  const b = of(2);
  assert.ok(a.height! < 3, "shorter than a bar: there is no room for one");
  assert.ok(a.top + a.height! < b.top, `${a.top + a.height!} < ${b.top}`);
  // One minute (0.8px), back to back: nothing of it may cover the next one.
  const tight = draw([timed(1, at(10), at(10, 1)), timed(2, at(10, 1), at(11))]);
  assert.equal(tight.segs[1].lane, tight.segs[0].lane);
  assert.equal(tight.of(1).height, 0);
  assert.ok(tight.of(1).top + tight.of(1).height! <= tight.of(2).top);
});

test("markers get a top but no height of their own", () => {
  const { of } = draw([timed(1, at(17), at(17))]);
  assert.deepEqual(of(1), { top: realPx(540), height: null, fit: null });
});

test("lanes are the ones the layout chose", () => {
  const events = [timed(1, at(9), at(11)), timed(2, at(10), at(12))];
  const before = timedSegments(events, MONDAY).map((s) => [s.lane, s.lanes, s.startMin, s.endMin]);
  const { segs } = draw(events);
  assert.deepEqual(
    segs.map((s) => [s.lane, s.lanes, s.startMin, s.endMin]),
    before,
  );
});

/** A small seeded generator, so a failure can be repeated. */
function random(seed: number) {
  let x = seed >>> 0;
  return () => {
    x = (x * 1_664_525 + 1_013_904_223) >>> 0;
    return x / 2 ** 32;
  };
}

function overlapSide(a: Segment<ShownEvent>, b: Segment<ShownEvent>) {
  return a.lane / a.lanes < (b.lane + 1) / b.lanes && b.lane / b.lanes < (a.lane + 1) / a.lanes;
}

test("in a busy random week no box is drawn over another, and real blocks keep their size", () => {
  for (let seed = 1; seed <= 200; seed++) {
    const r = random(seed);
    const events: ShownEvent[] = [];
    for (let id = 0; id < 30; id++) {
      const day = Math.floor(r() * 7);
      const start = at(8, 0, day) + Math.floor(r() * 12 * 60) * 60_000;
      // Lengths from 0 (a marker) and seconds up to three hours.
      const pick = r();
      const len =
        pick < 0.1
          ? 0
          : pick < 0.3
            ? Math.floor(r() * 120) * 1_000
            : Math.floor(r() * 180) * 60_000;
      events.push(timed(id, start, start + len));
    }
    const { segs, drawn } = draw(events);
    segs.forEach((a, i) => {
      if (a.point) return;
      const box = drawn[i];
      const real = realPx(a.endMin - a.startMin);
      if (real >= 5)
        assert.equal(box.height, real - 2, `seed ${seed}: block ${a.event.id} kept to scale`);
      assert.ok(box.height! >= 0);
      segs.forEach((b, j) => {
        if (i === j || a.day !== b.day || b.startMin < a.startMin || !overlapSide(a, b)) return;
        assert.ok(
          box.top + box.height! < drawn[j].top,
          `seed ${seed}: ${a.event.id} drawn over ${b.event.id}`,
        );
      });
    });
  }
});

test("the stylesheet uses the sizes the heights were worked out for", () => {
  const css = readFileSync(new URL("../src/calendar.css", import.meta.url), "utf8");
  const rule = (selector: string) => {
    const start = css.indexOf(`${selector} {`);
    assert.ok(start >= 0, `${selector} is in calendar.css`);
    return css.slice(start, css.indexOf("}", start));
  };
  assert.match(rule("button.ev"), /font-size: 12px;/);
  assert.match(rule("button.ev.plan"), /font-size: 12px;/);
  assert.match(rule("button.ev.plan,\n.swatch.plan"), /border: 1px /);
  assert.match(
    rule("button.ev.fit-tall,\nbutton.ev.fit-two"),
    /padding: 1px 6px;\s+line-height: 1\.2;/,
  );
  assert.match(rule("button.ev.fit-one"), /padding: 0 6px;\s+line-height: 12px;/);
  assert.match(css, /\.ev-block \{\s+container-type: inline-size;/);
  // The very narrow rule must outrank the one that shows the start time.
  assert.match(
    css,
    /@container \(max-width: 48px\) \{\s+\.ev-time,\s+button\.ev\.fit-one \.ev-clock \{\s+display: none;/,
  );
  // Narrow columns hide the extras first.
  assert.match(
    css,
    /@container \(max-width: 90px\) \{\s+\.ev-rounds,\s+\.ev-where \{\s+display: none;/,
  );
});
