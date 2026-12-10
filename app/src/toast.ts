// A short message that shows for a moment and goes away by itself, with no
// button to press. A new message replaces the one showing and restarts the
// clock.

export type ToastTarget = { textContent: string; hidden: boolean | string };
type Timers = {
  set: (fn: () => void, ms: number) => unknown;
  clear: (handle: unknown) => void;
};

const browserTimers: Timers = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
};

export const TOAST_MS = 2500;

export function makeToast(el: ToastTarget, ms = TOAST_MS, timers: Timers = browserTimers) {
  let handle: unknown;
  return (message: string) => {
    if (handle !== undefined) timers.clear(handle);
    el.textContent = message;
    el.hidden = false;
    handle = timers.set(() => {
      el.hidden = true;
      handle = undefined;
    }, ms);
  };
}
