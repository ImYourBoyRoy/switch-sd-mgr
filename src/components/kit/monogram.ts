// ./src/components/kit/monogram.ts
/**
 * The picture of a thing that has none: a coloured tile with its initials. The colour is one of six chosen by the name (the same name always gets
 * the same colour, so a list does not flicker or reshuffle), and every pair is contrast-checked in both themes (`--mono-N-bg` and `--mono-N-fg`).
 */
export const MONO_COUNT = 6;

/** A small stable hash of a name (FNV-1a), so the same name always gets the same tile. */
function hash(text: string): number {
  let h = 2166136261;
  for (let i = 0; i < text.length; i += 1) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

/** Which of the six colours (1 to 6) a name gets. Case and spacing do not change it. */
export function monoIndex(name: string): number {
  return (hash(name.trim().toLowerCase().replace(/\s+/g, " ")) % MONO_COUNT) + 1;
}

/** One or two capital letters: the first letters of the first two words ("Castle Builders" is "CB"), or the first two letters of one word ("Hekate" is "HE"). */
export function initials(name: string): string {
  const words = name
    .trim()
    .split(/[\s_\-.]+/)
    .map((word) => Array.from(word.replace(/[^\p{L}\p{N}]/gu, "")))
    .filter((letters) => letters.length > 0);
  if (words.length === 0) return "?";
  if (words.length === 1) return words[0].slice(0, 2).join("").toUpperCase();
  return (words[0][0] + words[1][0]).toUpperCase();
}
