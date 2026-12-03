export interface FuzzyMatch {
  score: number;
  positions: number[];
}

function isBoundary(text: string, i: number): boolean {
  if (i === 0) return true;
  const before = text[i - 1];
  const here = text[i];
  return /[\s/_\-.:\\{}]/.test(before) || (before === before.toLowerCase() && here !== here.toLowerCase());
}

/**
 * Matches `query` as a subsequence of `text`, preferring contiguous runs, word starts and
 * early matches. Returns null when some query character is missing.
 */
export function fuzzyMatch(query: string, text: string): FuzzyMatch | null {
  const q = query.toLowerCase().replace(/\s+/g, "");
  if (!q) return { score: 0, positions: [] };
  const t = text.toLowerCase();
  const positions: number[] = [];
  let score = 0;
  let from = 0;
  for (let qi = 0; qi < q.length; qi++) {
    const ch = q[qi];
    let found = -1;
    for (let i = from; i < t.length; i++) {
      if (t[i] !== ch) continue;
      if (found < 0) found = i;
      if (isBoundary(text, i) || positions[positions.length - 1] === i - 1) {
        found = i;
        break;
      }
    }
    if (found < 0) return null;
    const previous = positions[positions.length - 1];
    score += 1;
    if (previous !== undefined && found === previous + 1) score += 5;
    if (isBoundary(text, found)) score += 4;
    if (previous !== undefined) score -= Math.min(found - previous - 1, 6) * 0.4;
    positions.push(found);
    from = found + 1;
  }
  score -= positions[0] * 0.05 + text.length * 0.01;
  if (t.startsWith(q)) score += 6;
  return { score, positions };
}

export function rank<T>(query: string, items: T[], text: (item: T) => string, limit = 60): { item: T; match: FuzzyMatch }[] {
  const scored: { item: T; match: FuzzyMatch }[] = [];
  for (const item of items) {
    const match = fuzzyMatch(query, text(item));
    if (match) scored.push({ item, match });
  }
  if (query.trim()) scored.sort((a, b) => b.match.score - a.match.score);
  return scored.slice(0, limit);
}
