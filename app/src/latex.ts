export interface Label {
  key: string;
  path: string;
  from: number;
  kind: string;
  context: string;
}

export interface BibEntry {
  key: string;
  type: string;
  fields: Record<string, string>;
  path: string;
  from: number;
}

export interface Word {
  word: string;
  from: number;
  to: number;
}

/** Index just past the brace group starting at `open`, which must be `{`. */
export function groupEnd(text: string, open: number): number {
  let depth = 0;
  for (let i = open; i < text.length; i++) {
    const c = text[i];
    if (c === "\\") {
      i++;
    } else if (c === "{") {
      depth++;
    } else if (c === "}") {
      depth--;
      if (depth === 0) return i + 1;
    }
  }
  return text.length;
}

function skipSpaces(text: string, i: number): number {
  while (i < text.length && (text[i] === " " || text[i] === "\t" || text[i] === "\n")) i++;
  return i;
}

/** Index past `[...]` and `{...}` arguments following a command, up to `braces` brace groups. */
function skipArguments(text: string, i: number, braces: number): number {
  let seen = 0;
  for (;;) {
    const j = skipSpaces(text, i);
    if (text[j] === "[") {
      const close = text.indexOf("]", j);
      if (close < 0) return text.length;
      i = close + 1;
    } else if (text[j] === "{" && seen < braces) {
      i = groupEnd(text, j);
      seen++;
    } else if (text[j] === "*" && seen === 0) {
      i = j + 1;
    } else {
      return i;
    }
  }
}

function argument(text: string, i: number): { value: string; end: number } | null {
  const j = skipSpaces(text, i);
  if (text[j] !== "{") return null;
  const end = groupEnd(text, j);
  return { value: text.slice(j + 1, end - 1), end };
}

function plain(tex: string): string {
  return tex
    .replace(/\\(?:emph|textbf|textit|textsc|texttt|textrm|textsf|mathrm|mbox)\{([^{}]*)\}/g, "$1")
    .replace(/\\label\{[^{}]*\}/g, "")
    .replace(/~/g, " ")
    .replace(/[{}]/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

const HEADINGS = /\\(part|chapter|section|subsection|subsubsection|paragraph)\*?\s*(?:\[[^\]]*\])?\s*\{/g;

/** Every `\label`, with what it labels: the nearest heading, caption or display before it. */
export function labelsIn(path: string, text: string): Label[] {
  const labels: Label[] = [];
  for (const match of text.matchAll(/\\label\s*\{([^}]*)\}/g)) {
    const at = match.index!;
    const before = text.slice(Math.max(0, at - 1500), at);
    let kind = "label";
    let context = "";
    const caption = /\\caption\s*(?:\[[^\]]*\])?\s*\{/g;
    let last: { index: number; kind: string; open: number } | null = null;
    for (const m of before.matchAll(HEADINGS)) last = { index: m.index!, kind: m[1], open: m.index! + m[0].length - 1 };
    for (const m of before.matchAll(caption)) {
      if (!last || m.index! > last.index) last = { index: m.index!, kind: "caption", open: m.index! + m[0].length - 1 };
    }
    const env = [...before.matchAll(/\\begin\{([^}]*)\}/g)].pop();
    const closed = env && before.indexOf(`\\end{${env[1]}}`, env.index!) >= 0;
    if (env && !closed && (!last || env.index! > last.index)) {
      kind = env[1];
      context = text.slice(env.index! + env[0].length, at).trim().slice(0, 140);
    } else if (last) {
      kind = last.kind;
      context = plain(before.slice(last.open + 1, groupEnd(before, last.open) - 1));
      if (last.kind === "caption") kind = [...before.slice(0, last.index).matchAll(/\\begin\{(figure|table)\*?\}/g)].pop()?.[1] ?? "caption";
    }
    labels.push({ key: match[1].trim(), path, from: at, kind, context });
  }
  return labels;
}

function bibValue(text: string, i: number): { value: string; end: number } {
  i = skipSpaces(text, i);
  if (text[i] === "{") {
    const end = groupEnd(text, i);
    return { value: text.slice(i + 1, end - 1), end };
  }
  if (text[i] === '"') {
    let j = i + 1;
    let depth = 0;
    for (; j < text.length; j++) {
      if (text[j] === "{") depth++;
      else if (text[j] === "}") depth--;
      else if (text[j] === '"' && depth === 0) break;
    }
    return { value: text.slice(i + 1, j), end: j + 1 };
  }
  const match = /^[^,}\s]*/.exec(text.slice(i))!;
  return { value: match[0], end: i + match[0].length };
}

/** Entries of a BibTeX file, with field values stripped of their outer braces or quotes. */
export function bibEntries(path: string, text: string): BibEntry[] {
  const entries: BibEntry[] = [];
  for (const match of text.matchAll(/@(\w+)\s*\{\s*([^,\s]+)\s*,/g)) {
    const type = match[1].toLowerCase();
    if (type === "comment" || type === "string" || type === "preamble") continue;
    const open = text.indexOf("{", match.index!);
    const end = groupEnd(text, open);
    const fields: Record<string, string> = {};
    let i = match.index! + match[0].length;
    while (i < end - 1) {
      const field = /^\s*([A-Za-z][\w-]*)\s*=/.exec(text.slice(i, end));
      if (!field) break;
      let { value, end: after } = bibValue(text, i + field[0].length);
      for (;;) {
        const hash = /^\s*#/.exec(text.slice(after, end));
        if (!hash) break;
        const next = bibValue(text, after + hash[0].length);
        value += next.value;
        after = next.end;
      }
      fields[field[1].toLowerCase()] = plain(value);
      const comma = text.slice(after, end).search(/[,}]/);
      if (comma < 0) break;
      i = after + comma + 1;
    }
    entries.push({ key: match[2], type, fields, path, from: match.index! });
  }
  return entries;
}

export interface Macro {
  name: string;
  args: number;
}

export function macrosIn(text: string): Macro[] {
  const macros: Macro[] = [];
  const pattern = /\\(?:newcommand|renewcommand|providecommand|DeclareRobustCommand|DeclareMathOperator)\*?\s*\{?\\([A-Za-z@]+)\}?\s*(?:\[(\d)\])?/g;
  for (const match of text.matchAll(pattern)) macros.push({ name: match[1], args: Number(match[2] ?? 0) });
  for (const match of text.matchAll(/\\def\s*\\([A-Za-z@]+)/g)) macros.push({ name: match[1], args: 0 });
  return macros;
}

export function environmentsIn(text: string): string[] {
  const names = new Set<string>();
  for (const match of text.matchAll(/\\(?:begin|newenvironment|renewenvironment|newtheorem)\s*\{([^}]+)\}/g)) names.add(match[1]);
  return [...names];
}

const MATH_ENVIRONMENTS = new Set([
  "equation", "equation*", "align", "align*", "gather", "gather*", "multline", "multline*", "eqnarray", "eqnarray*",
  "displaymath", "math", "flalign", "flalign*", "alignat", "alignat*", "split", "tikzpicture", "verbatim", "verbatim*",
  "lstlisting", "minted", "comment", "algorithmic", "filecontents", "filecontents*",
]);

/** How many brace arguments of a command hold something other than prose. */
const NON_PROSE: Record<string, number> = {
  label: 1, ref: 1, eqref: 1, cref: 1, Cref: 1, autoref: 1, pageref: 1, nameref: 1, vref: 1,
  cite: 1, citep: 1, citet: 1, citealp: 1, citeauthor: 1, citeyear: 1, nocite: 1, parencite: 1, textcite: 1, autocite: 1,
  usepackage: 1, RequirePackage: 1, documentclass: 1, input: 1, include: 1, includeonly: 1, includegraphics: 1, subfile: 1,
  bibliography: 1, bibliographystyle: 1, addbibresource: 1, url: 1, href: 1, begin: 1, end: 1,
  newcommand: 2, renewcommand: 2, providecommand: 2, DeclareMathOperator: 2, newenvironment: 3, renewenvironment: 3,
  newtheorem: 2, def: 1, setlength: 2, addtolength: 2, setcounter: 2, addtocounter: 2, vspace: 1, hspace: 1,
  author: 1, color: 1, textcolor: 1, definecolor: 3, colorbox: 1, pagestyle: 1, thispagestyle: 1, numberwithin: 2, hypersetup: 1,
  graphicspath: 1, newcounter: 1, fontsize: 2, selectfont: 0, linespread: 1, captionsetup: 1,
  setcitestyle: 1, crefname: 3, Crefname: 3, lstset: 1, tikzset: 1, pgfplotsset: 1, geometry: 1, renewrobustcmd: 2,
  DeclareRobustCommand: 2, newif: 0, makeatletter: 0, makeatother: 0, todo: 0, icmlaffiliation: 1, icmlauthor: 1,
  icmlcorrespondingauthor: 2, icmlkeywords: 1, icmlsetsymbol: 2, affiliation: 0,
};

/**
 * The prose words of a LaTeX source: words outside commands' names and non-prose arguments,
 * math, comments, and verbatim-like environments.
 */
export function proseWords(text: string, from = 0): Word[] {
  const words: Word[] = [];
  const word = /\p{L}+(?:['’]\p{L}+)*/uy;
  let i = from;
  while (i < text.length) {
    const c = text[i];
    if (c === "%") {
      const end = text.indexOf("\n", i);
      i = end < 0 ? text.length : end + 1;
    } else if (c === "\\") {
      const name = /^[A-Za-z@]+/.exec(text.slice(i + 1, i + 40));
      if (!name) {
        const next = text[i + 1];
        if (next === "[" || next === "(") {
          const close = text.indexOf(next === "[" ? "\\]" : "\\)", i + 2);
          i = close < 0 ? text.length : close + 2;
        } else {
          i += 2;
        }
        continue;
      }
      i += 1 + name[0].length;
      if (name[0] === "begin") {
        const env = argument(text, i);
        if (env && MATH_ENVIRONMENTS.has(env.value.trim())) {
          const close = text.indexOf(`\\end{${env.value.trim()}}`, env.end);
          i = close < 0 ? text.length : close;
          continue;
        }
      }
      const skip = NON_PROSE[name[0]];
      if (skip !== undefined) i = skipArguments(text, i, skip);
    } else if (c === "$") {
      const display = text[i + 1] === "$";
      const delimiter = display ? "$$" : "$";
      let j = i + delimiter.length;
      for (; j < text.length; j++) {
        if (text[j] === "\\") j++;
        else if (text.startsWith(delimiter, j)) break;
      }
      i = j + delimiter.length;
    } else {
      word.lastIndex = i;
      const match = word.exec(text);
      if (match) {
        words.push({ word: match[0], from: i, to: i + match[0].length });
        i += match[0].length;
      } else {
        i++;
      }
    }
  }
  return words;
}

/** Where the body of a document starts: after `\begin{document}` if there is one. */
export function bodyStart(text: string): number {
  const at = text.indexOf("\\begin{document}");
  return at < 0 ? 0 : at + "\\begin{document}".length;
}

/** The project file an `\input`-style argument names, trying the `.tex` extension TeX adds. */
export function resolveInput(name: string, files: Map<string, string>): string | null {
  const clean = name.trim().replace(/^\.\//, "");
  if (files.has(clean)) return clean;
  if (files.has(`${clean}.tex`)) return `${clean}.tex`;
  return null;
}

export interface Section {
  title: string;
  level: string;
  words: number;
}

/** Words in the document body, following `\input` and `\include` into other files, split by heading. */
export function countWords(root: string, files: Map<string, string>): { total: number; sections: Section[]; perFile: Map<string, number> } {
  const sections: Section[] = [{ title: "Before the first heading", level: "", words: 0 }];
  const perFile = new Map<string, number>();
  let total = 0;
  const visit = (path: string, start: number, depth: number) => {
    const text = files.get(path);
    if (text === undefined || depth > 20) return;
    const events: { at: number; kind: "input" | "heading"; value: string; level?: string }[] = [];
    for (const m of text.matchAll(/\\(?:input|include|subfile)\s*\{([^}]*)\}/g)) {
      if (m.index! >= start && !isComment(text, m.index!)) events.push({ at: m.index!, kind: "input", value: m[1] });
    }
    for (const m of text.matchAll(HEADINGS)) {
      if (m.index! < start || isComment(text, m.index!)) continue;
      const open = m.index! + m[0].length - 1;
      events.push({ at: m.index!, kind: "heading", value: plain(text.slice(open + 1, groupEnd(text, open) - 1)), level: m[1] });
    }
    events.sort((a, b) => a.at - b.at);
    const end = text.indexOf("\\end{document}");
    const words = proseWords(end < 0 ? text : text.slice(0, end), start);
    let w = 0;
    let fileWords = 0;
    const take = (until: number) => {
      let n = 0;
      while (w < words.length && words[w].from < until) {
        const joined = w > 0 && words[w - 1].to + 1 === words[w].from && text[words[w - 1].to] === "-";
        if (!joined) n++;
        w++;
      }
      sections[sections.length - 1].words += n;
      total += n;
      fileWords += n;
    };
    for (const event of events) {
      take(event.at);
      if (event.kind === "heading") {
        sections.push({ title: event.value, level: event.level!, words: 0 });
      } else {
        perFile.set(path, (perFile.get(path) ?? 0) + fileWords);
        fileWords = 0;
        const target = resolveInput(event.value, files);
        if (target) visit(target, 0, depth + 1);
      }
    }
    take(Number.MAX_SAFE_INTEGER);
    perFile.set(path, (perFile.get(path) ?? 0) + fileWords);
  };
  visit(root, bodyStart(files.get(root) ?? ""), 0);
  return { total, sections: sections.filter((s, i) => i > 0 || s.words > 0), perFile };
}

function isComment(text: string, at: number): boolean {
  const lineStart = text.lastIndexOf("\n", at - 1) + 1;
  return /(^|[^\\])%/.test(text.slice(lineStart, at));
}
