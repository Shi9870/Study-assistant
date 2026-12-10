// 防呆: a control that cannot be used right now says why, instead of only
// greying out. It looks disabled, hovering shows the reason, and a click
// says it (in a toast or a line nearby) without running the control's action.

type Target = {
  addEventListener(type: "click", fn: (e: Event) => void, capture: boolean): void;
  setAttribute(name: string, value: string): void;
  removeAttribute(name: string): void;
  classList: { toggle(name: string, on: boolean): unknown };
  title: string;
  dataset: Record<string, string | undefined>;
};

const reasons = new WeakMap<Target, string>();
const sayers = new WeakMap<Target, (reason: string) => void>();

/** `reason` null makes the control usable again. */
export function setBlocked(el: Target, reason: string | null, say: (reason: string) => void) {
  if (!sayers.has(el)) {
    el.dataset.title = el.title; // the control's own tooltip, put back when usable
    // Capture: at the control itself this runs before its own click handler.
    el.addEventListener(
      "click",
      (e) => {
        const why = reasons.get(el);
        if (!why) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        sayers.get(el)?.(why);
      },
      true,
    );
  }
  sayers.set(el, say);
  if (reason) {
    reasons.set(el, reason);
    el.setAttribute("aria-disabled", "true");
    el.title = reason;
  } else {
    reasons.delete(el);
    el.removeAttribute("aria-disabled");
    el.title = el.dataset.title ?? "";
  }
  el.classList.toggle("unusable", !!reason);
}
