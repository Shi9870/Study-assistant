// The page blocked sites are sent to. Everything comes from its own address
// (set by the rules) and is shown with textContent.
export {};

const q = new URLSearchParams(location.search);
const focus = q.get("f") === "1";
const hours = q.get("h") === "1";

const reason =
  focus && hours
    ? "專注中，而且現在不在它的開放時段。"
    : focus
      ? "專注中，這個網站已封鎖。這一輪結束後就能開啟。"
      : hours
        ? "現在不在它的開放時段。"
        : "";

document.getElementById("reason")!.textContent = reason;
document.getElementById("domain")!.textContent = q.get("d") ?? "";
