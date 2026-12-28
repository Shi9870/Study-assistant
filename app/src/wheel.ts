// A wheel picker like the iPhone's: the chosen value in the middle, its
// neighbours above and below, and no end, since after the last value comes
// the first again. Turn it with the mouse wheel, a vertical drag, a click on
// a neighbour, or the arrow keys (Page Up / Page Down move further).

/** `i` brought into 0..n-1, wrapping both ways. */
export function wrapIndex(i: number, n: number): number {
  return ((i % n) + n) % n;
}

/** The indices shown, from the top: `radius` above, the chosen one, `radius` below. */
export function visibleIndices(index: number, n: number, radius: number): number[] {
  return Array.from({ length: 2 * radius + 1 }, (_, k) => wrapIndex(index + k - radius, n));
}

/** Rows moved by a drag of `dy` pixels (down = earlier values, like a real wheel). */
export function dragSteps(dy: number, rowHeight: number): number {
  return 0 - Math.trunc(dy / rowHeight); // never -0
}

const ROW = 28; // px, matches .wheel-row in blocking.css
const RADIUS = 1;

export type Wheel = { el: HTMLElement; set: (index: number) => void };

/**
 * `labels` are the values in order; `onPick` gets the new index and returns
 * false to refuse it (the wheel then stays where it was).
 */
export function makeWheel(
  labels: string[],
  index: number,
  name: string,
  onPick: (i: number) => boolean,
): Wheel {
  const n = labels.length;
  const el = document.createElement("div");
  el.className = "wheel";
  el.tabIndex = 0;
  el.setAttribute("role", "spinbutton");
  el.setAttribute("aria-label", name);

  const draw = () => {
    el.replaceChildren(
      ...visibleIndices(index, n, RADIUS).map((i, k) => {
        const row = document.createElement("div");
        row.className = k === RADIUS ? "wheel-row chosen" : "wheel-row";
        row.textContent = labels[i];
        return row;
      }),
    );
    el.setAttribute("aria-valuenow", String(index));
    el.setAttribute("aria-valuetext", labels[index]);
  };
  const turn = (steps: number) => {
    if (steps === 0) return;
    const next = wrapIndex(index + steps, n);
    if (!onPick(next)) return;
    index = next;
    draw();
  };

  el.addEventListener(
    "wheel",
    (e) => {
      e.preventDefault();
      turn(Math.sign(e.deltaY));
    },
    { passive: false },
  );
  el.addEventListener("keydown", (e) => {
    const steps =
      e.key === "ArrowDown"
        ? 1
        : e.key === "ArrowUp"
          ? -1
          : e.key === "PageDown"
            ? 3
            : e.key === "PageUp"
              ? -3
              : 0;
    if (!steps) return;
    e.preventDefault();
    turn(steps);
  });
  let drag: { y: number; done: number } | null = null;
  el.addEventListener("pointerdown", (e) => {
    drag = { y: e.clientY, done: 0 };
    el.setPointerCapture(e.pointerId);
  });
  el.addEventListener("pointermove", (e) => {
    if (!drag || !el.hasPointerCapture(e.pointerId)) return;
    const steps = dragSteps(e.clientY - drag.y, ROW);
    turn(steps - drag.done);
    drag.done = steps;
  });
  el.addEventListener("pointerup", (e) => {
    // A press that did not move is a click: on a neighbour, turn to it.
    if (drag && drag.done === 0 && Math.abs(e.clientY - drag.y) < 4) {
      const row = Math.floor((e.clientY - el.getBoundingClientRect().top) / ROW);
      turn(Math.max(-RADIUS, Math.min(RADIUS, row - RADIUS)));
    }
    drag = null;
  });
  el.addEventListener("pointercancel", () => (drag = null));

  draw();
  return {
    el,
    set: (i: number) => {
      index = wrapIndex(i, n);
      draw();
    },
  };
}
