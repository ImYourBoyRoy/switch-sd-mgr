/**
 * Contrast, proven for both palettes (docs/UX.md section 8.2). The test parses src/styles/tokens.css, so a changed value cannot slip through:
 * every text colour on every surface it is used on needs 4.5:1, every non-text edge, icon and focus ring needs 3:1. A second check reads
 * every stylesheet and fails when a rule sets a text colour on a background that this matrix does not cover, or a text colour that is not
 * a tested text token, so a pair "actually used" cannot be missing from the proof.
 */
import { beforeAll, describe, expect, it } from "vitest";

type NodeFs = { readFileSync(path: URL, encoding: "utf8"): string; readdirSync(path: URL): string[] };
let tokensCss = "";
let sheets: Record<string, string> = {};
beforeAll(async () => {
  const nodeFs = (await import(/* @vite-ignore */ ["node", "fs"].join(":"))) as NodeFs;
  const dir = new URL("./", import.meta.url);
  tokensCss = nodeFs.readFileSync(new URL("tokens.css", dir), "utf8");
  sheets = Object.fromEntries(
    nodeFs
      .readdirSync(dir)
      .filter((name) => name.endsWith(".css") && name !== "tokens.css")
      .map((name) => [name, nodeFs.readFileSync(new URL(name, dir), "utf8")]),
  );
});

const strip = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, "");

/** The body of the block that starts at `selector {`, brace matched. */
function block(css: string, selector: string): string {
  const start = css.indexOf(`${selector} {`);
  if (start < 0) throw new Error(`no block for ${selector}`);
  const open = css.indexOf("{", start);
  let depth = 0;
  for (let i = open; i < css.length; i += 1) {
    if (css[i] === "{") depth += 1;
    if (css[i] === "}") {
      depth -= 1;
      if (depth === 0) return css.slice(open + 1, i);
    }
  }
  throw new Error(`unclosed block for ${selector}`);
}

function colours(body: string): Record<string, string> {
  const found: Record<string, string> = {};
  for (const m of strip(body).matchAll(/(--[a-z0-9-]+)\s*:\s*(#[0-9a-fA-F]{6})\s*;/g)) found[m[1].slice(2)] = m[2].toLowerCase();
  return found;
}

function palette(theme: "light" | "dark"): Record<string, string> {
  const css = strip(tokensCss);
  return colours(block(css, theme === "light" ? ':root[data-theme="light"]' : ':root[data-theme="dark"]'));
}

function luminance(hex: string): number {
  const channel = (offset: number) => {
    const v = parseInt(hex.slice(offset, offset + 2), 16) / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

function ratio(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

const SURFACES = ["bg", "sidebar", "surface", "raised", "sunken", "tint", "art-bg"];
const STATUS_TINTS = ["good-tint", "warn-tint", "danger-tint"];
const STATUS_SURFACES = ["bg", "sidebar", "surface", "raised", "sunken"];

/** Text colour -> every background it is used on (4.5:1). */
const TEXT: Record<string, string[]> = {
  text: [...SURFACES, ...STATUS_TINTS],
  muted: [...SURFACES, ...STATUS_TINTS],
  accent: SURFACES,
  "accent-hover": SURFACES,
  good: [...STATUS_SURFACES, "good-tint", "tint"],
  warn: [...STATUS_SURFACES, "warn-tint", "tint"],
  danger: [...STATUS_SURFACES, "danger-tint"],
  "danger-hover": ["bg", "surface", "danger-tint"],
  "accent-on": ["accent", "accent-hover"],
  "good-on": ["good"],
  "warn-on": ["warn"],
  "danger-on": ["danger", "danger-hover"],
  ...Object.fromEntries(Array.from({ length: 6 }, (_, i) => [`mono-${i + 1}-fg`, [`mono-${i + 1}-bg`]])),
};

/** Non-text things (edges of controls, icons, the focus ring, the colours that tell games apart in the space bar): 3:1. */
const UI: Record<string, string[]> = {
  "control-border": STATUS_SURFACES,
  accent: [...SURFACES, "good-tint"],
  good: [...STATUS_SURFACES, "good-tint"],
  warn: [...STATUS_SURFACES, "warn-tint"],
  danger: [...STATUS_SURFACES, "danger-tint"],
  ...Object.fromEntries(Array.from({ length: 8 }, (_, i) => [`series-${i + 1}`, ["surface"]])),
};

const pairs = (map: Record<string, string[]>) => Object.entries(map).flatMap(([fg, bgs]) => bgs.map((bg) => [fg, bg] as const));

describe.each(["light", "dark"] as const)("contrast in the %s palette", (theme) => {
  it("defines every colour the matrix names, as an opaque #rrggbb", () => {
    const p = palette(theme);
    for (const name of new Set([...Object.keys(TEXT), ...Object.values(TEXT).flat(), ...Object.keys(UI), ...Object.values(UI).flat()])) expect(p[name], `--${name}`).toMatch(/^#[0-9a-f]{6}$/);
  });

  it("gives every text colour at least 4.5:1 on every surface it is used on", () => {
    const p = palette(theme);
    const low = pairs(TEXT)
      .map(([fg, bg]) => ({ pair: `${fg} on ${bg}`, value: ratio(p[fg], p[bg]) }))
      .filter((r) => r.value < 4.5);
    expect(low).toEqual([]);
  });

  it("gives every control edge, icon, focus ring and chart colour at least 3:1 against what it sits on", () => {
    const p = palette(theme);
    const low = pairs(UI)
      .map(([fg, bg]) => ({ pair: `${fg} on ${bg}`, value: ratio(p[fg], p[bg]) }))
      .filter((r) => r.value < 3);
    expect(low).toEqual([]);
  });

  it("keeps the focus ring (accent over a gap of the page colour) visible on the page, the sidebar and a card", () => {
    const p = palette(theme);
    for (const surface of ["bg", "sidebar", "surface", "raised"]) expect(ratio(p.accent, p[surface]), `accent on ${surface}`).toBeGreaterThanOrEqual(3);
    expect(ratio(p.accent, p.bg)).toBeGreaterThanOrEqual(3);
  });

  it("makes a surface lift in the direction the theme promises", () => {
    const p = palette(theme);
    if (theme === "dark") {
      // Dark: elevation is lightness. The page is the lowest, a card is lighter, a menu is lighter again.
      expect(luminance(p.surface)).toBeGreaterThan(luminance(p.bg));
      expect(luminance(p.raised)).toBeGreaterThan(luminance(p.surface));
      expect(luminance(p.sidebar)).toBeLessThan(luminance(p.bg));
    } else {
      // Light: cards are the lightest thing and the page sits a step behind them (the shadow does the rest).
      expect(luminance(p.surface)).toBeGreaterThan(luminance(p.bg));
    }
  });
});

describe("the two palettes are separate designs", () => {
  it("define the same tokens, with different values for the surfaces, the text and the accent", () => {
    const light = palette("light");
    const dark = palette("dark");
    expect(Object.keys(dark).sort()).toEqual(Object.keys(light).sort());
    for (const name of ["bg", "surface", "text", "accent", "accent-on", "good", "warn", "danger", "tint"]) expect(light[name], name).not.toBe(dark[name]);
    // Dark is not the light accent put on a dark page: it is a lighter tone of the same hue, so it keeps its contrast.
    expect(luminance(dark.accent)).toBeGreaterThan(luminance(light.accent));
  });
});

describe("every stylesheet stays inside the proven pairs", () => {
  /** Every rule (flattened out of at-rules) as [selector, declarations]. */
  function rules(): Array<{ file: string; selector: string; body: string }> {
    const out: Array<{ file: string; selector: string; body: string }> = [];
    for (const [file, css] of Object.entries(sheets)) for (const m of strip(css).matchAll(/([^{}]+)\{([^{}]*)\}/g)) out.push({ file, selector: m[1].trim().replace(/\s+/g, " "), body: m[2] });
    return out;
  }
  const covered = new Set([...pairs(TEXT), ...pairs(UI)].map(([fg, bg]) => `${fg}|${bg}`));
  const colourToken = /^var\(--([a-z0-9-]+)\)$/;
  const value = (body: string, property: RegExp) => property.exec(body)?.[1]?.trim();

  it("sets a text colour only from the tested text colours", () => {
    const text = new Set(Object.keys(TEXT));
    const bad = new Set<string>();
    for (const rule of rules()) {
      const v = value(rule.body, /(?:^|[;\s])color\s*:\s*([^;]+)/);
      const token = v ? colourToken.exec(v)?.[1] : undefined;
      if (token && !text.has(token)) bad.add(`${rule.file}: ${rule.selector} uses --${token} as text`);
    }
    expect([...bad]).toEqual([]);
  });

  it("never sets a text colour on a background that the matrix does not cover", () => {
    const bad = new Set<string>();
    let checked = 0;
    for (const rule of rules()) {
      const fg = colourToken.exec(value(rule.body, /(?:^|[;\s])color\s*:\s*([^;]+)/) ?? "")?.[1];
      const bg = colourToken.exec(value(rule.body, /(?:^|[;\s])background(?:-color)?\s*:\s*([^;]+)/) ?? "")?.[1];
      if (!fg || !bg || !(fg in TEXT)) continue;
      checked += 1;
      if (!covered.has(`${fg}|${bg}`)) bad.add(`${rule.file}: ${rule.selector} puts --${fg} on --${bg}`);
    }
    expect(checked).toBeGreaterThan(10);
    expect([...bad]).toEqual([]);
  });
});
