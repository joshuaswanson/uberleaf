import * as pdfjs from "pdfjs-dist";
import pdfWorker from "pdfjs-dist/build/pdf.worker.min.mjs?url";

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

async function renderPage(doc: pdfjs.PDFDocumentProxy, number: number): Promise<HTMLCanvasElement> {
  const page = await doc.getPage(number);
  const base = page.getViewport({ scale: 1 });
  const ratio = window.devicePixelRatio || 1;
  const viewport = page.getViewport({ scale: (pageWidth() / base.width) * ratio });
  const canvas = document.createElement("canvas");
  canvas.className = "page";
  canvas.width = Math.floor(viewport.width);
  canvas.height = Math.floor(viewport.height);
  canvas.style.width = `${viewport.width / ratio}px`;
  canvas.style.height = `${viewport.height / ratio}px`;
  canvas.setAttribute("aria-label", `Page ${number}`);
  await page.render({ canvasContext: canvas.getContext("2d")!, viewport }).promise;
  return canvas;
}

async function render(pdf: Uint8Array, firstChanged: number) {
  const doc = await pdfjs.getDocument({ data: pdf.slice() }).promise;
  const fresh = await Promise.all(
    Array.from({ length: Math.max(doc.numPages - firstChanged + 1, 0) }, (_, i) => renderPage(doc, firstChanged + i)),
  );
  const kept = Array.from(pagesEl.children).slice(0, firstChanged - 1);
  pagesEl.replaceChildren(...kept, ...fresh);
  shownPages = doc.numPages;
  await doc.destroy();
}

/** Pages up to the one typesetting resumed after are unchanged, so only later ones are redrawn. */
export async function showPdf(pdf: Uint8Array, resumedAfter: number) {
  latest = pdf;
  await render(pdf, shownPages === 0 ? 1 : resumedAfter + 1);
}

export function resetPreview() {
  shownPages = 0;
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
  for (const canvas of pagesEl.querySelectorAll<HTMLCanvasElement>("canvas")) {
    canvas.style.width = `${parseFloat(canvas.style.width) * factor}px`;
    canvas.style.height = `${parseFloat(canvas.style.height) * factor}px`;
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
