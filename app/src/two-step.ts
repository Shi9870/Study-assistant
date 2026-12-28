// A button that asks for a second press before it does something hard to
// undo: the first press changes its text to "再按一次確認…", the second runs
// the action. Pressing anything else (the button loses focus) or calling the
// returned function puts it back, so a press meant for one item never
// carries over to another.

export type TwoStepButton = {
  textContent: string | null;
  dataset: Record<string, string | undefined>;
  addEventListener(type: "click" | "blur", listener: () => void): void;
};

/** Wires `button`; returns a function that puts it back to its first step. */
export function twoStep(
  button: TwoStepButton,
  labels: { idle: string; armed: string },
  action: () => void | Promise<void>,
): () => void {
  const disarm = () => {
    button.dataset.armed = "";
    button.textContent = labels.idle;
  };
  button.addEventListener("click", () => {
    if (!button.dataset.armed) {
      button.dataset.armed = "1";
      button.textContent = labels.armed;
      return;
    }
    disarm();
    void action();
  });
  button.addEventListener("blur", disarm);
  return disarm;
}
