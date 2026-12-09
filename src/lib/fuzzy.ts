// ./src/lib/fuzzy.ts
/**
 * Small fuzzy matcher for the command palette. Pure and dependency free (adapted from NXVault's matcher).
 *
 * A needle matches a haystack when its characters appear in order (a subsequence). Scores favour a contiguous hit, a hit at the start of a word and a
 * short haystack, so "ba" finds "Backups" before "Boot menu and Backups". Both sides must already be normalised (see `normalize`).
 */

const PLAIN_ASCII = /^[\t\n\r\u0020-\u007e]*$/;

/** Lower case, and accents folded away for anything that is not plain ASCII ("Música" matches "musica"). */
export function normalize(value: string): string {
  if (PLAIN_ASCII.test(value)) return value.toLowerCase();
  return value.toLocaleLowerCase().normalize("NFKD").replace(/[\u0300-\u036f]/g, "");
}

const isBoundary = (text: string, index: number) =>
  index === 0 || !/[a-z0-9]/.test(text[index - 1]);

function subsequenceScore(
  needle: string,
  haystack: string,
  from: number,
): number | null {
  let score = 200;
  let cursor = from;
  let previous = -2;
  for (const char of needle) {
    const found = haystack.indexOf(char, cursor);
    if (found < 0) return null;
    if (found === previous + 1) score += 24;
    else score -= Math.min(found - Math.max(previous, from), 12);
    if (isBoundary(haystack, found)) score += 18;
    previous = found;
    cursor = found + 1;
  }
  return score - (haystack.length - needle.length) * 0.25;
}

/** Score one word against one text; null when it does not match. Higher is better. */
export function fuzzyScore(needle: string, haystack: string): number | null {
  if (!needle) return 0;
  if (needle.length > haystack.length) return null;
  const at = haystack.indexOf(needle);
  if (at >= 0) {
    // A literal hit: the start beats the start of a word beats the middle of a word.
    const placement = at === 0 ? 400 : isBoundary(haystack, at) ? 250 : 100;
    return (
      1000 +
      placement -
      Math.min(at, 60) -
      (haystack.length - needle.length) * 0.5
    );
  }
  let best: number | null = null;
  let start = haystack.indexOf(needle[0]);
  for (let tries = 0; start >= 0 && tries < 6; tries += 1) {
    const score = subsequenceScore(needle, haystack, start);
    if (score !== null && (best === null || score > best)) best = score;
    start = haystack.indexOf(needle[0], start + 1);
  }
  return best;
}

export interface SearchField {
  text: string;
  /** Multiplies the score, so a title outranks the words that only describe it. */
  weight: number;
  /** A fuzzy field may match a subsequence; the rest must contain the word as written. */
  fuzzy: boolean;
}

/** Score a whole query (several words, all required) against weighted fields. Each word counts its best field. Null when any word matches nothing. */
export function scoreQuery(
  tokens: string[],
  fields: SearchField[],
): number | null {
  let total = 0;
  for (const token of tokens) {
    let best: number | null = null;
    for (const field of fields) {
      const score = field.fuzzy
        ? fuzzyScore(token, field.text)
        : field.text.includes(token)
          ? 600 - Math.min(field.text.indexOf(token), 60)
          : null;
      if (score !== null && (best === null || score * field.weight > best))
        best = score * field.weight;
    }
    if (best === null) return null;
    total += best;
  }
  return total;
}

export function tokenize(query: string): string[] {
  return normalize(query).split(/\s+/).filter(Boolean);
}

/** Rank items by score, best first, ties in the original order. `total` counts every match. */
export function rank<T>(
  items: readonly T[],
  tokens: string[],
  fieldsOf: (item: T) => SearchField[],
  limit: number,
): { items: T[]; total: number } {
  const scored: { item: T; score: number; order: number }[] = [];
  items.forEach((item, order) => {
    const score = scoreQuery(tokens, fieldsOf(item));
    if (score !== null) scored.push({ item, score, order });
  });
  scored.sort(
    (left, right) => right.score - left.score || left.order - right.order,
  );
  return {
    items: scored.slice(0, limit).map((entry) => entry.item),
    total: scored.length,
  };
}
