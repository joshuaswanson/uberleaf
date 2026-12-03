export interface SearchOptions {
  text: string;
  caseSensitive: boolean;
  wholeWord: boolean;
  regexp: boolean;
}

export interface Hit {
  from: number;
  to: number;
  line: number;
  lineText: string;
  lineFrom: number;
}

export interface FileHits {
  path: string;
  hits: Hit[];
}

const MAX_HITS = 2000;

export function searchPattern(options: SearchOptions): RegExp | null {
  if (!options.text) return null;
  let source = options.regexp ? options.text : options.text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  if (options.wholeWord) source = `(?<![\\p{L}\\p{N}_])(?:${source})(?![\\p{L}\\p{N}_])`;
  try {
    return new RegExp(source, `gmu${options.caseSensitive ? "" : "i"}`);
  } catch {
    return null;
  }
}

export function searchFiles(files: Map<string, string>, options: SearchOptions): { results: FileHits[]; total: number; capped: boolean } {
  const pattern = searchPattern(options);
  const results: FileHits[] = [];
  let total = 0;
  if (!pattern) return { results, total, capped: false };
  const paths = [...files.keys()].sort((a, b) => a.localeCompare(b));
  for (const path of paths) {
    const text = files.get(path)!;
    const hits: Hit[] = [];
    pattern.lastIndex = 0;
    let line = 1;
    let scanned = 0;
    let lineFrom = 0;
    for (let match = pattern.exec(text); match; match = pattern.exec(text)) {
      if (match[0].length === 0) {
        pattern.lastIndex++;
        continue;
      }
      for (; scanned < match.index; scanned++) {
        if (text.charCodeAt(scanned) === 10) {
          line++;
          lineFrom = scanned + 1;
        }
      }
      const lineEnd = text.indexOf("\n", match.index);
      hits.push({
        from: match.index,
        to: match.index + match[0].length,
        line,
        lineText: text.slice(lineFrom, lineEnd < 0 ? undefined : lineEnd),
        lineFrom,
      });
      if (++total >= MAX_HITS) break;
    }
    if (hits.length) results.push({ path, hits });
    if (total >= MAX_HITS) return { results, total, capped: true };
  }
  return { results, total, capped: false };
}

/** Each file's text after replacing every match; only files that change are returned. */
export function replaceInFiles(files: Map<string, string>, options: SearchOptions, replacement: string): Map<string, string> {
  const pattern = searchPattern(options);
  const changed = new Map<string, string>();
  if (!pattern) return changed;
  for (const [path, text] of files) {
    pattern.lastIndex = 0;
    const next = options.regexp ? text.replace(pattern, replacement) : text.replace(pattern, () => replacement);
    if (next !== text) changed.set(path, next);
  }
  return changed;
}
