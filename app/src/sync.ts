export interface SourceSpot {
  path: string;
  from: number;
  to: number;
}

interface Token {
  word: string;
  from: number;
  to: number;
}

const WORD = /\p{L}[\p{L}\p{N}'’]*|\p{N}+/gu;

function fold(word: string): string {
  return word.toLowerCase().replace(/[’']/g, "");
}

/** Words of a LaTeX source with their offsets, leaving out command names and comments. */
function sourceTokens(text: string): Token[] {
  const tokens: Token[] = [];
  for (const match of text.matchAll(WORD)) {
    const from = match.index!;
    if (text[from - 1] === "\\") continue;
    const lineStart = text.lastIndexOf("\n", from - 1) + 1;
    if (/(^|[^\\])%/.test(text.slice(lineStart, from))) continue;
    tokens.push({ word: fold(match[0]), from, to: from + match[0].length });
  }
  return tokens;
}

function sameWord(source: string, pdf: string): boolean {
  return source === pdf || (pdf.length > 3 && (source.startsWith(pdf) || source.endsWith(pdf)));
}

/** How many words around position `at` agree with the words around `clicked`, up to `reach` each way. */
function agreement(tokens: Token[], at: number, context: string[], clicked: number, reach: number): number {
  let score = 0;
  for (let k = 1; k <= reach; k++) {
    const s = tokens[at - k];
    const p = context[clicked - k];
    if (!s || p === undefined || !sameWord(s.word, p)) break;
    score++;
  }
  for (let k = 1; k <= reach; k++) {
    const s = tokens[at + k];
    const p = context[clicked + k];
    if (!s || p === undefined || !sameWord(s.word, p)) break;
    score++;
  }
  return score;
}

/**
 * Finds where a word clicked in the PDF comes from, by matching it and the words around it
 * against every source file. `context` is the run of words near the click and `clicked`
 * the index of the clicked word in it.
 */
export function findInSource(
  files: Map<string, string>,
  context: string[],
  clicked: number,
  prefer: string,
): SourceSpot | null {
  const words = context.map(fold);
  let best: (SourceSpot & { score: number }) | null = null;
  for (const [path, text] of files) {
    if (!/\.(tex|ltx|bib)$/i.test(path)) continue;
    const tokens = sourceTokens(text);
    for (let i = 0; i < tokens.length; i++) {
      if (!sameWord(tokens[i].word, words[clicked])) continue;
      const score = 1 + agreement(tokens, i, words, clicked, 8) + (path === prefer ? 0.5 : 0);
      if (!best || score > best.score) best = { path, from: tokens[i].from, to: tokens[i].to, score };
    }
  }
  return best && best.score >= 1.5 ? best : null;
}

/** The words around a point in a pdf.js text layer, and which of them is under the point. */
export function wordsAround(x: number, y: number): { context: string[]; clicked: number } | null {
  const range = document.caretRangeFromPoint(x, y);
  const node = range?.startContainer;
  const span = node?.parentElement;
  const layer = span?.closest(".textLayer");
  if (!range || !node || !span || !layer) return null;

  const spans = Array.from(layer.querySelectorAll("span:not(.markedContent)"));
  const index = spans.indexOf(span);
  if (index < 0) return null;
  const before = spans.slice(Math.max(0, index - 6), index).map((s) => s.textContent ?? "").join(" ");
  const own = span.textContent ?? "";
  const after = spans.slice(index + 1, index + 7).map((s) => s.textContent ?? "").join(" ");

  const head = `${before} ${own.slice(0, range.startOffset)}`;
  const text = `${head}${own.slice(range.startOffset)} ${after}`;
  const matches = Array.from(text.matchAll(WORD));
  const clicked = matches.findIndex((m) => m.index! + m[0].length >= head.length);
  if (clicked < 0) return null;
  return { context: matches.map((m) => m[0]), clicked };
}
