import { invoke } from "@tauri-apps/api/core";

window.addEventListener("DOMContentLoaded", () => {
  const btn = document.querySelector<HTMLButtonElement>("#ping-btn");
  const msg = document.querySelector<HTMLElement>("#ping-msg");
  btn?.addEventListener("click", async () => {
    if (!msg) return;
    try {
      // textContent only: never render IPC/user data as HTML (see threat model).
      msg.textContent = await invoke<string>("ping");
    } catch (err) {
      msg.textContent = `IPC error: ${String(err)}`;
    }
  });
});
