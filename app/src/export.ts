import { invoke } from "@tauri-apps/api/core";

const DRAG_DISTANCE = 4;

/**
 * The export button saves the PDF through a save sheet when clicked and hands it to the
 * system as a file when dragged; ⌘S does the same as a click.
 */
export function initExport(documentName: () => string, report: (message: string) => void) {
  const button = document.getElementById("export") as HTMLButtonElement;

  async function save() {
    try {
      const path = await invoke<string | null>("export_pdf", { name: documentName() });
      if (path) report(`Saved ${path.split("/").pop()}`);
    } catch (error) {
      report(String(error));
    }
  }

  let press: { x: number; y: number } | null = null;
  let dragged = false;
  button.addEventListener("mousedown", (event) => {
    press = { x: event.clientX, y: event.clientY };
    dragged = false;
  });
  window.addEventListener("mousemove", (event) => {
    if (!press || dragged) return;
    if (Math.hypot(event.clientX - press.x, event.clientY - press.y) < DRAG_DISTANCE) return;
    dragged = true;
    press = null;
    invoke("drag_pdf", { name: documentName() }).catch((error) => report(String(error)));
  });
  window.addEventListener("mouseup", () => {
    press = null;
  });
  button.addEventListener("click", () => {
    if (!dragged) void save();
    dragged = false;
  });
  window.addEventListener("keydown", (event) => {
    if (event.metaKey && !event.shiftKey && event.key.toLowerCase() === "s") {
      event.preventDefault();
      void save();
    }
  });
}
