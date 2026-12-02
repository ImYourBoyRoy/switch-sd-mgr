// ./src/styles/styles.test.ts
/** The stylesheet rules that keep loading calm: no animation or transition outside the no-preference media query, and a still version of every loader. */
import { beforeAll, describe, expect, it } from "vitest";
import { motionOutsideNoPreference } from "../../scripts/check-styles.mjs";

/** Every stylesheet of the app, as text (the tests read the same files the app ships). Vitest does not hand out CSS as text, so the files are read directly. */
type NodeFs = { readFileSync(path: URL, encoding: "utf8"): string; readdirSync(path: URL): string[] };
let raw: Record<string, string> = {};
beforeAll(async () => {
  const nodeFs = (await import(/* @vite-ignore */ ["node", "fs"].join(":"))) as NodeFs;
  const dir = new URL("./", import.meta.url);
  raw = Object.fromEntries(nodeFs.readdirSync(dir).filter((name) => name.endsWith(".css")).map((name) => [name, nodeFs.readFileSync(new URL(name, dir), "utf8")]));
});
const sheet = (name: string) => raw[name] ?? "";
const strip = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, "");

describe("motion only when the person allows it", () => {
  it("flags an animation or a transition written outside the no-preference media query", () => {
    expect(motionOutsideNoPreference(".a { animation: spin 1s linear infinite; }")).toHaveLength(1);
    expect(motionOutsideNoPreference(".a { color: red; transition: opacity 1s; }")).toHaveLength(1);
    expect(motionOutsideNoPreference("@media (prefers-reduced-motion: reduce) { .a { animation-name: x; } }")).toHaveLength(1);
    expect(motionOutsideNoPreference(".a { transition: opacity 1s }")).toHaveLength(1);
  });

  it("allows them inside it, and the keyframes themselves anywhere", () => {
    expect(motionOutsideNoPreference("@media (prefers-reduced-motion: no-preference) { .a { animation: spin 1s; } .b:hover { transition: color 1s; } }")).toEqual([]);
    expect(motionOutsideNoPreference("@keyframes spin { from { transform: none; } to { transform: rotate(1turn); } }")).toEqual([]);
    expect(motionOutsideNoPreference(".a { animation-play-state: paused; animation-duration: 1ms; }")).toEqual([]);
  });

  it("finds none in any of the app's stylesheets", () => {
    expect(Object.keys(raw).length).toBeGreaterThan(15);
    for (const name of Object.keys(raw)) expect(motionOutsideNoPreference(strip(sheet(name))), name).toEqual([]);
  });

  it("keeps every loader keyframe to transform and opacity", () => {
    const css = ["loader.css", "loader-scenes.css", "loader-motion.css"].map((name) => strip(sheet(name))).join("\n");
    const blocks = [...css.matchAll(/@keyframes\s+([\w-]+)\s*\{((?:[^{}]|\{[^{}]*\})*)\}/g)];
    expect(blocks.length).toBeGreaterThan(10);
    for (const [, name, body] of blocks) {
      const properties = [...body.matchAll(/([a-z-]+)\s*:/g)].map((m) => m[1]);
      for (const property of properties) expect(["transform", "opacity"], `${name} animates ${property}`).toContain(property);
    }
  });

  it("writes the moving look only for data-motion alive, so reduced motion and the gallery's switch get the still picture", () => {
    const motion = strip(sheet("loader-motion.css"));
    const rules = [...motion.matchAll(/([^{}]+)\{[^{}]*animation:/g)].map((m) => m[1].trim());
    expect(rules.length).toBeGreaterThan(10);
    for (const selector of rules) expect(selector, selector).toContain('[data-motion="alive"]');
  });

  it("adds the two skeleton tokens in both themes and uses no colour literal in the loader sheets", () => {
    const tokens = sheet("tokens.css");
    expect(tokens.match(/--skeleton:/g)).toHaveLength(2);
    expect(tokens.match(/--skeleton-sheen:/g)).toHaveLength(2);
    for (const name of ["loader.css", "loader-scenes.css", "loader-motion.css", "loader-gallery.css", "motion.css"]) {
      expect(strip(sheet(name)), name).not.toMatch(/#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?)\(/);
    }
  });
});

describe("forced colours (Windows High Contrast)", () => {
  it("draws the focus ring as a real outline in the system's own colour, because box-shadows are dropped in that mode", () => {
    const base = strip(sheet("base.css"));
    expect(base).toMatch(/:focus-visible\s*\{[^}]*box-shadow: var\(--focus-ring\)/);
    const forced = base.slice(base.indexOf("@media (forced-colors: active)"));
    expect(forced).toContain("@media (forced-colors: active)");
    expect(forced).toMatch(/:focus-visible\s*\{[^}]*outline: 2px solid Highlight/);
    expect(forced).toMatch(/\.nav-item\[aria-current="page"\]\s*\{[^}]*text-decoration: underline/);
  });
});

describe("the checklist's touch targets and focus", () => {
  it("makes the whole label at least the minimum target tall, keeps the real checkbox, and uses tokens only", () => {
    const css = strip(sheet("step-checklist.css"));
    expect(css).toMatch(/\.step-check\s*\{[^}]*min-height: var\(--target-min\)/);
    expect(css).not.toMatch(/#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?)\(/);
    // The narrow layout keeps the second control's target too, and nothing here draws its own focus ring (the shared one applies to the checkbox).
    expect(css).toMatch(/@media \(max-width: 600px\)[\s\S]*min-height: var\(--target-min\)/);
    expect(css).not.toContain("outline: none");
  });
});
