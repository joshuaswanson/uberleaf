import { invoke } from "@tauri-apps/api/core";

/** A source position reported by the engine; columns count UTF-8 bytes from the start of the line. */
export interface EngineSpot {
  file: string;
  line: number;
  column: number | null;
  firstColumn: number | null;
  lastColumn: number | null;
}

interface PageSpot {
  page: number;
  left: number;
  right: number;
  bottom: number;
  top: number;
}

const desk = document.getElementById("desk")!;

const FOLLOW_PAUSE_AFTER_MANUAL_SCROLL = 2500;
let manualScrollAt = 0;
for (const kind of ["wheel", "mousedown", "touchstart", "gesturestart", "keydown"]) {
  desk.addEventListener(kind, () => (manualScrollAt = performance.now()), { passive: true });
}

function pageBox(page: HTMLElement) {
  return { width: Number(page.dataset.width), height: Number(page.dataset.height) };
}

/** Asks the engine which source line produced the text under a click in the preview. */
export async function sourceAtClick(event: MouseEvent): Promise<EngineSpot | null> {
  const page = (event.target as Element | null)?.closest<HTMLElement>(".page");
  if (!page?.dataset.page) return null;
  const rect = page.getBoundingClientRect();
  const { width, height } = pageBox(page);
  const x = ((event.clientX - rect.left) / rect.width) * width;
  const y = height - ((event.clientY - rect.top) / rect.height) * height;
  return invoke<EngineSpot | null>("sync_to_source", { page: Number(page.dataset.page), x, y });
}

/** The string index in `line` of a UTF-8 byte offset into it. */
export function indexOfByte(line: string, byte: number): number {
  let bytes = 0;
  let index = 0;
  for (const char of line) {
    if (bytes >= byte) break;
    const code = char.codePointAt(0)!;
    bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
    index += char.length;
  }
  return index;
}

/** The UTF-8 byte offset of string index `index` in `line`. */
export function byteOfIndex(line: string, index: number): number {
  return new TextEncoder().encode(line.slice(0, index)).length;
}

/**
 * The word nearest to `column` on a source line, preferring one equal to `word` (the word
 * clicked in the PDF), as offsets within the line.
 */
export function wordOnLine(line: string, column: number, word: string | null): { from: number; to: number } | null {
  const words = Array.from(line.matchAll(/\p{L}[\p{L}\p{N}'’]*|\p{N}+/gu)).map((m) => ({
    from: m.index!,
    to: m.index! + m[0].length,
    text: m[0].toLowerCase(),
  }));
  if (words.length === 0) return null;
  const distance = (w: { from: number; to: number }) => (column < w.from ? w.from - column : column > w.to ? column - w.to : 0);
  const wanted = word?.toLowerCase();
  const matching = wanted ? words.filter((w) => w.text === wanted || (wanted.length > 3 && (w.text.startsWith(wanted) || w.text.endsWith(wanted)))) : [];
  const pool = matching.length > 0 ? matching : words;
  return pool.reduce((best, w) => (distance(w) < distance(best) ? w : best));
}

function mark(page: HTMLElement, spot: PageSpot) {
  const { width, height } = pageBox(page);
  const marker = document.createElement("div");
  marker.className = "sync-mark";
  marker.style.left = `${(spot.left / width) * 100}%`;
  marker.style.top = `${((height - spot.top) / height) * 100}%`;
  marker.style.width = `${((spot.right - spot.left) / width) * 100}%`;
  marker.style.height = `${((spot.top - spot.bottom) / height) * 100}%`;
  page.append(marker);
  marker.addEventListener("animationend", () => marker.remove());
}

/**
 * Scrolls the preview to where a source position was typeset. "jump" always scrolls and marks
 * the spot; "follow" only scrolls when the spot is out of view and the reader hasn't just
 * scrolled the preview themselves.
 */
export async function revealInPdf(file: string, line: number, column: number | null, mode: "jump" | "follow"): Promise<boolean> {
  if (mode === "follow" && performance.now() - manualScrollAt < FOLLOW_PAUSE_AFTER_MANUAL_SCROLL) return false;
  const spot = await invoke<PageSpot | null>("sync_to_pdf", { file, line, column });
  if (!spot) return false;
  const page = desk.querySelector<HTMLElement>(`.page[data-page="${spot.page}"]`);
  if (!page) return false;
  const { width, height } = pageBox(page);
  const pageRect = page.getBoundingClientRect();
  const deskRect = desk.getBoundingClientRect();
  const scaleX = pageRect.width / width;
  const scaleY = pageRect.height / height;
  const top = pageRect.top - deskRect.top + desk.scrollTop + (height - spot.top) * scaleY;
  const bottom = top + (spot.top - spot.bottom) * scaleY;
  const left = pageRect.left - deskRect.left + desk.scrollLeft + spot.left * scaleX;
  const right = left + (spot.right - spot.left) * scaleX;

  const margin = desk.clientHeight * 0.15;
  const inViewVertically = top >= desk.scrollTop + margin && bottom <= desk.scrollTop + desk.clientHeight - margin;
  const inViewHorizontally = left >= desk.scrollLeft && right <= desk.scrollLeft + desk.clientWidth;
  if (mode === "follow" && inViewVertically && inViewHorizontally) return true;

  desk.scrollTo({
    top: inViewVertically ? desk.scrollTop : (top + bottom) / 2 - desk.clientHeight / 2,
    left: inViewHorizontally ? desk.scrollLeft : (left + right) / 2 - desk.clientWidth / 2,
    behavior: "smooth",
  });
  if (mode === "jump") mark(page, spot);
  return true;
}
