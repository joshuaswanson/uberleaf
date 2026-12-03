import * as pdfjs from "pdfjs-dist";
import pdfWorker from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import "./textlayer.css";
import { registerCommand } from "./commands";

pdfjs.GlobalWorkerOptions.workerSrc = pdfWorker;

const desk = document.getElementById("desk")!;
const pagesEl = document.getElementById("pages")!;

const MIN_ZOOM = 0.35;
const MAX_ZOOM = 5;

let zoom = 1;
let latest: Uint8Array | null = null;
let shownPages = 0;
let rerender = 0;

function pageWidth(): number {
  return Math.min(desk.clientWidth - 56, 900) * zoom;
}

/** A page is its canvas plus pdf.js's transparent text layer, which makes the text selectable. */
async function renderPage(doc: pdfjs.PDFDocumentProxy, number: number): Promise<HTMLElement> {
  const page = await doc.getPage(number);
  const base = page.getViewport({ scale: 1 });
  const scale = pageWidth() / base.width;
  const ratio = window.devicePixelRatio || 1;
  const viewport = page.getViewport({ scale });
  const container = document.createElement("div");
  container.className = "page";
  container.style.width = `${viewport.width}px`;
  container.style.height = `${viewport.height}px`;
  container.style.setProperty("--scale-factor", String(scale));
  container.setAttribute("aria-label", `Page ${number}`);
  container.dataset.page = String(number);
  container.dataset.width = String(base.width);
  container.dataset.height = String(base.height);

  const canvas = document.createElement("canvas");
  const pixels = page.getViewport({ scale: scale * ratio });
  canvas.width = Math.floor(pixels.width);
  canvas.height = Math.floor(pixels.height);
  const text = document.createElement("div");
  text.className = "textLayer";
  container.append(canvas, text);

  await Promise.all([
    page.render({ canvasContext: canvas.getContext("2d")!, viewport: pixels }).promise,
    new pdfjs.TextLayer({ textContentSource: page.streamTextContent(), container: text, viewport }).render(),
  ]);
  return container;
}

/** Redraws pages from `firstChanged` on; a partial result leaves the old pages after its last one in place. */
async function render(pdf: Uint8Array, firstChanged: number, partial = false) {
  const doc = await pdfjs.getDocument({ data: pdf.slice() }).promise;
  const fresh = await Promise.all(
    Array.from({ length: Math.max(doc.numPages - firstChanged + 1, 0) }, (_, i) => renderPage(doc, firstChanged + i)),
  );
  const old = Array.from(pagesEl.children);
  const tail = partial ? old.slice(doc.numPages) : [];
  pagesEl.replaceChildren(...old.slice(0, firstChanged - 1), ...fresh, ...tail);
  shownPages = doc.numPages;
  await doc.destroy();
}

let drawing: Promise<void> = Promise.resolve();
let drawnRun = -1;
let drawnInRun = 0;

/**
 * Pages up to the one typesetting resumed after are unchanged, and pages an earlier partial
 * result of the same run already drew are final, so only the rest are redrawn.
 */
export function showPdf(pdf: Uint8Array, resumedAfter: number, run = -1, partial = false): Promise<void> {
  drawing = drawing.then(async () => {
    const settled = run === drawnRun ? Math.max(drawnInRun, resumedAfter) : resumedAfter;
    if (!partial) latest = pdf;
    await render(pdf, shownPages === 0 ? 1 : settled + 1, partial);
    drawnRun = run;
    drawnInRun = shownPages;
  }).catch(() => {});
  return drawing;
}

export function resetPreview() {
  shownPages = 0;
  drawnRun = -1;
  desk.scrollTo(0, 0);
}

/** Scales the drawn pages at once, keeping the point under `anchor` still, then redraws them sharply. */
function setZoom(next: number, anchor = { x: desk.clientWidth / 2, y: desk.clientHeight / 2 }) {
  next = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, next));
  const factor = next / zoom;
  if (factor === 1) return;
  const contentX = desk.scrollLeft + anchor.x;
  const contentY = desk.scrollTop + anchor.y;
  zoom = next;
  for (const page of pagesEl.querySelectorAll<HTMLElement>(".page")) {
    page.style.width = `${parseFloat(page.style.width) * factor}px`;
    page.style.height = `${parseFloat(page.style.height) * factor}px`;
    page.style.setProperty("--scale-factor", String(parseFloat(page.style.getPropertyValue("--scale-factor")) * factor));
  }
  desk.scrollLeft = contentX * factor - anchor.x;
  desk.scrollTop = contentY * factor - anchor.y;
  window.clearTimeout(rerender);
  rerender = window.setTimeout(() => {
    if (latest) void render(latest, 1);
  }, 180);
}

function anchorOf(event: { clientX: number; clientY: number }) {
  const box = desk.getBoundingClientRect();
  return { x: event.clientX - box.left, y: event.clientY - box.top };
}

interface GestureEvent extends UIEvent {
  scale: number;
  clientX: number;
  clientY: number;
}

export function initPreview() {
  registerCommand({ id: "preview.zoom-in", title: "Zoom In on the Preview", shortcut: "⌘+", run: () => setZoom(zoom * 1.2) });
  registerCommand({ id: "preview.zoom-out", title: "Zoom Out of the Preview", shortcut: "⌘−", run: () => setZoom(zoom / 1.2) });
  registerCommand({ id: "preview.zoom-fit", title: "Fit the Preview to the Width", shortcut: "⌘0", run: () => setZoom(1) });
  desk.addEventListener(
    "wheel",
    (event) => {
      event.preventDefault();
      if (event.ctrlKey) {
        setZoom(zoom * Math.exp(-event.deltaY * 0.01), anchorOf(event));
      } else {
        // WebKit locks trackpad scrolling to one axis; applying both deltas allows diagonal panning.
        const unit = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 : event.deltaMode === WheelEvent.DOM_DELTA_PAGE ? desk.clientHeight : 1;
        desk.scrollBy(event.deltaX * unit, event.deltaY * unit);
      }
    },
    { passive: false },
  );

  let gestureStart = 1;
  desk.addEventListener("gesturestart", (event) => {
    event.preventDefault();
    gestureStart = zoom;
  });
  desk.addEventListener("gesturechange", (event) => {
    event.preventDefault();
    const gesture = event as GestureEvent;
    setZoom(gestureStart * gesture.scale, anchorOf(gesture));
  });
  desk.addEventListener("gestureend", (event) => event.preventDefault());

  document.addEventListener("keydown", (event) => {
    if (!event.metaKey) return;
    if (event.key === "=" || event.key === "+") setZoom(zoom * 1.2);
    else if (event.key === "-") setZoom(zoom / 1.2);
    else if (event.key === "0") setZoom(1);
    else return;
    event.preventDefault();
  });

  let width = desk.clientWidth;
  new ResizeObserver(() => {
    if (Math.abs(desk.clientWidth - width) < 2 || !latest) return;
    width = desk.clientWidth;
    window.clearTimeout(rerender);
    rerender = window.setTimeout(() => latest && void render(latest, 1), 120);
  }).observe(desk);
}
