import "./overlay.css";

export interface Overlay {
  panel: HTMLElement;
  close(): void;
}

let open: Overlay | null = null;

/** A centred floating panel over a soft backdrop; Escape or a click outside closes it. */
export function openOverlay(className: string, onClose?: () => void): Overlay {
  open?.close();
  const returnFocus = document.activeElement as HTMLElement | null;
  const backdrop = document.createElement("div");
  backdrop.className = "overlay-backdrop";
  const panel = document.createElement("div");
  panel.className = `overlay-panel ${className}`;
  panel.setAttribute("role", "dialog");
  panel.setAttribute("aria-modal", "true");
  backdrop.append(panel);

  const overlay: Overlay = {
    panel,
    close() {
      if (open !== overlay) return;
      open = null;
      backdrop.remove();
      document.removeEventListener("keydown", escape, true);
      onClose?.();
      if (returnFocus?.isConnected) returnFocus.focus();
    },
  };
  const escape = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      overlay.close();
    }
  };
  backdrop.addEventListener("mousedown", (event) => {
    if (event.target === backdrop) overlay.close();
  });
  document.addEventListener("keydown", escape, true);
  document.body.append(backdrop);
  open = overlay;
  return overlay;
}

export function closeOverlay() {
  open?.close();
}

export function svgIcon(markup: string, className = "overlay-icon"): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add(className);
  svg.innerHTML = markup;
  return svg;
}

/** `text` with the characters at `positions` wrapped in <mark>. */
export function highlighted(text: string, positions: number[]): DocumentFragment {
  const fragment = document.createDocumentFragment();
  const marked = new Set(positions);
  let run = "";
  let runMarked = false;
  const flush = () => {
    if (!run) return;
    if (runMarked) {
      const mark = document.createElement("mark");
      mark.textContent = run;
      fragment.append(mark);
    } else {
      fragment.append(run);
    }
    run = "";
  };
  for (let i = 0; i < text.length; i++) {
    const isMarked = marked.has(i);
    if (isMarked !== runMarked) {
      flush();
      runMarked = isMarked;
    }
    run += text[i];
  }
  flush();
  return fragment;
}

export const ICONS = {
  search: '<circle cx="7" cy="7" r="4.2" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="m10.2 10.2 3.3 3.3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>',
  file: '<path d="M4 2.5h5l3 3v8H4Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M6 8h4M6 10.5h4" stroke="currentColor" stroke-width="1.1" stroke-linecap="round"/>',
  section: '<path d="M3 4h10M3 8h7M3 12h9" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>',
  label: '<path d="M2.5 3.5h6l5 4.5-5 4.5h-6Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><circle cx="5.5" cy="8" r="1" fill="currentColor"/>',
  figure: '<rect x="2.5" y="3.5" width="11" height="9" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="m4 11 2.8-3 2 2 1.4-1.4L12 11" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round"/>',
  table: '<rect x="2.5" y="3.5" width="11" height="9" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M2.5 7h11M7 7v5.5" stroke="currentColor" stroke-width="1.1"/>',
  command: '<path d="M4 5.5 7 8l-3 2.5M8.5 11h4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>',
  project: '<path d="M2 4.5c0-.8.7-1.5 1.5-1.5h2.8l1.4 1.5h4.8c.8 0 1.5.7 1.5 1.5v5.5c0 .8-.7 1.5-1.5 1.5h-9c-.8 0-1.5-.7-1.5-1.5Z" fill="none" stroke="currentColor" stroke-width="1.2"/>',
};
