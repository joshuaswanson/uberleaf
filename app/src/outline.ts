export type EntryKind = "part" | "chapter" | "section" | "subsection" | "subsubsection" | "paragraph" | "figure" | "table";

export interface OutlineEntry {
  kind: EntryKind;
  level: number;
  title: string;
  path: string;
  from: number;
}

export interface Label {
  key: string;
  path: string;
  from: number;
  context: string;
}

export interface Outline {
  entries: OutlineEntry[];
  labels: Label[];
  /** For each file reached from the root, how many entries come before its first line. */
  starts: Map<string, number>;
}

const LEVELS: Record<string, number> = {
  part: 0,
  chapter: 1,
  section: 2,
  subsection: 3,
  subsubsection: 4,
  paragraph: 5,
};

/** Replaces comments with spaces so offsets stay valid. */
function blankComments(text: string): string {
  return text.replace(/(^|[^\\])(%[^\n]*)/g, (_, before: string, comment: string) => before + " ".repeat(comment.length));
}

/** The brace group starting at `open` (which must be `{`), or null if unbalanced. */
function group(text: string, open: number): { inner: string; end: number } | null {
  if (text[open] !== "{") return null;
  let depth = 0;
  for (let i = open; i < text.length; i++) {
    const ch = text[i];
    if (ch === "\\") {
      i++;
      continue;
    }
    if (ch === "{") depth++;
    else if (ch === "}" && --depth === 0) return { inner: text.slice(open + 1, i), end: i + 1 };
  }
  return null;
}

/** Skips spaces, a `*` and an optional `[...]` argument after a command name. */
function argumentStart(text: string, at: number): number {
  let i = at;
  while (text[i] === " ") i++;
  if (text[i] === "*") i++;
  while (text[i] === " ") i++;
  if (text[i] === "[") {
    let depth = 0;
    for (; i < text.length; i++) {
      if (text[i] === "[") depth++;
      else if (text[i] === "]" && --depth === 0) {
        i++;
        break;
      }
    }
  }
  while (text[i] === " " || text[i] === "\n") i++;
  return i;
}

/** A readable version of a LaTeX title: commands dropped, their text kept. */
export function plainTitle(tex: string): string {
  return tex
    .replace(/\\(?:label|ref|cite[a-z]*|footnote|index)\s*(\[[^\]]*\])?\{[^{}]*\}/g, "")
    .replace(/\\\\/g, " ")
    .replace(/\\[a-zA-Z@]+\*?/g, "")
    .replace(/\\(.)/g, "$1")
    .replace(/[{}$]/g, "")
    .replace(/~/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

function resolve(files: Map<string, string>, name: string, from: string): string | null {
  const clean = name.trim().replace(/^\.\//, "");
  const dir = from.includes("/") ? from.slice(0, from.lastIndexOf("/") + 1) : "";
  for (const candidate of [clean, `${clean}.tex`, `${dir}${clean}`, `${dir}${clean}.tex`]) {
    if (files.has(candidate)) return candidate;
  }
  return null;
}

const TOKEN =
  /\\(part|chapter|section|subsection|subsubsection|paragraph|input|include|subfile|caption|label)(?![a-zA-Z@])|\\begin\s*\{(figure|table)\*?\}|\\end\s*\{(figure|table)\*?\}/g;

/**
 * Builds the document outline by reading the root file and following `\input`, `\include`
 * and `\subfile` into other project files in the order LaTeX would read them.
 */
export function parseOutline(files: Map<string, string>, root: string): Outline {
  const entries: OutlineEntry[] = [];
  const labels: Label[] = [];
  const starts = new Map<string, number>();
  const visiting = new Set<string>();

  const walk = (path: string) => {
    if (visiting.has(path) || !files.has(path)) return;
    visiting.add(path);
    if (!starts.has(path)) starts.set(path, entries.length);
    const original = files.get(path)!;
    const text = blankComments(original);
    let float: OutlineEntry | null = null;
    for (const match of text.matchAll(TOKEN)) {
      const at = match.index!;
      const [, command, beginFloat, endFloat] = match;
      if (beginFloat) {
        float = { kind: beginFloat as EntryKind, level: 6, title: beginFloat === "figure" ? "Figure" : "Table", path, from: at };
        entries.push(float);
        continue;
      }
      if (endFloat) {
        float = null;
        continue;
      }
      const start = argumentStart(text, at + match[0].length);
      const argument = group(text, start);
      if (!argument) continue;
      if (command === "input" || command === "include" || command === "subfile") {
        const child = resolve(files, argument.inner, path);
        if (child) walk(child);
      } else if (command === "caption") {
        if (float) float.title = plainTitle(argument.inner) || float.title;
      } else if (command === "label") {
        const lineStart = original.lastIndexOf("\n", at) + 1;
        const lineEnd = original.indexOf("\n", at);
        labels.push({
          key: argument.inner.trim(),
          path,
          from: at,
          context: original.slice(lineStart, lineEnd < 0 ? undefined : lineEnd).trim(),
        });
      } else {
        entries.push({ kind: command as EntryKind, level: LEVELS[command], title: plainTitle(argument.inner), path, from: at });
      }
    }
    visiting.delete(path);
  };

  walk(root);
  return { entries, labels, starts };
}

/** The entry the cursor is in: the last one at or before it, counting entries from earlier files. */
export function activeEntry(outline: Outline, path: string, cursor: number): number {
  let active = -1;
  for (let i = 0; i < outline.entries.length; i++) {
    const entry = outline.entries[i];
    if (entry.path === path && entry.from <= cursor && entry.level < 6) active = i;
  }
  if (active >= 0) return active;
  const start = outline.starts.get(path);
  if (start === undefined) return -1;
  for (let i = start - 1; i >= 0; i--) if (outline.entries[i].level < 6) return i;
  return -1;
}
