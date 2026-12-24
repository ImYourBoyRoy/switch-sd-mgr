// ./src/components/kit/artTile.tsx
/**
 * The picture of a game, an app or a boot entry that has none of its own: a generated tile, never a flat placeholder.
 * The colour comes from the name (the same name always gets the same one, so a list never changes colour between visits) out of the six theme-aware
 * series tokens, and the face is the first letter of the name or, for a thing that is not an app (Atmosphere, Hekate), a glyph. Nothing is drawn from the network
 * and no colour literal is written here: the tile is styled by `art.css` from `data-tone`. The name is always written next to the tile, so it is decorative.
 * (Owner direction 2026-12-20: "all graphics premium"; it replaces the neutral glyph tile of 2026-12-02. See docs/UX.md section 8.)
 */
import type { LucideIcon } from "lucide-react";

/** How many colours the tile has: the six coloured series tokens in tokens.css (the two greys are left out, a grey tile reads as a placeholder). */
export const ART_TONES = 6;

/** A small, stable string hash (FNV-1a with a final mix, so the low bits are as good as the high ones), so the colour never depends on the order things are shown in. */
export function artHash(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i += 1) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  h ^= h >>> 16;
  h = Math.imul(h, 0x85ebca6b) >>> 0;
  h ^= h >>> 13;
  h = Math.imul(h, 0xc2b2ae35) >>> 0;
  h ^= h >>> 16;
  return h >>> 0;
}

/** The colour of a name: 0 to 5. Case, accents and spaces at the ends do not change it. */
export function artTone(name: string): number {
  const key = name.normalize("NFKD").replace(/[̀-ͯ]/g, "").trim().toLowerCase();
  return artHash(key) % ART_TONES;
}

/** The first letter or digit of the name, upper case (a name with none, such as "...", gets a dot). */
export function artLetter(name: string): string {
  const match = name.normalize("NFKD").replace(/[̀-ͯ]/g, "").match(/[\p{L}\p{N}]/u);
  return match ? match[0].toUpperCase() : "·";
}

/** What goes inside a tile: the glyph when there is one, else the first letter. The tile itself carries `data-tone` (see `artAttrs`). */
export function ArtFace({ name, glyph: Glyph }: { name: string; glyph?: LucideIcon }) {
  return Glyph ? (
    <span className="art-face art-glyph">
      <Glyph size="1em" strokeWidth={1.75} aria-hidden="true" />
    </span>
  ) : (
    <span className="art-face art-letter">{artLetter(name)}</span>
  );
}

/** The attributes that turn a container into a generated tile (its size stays the container's own). */
export function artAttrs(name: string): { "data-art": "generated"; "data-tone": number } {
  return { "data-art": "generated", "data-tone": artTone(name) };
}
