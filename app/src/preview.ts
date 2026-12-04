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
let latest: { pdf: Uint8Array; prints: string[] } | null = null;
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

/** The fingerprint of each page on screen, as the typesetter reported it. */
let shownPrints: string[] = [];

/**
 * Shows `pdf`, redrawing only pages whose fingerprint differs from the one on screen, or every
 * page when `everything` is set. A partial result leaves the old pages after its last one in place.
 */
async function render(pdf: Uint8Array, prints: string[], partial = false, everything = false) {
  const doc = await pdfjs.getDocument({ data: pdf.slice() }).promise;
  const old = Array.from(pagesEl.children);
  const keep = (i: number) => !everything && old[i] !== undefined && prints[i] !== undefined && shownPrints[i] === prints[i];
  const pages = await Promise.all(
    Array.from({ length: doc.numPages }, (_, i) => (keep(i) ? old[i] : renderPage(doc, i + 1))),
  );
  const tail = partial ? old.slice(doc.numPages) : [];
  if (pages.some((page, i) => page !== old[i]) || tail.length !== old.length - doc.numPages) {
    pagesEl.replaceChildren(...pages, ...tail);
  }
  shownPrints = [...prints.slice(0, doc.numPages), ...(partial ? shownPrints.slice(doc.numPages) : [])];
  await doc.destroy();
}

interface Pending {
  pdf: Uint8Array;
  prints: string[];
  partial: boolean;
  everything: boolean;
}

let pending: Pending | null = null;
let drawing: Promise<void> | null = null;

/** Draws the newest result; results that arrive while one is drawing replace each other, so only the last is drawn. */
export function showPdf(pdf: Uint8Array, prints: string[], partial = false): Promise<void> {
  if (!partial) latest = { pdf, prints };
  return draw({ pdf, prints, partial, everything: pending?.everything ?? false });
}

/** Redraws every page of the newest result, after a zoom or resize. */
function redrawAll() {
  if (latest) void draw({ ...latest, partial: false, everything: true });
}

function draw(next: Pending): Promise<void> {
  pending = next;
  drawing ??= (async () => {
    while (pending) {
      const job = pending;
      pending = null;
      await render(job.pdf, job.prints, job.partial, job.everything).catch(() => {});
    }
    drawing = null;
  })();
  return drawing;
}

export function resetPreview() {
  shownPrints = [];
  pagesEl.replaceChildren();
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
    redrawAll();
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
    rerender = window.setTimeout(redrawAll, 120);
  }).observe(desk);
}
