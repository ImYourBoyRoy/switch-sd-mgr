// ./src/styles/styles.test.ts
/** The stylesheet rules that keep loading calm: no animation or transition outside the no-preference media query, and a still version of every loader. */
import { beforeAll, describe, expect, it } from "vitest";
import { motionOutsideNoPreference } from "../../scripts/check-styles.mjs";
import { SPOTLIGHT_PARTS } from "../lib/motionRoot";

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
    const css = ["loader.css", "loader-scenes.css", "loader-motion.css", "job-progress-motion.css"].map((name) => strip(sheet(name))).join("\n");
    const blocks = [...css.matchAll(/@keyframes\s+([\w-]+)\s*\{((?:[^{}]|\{[^{}]*\})*)\}/g)];
    expect(blocks.length).toBeGreaterThan(10);
    // The long-job panel adds its own six (turn, breathe, pulse, settle, pop, ray).
    expect(blocks.filter(([, name]) => name.startsWith("jp-")).length).toBeGreaterThanOrEqual(6);
    for (const [, name, body] of blocks) {
      const properties = [...body.matchAll(/([a-z-]+)\s*:/g)].map((m) => m[1]);
      for (const property of properties) expect(["transform", "opacity"], `${name} animates ${property}`).toContain(property);
    }
  });

  it("writes the moving look only for data-motion alive, so reduced motion and the gallery's switch get the still picture", () => {
    const motion = strip(sheet("loader-motion.css"));
    const rules = [...motion.matchAll(/([^{}]+)\{[^{}]*animation:/g)].map((m) => m[1].trim());
    expect(rules.length).toBeGreaterThan(5);
    for (const selector of rules) expect(selector, selector).toContain('[data-motion="alive"]');
    // The long-job panel follows the same rule: its moving look is for the alive panel (or the one-off settle of a finished one), never for a still or paused one.
    const panel = [...strip(sheet("job-progress-motion.css")).matchAll(/([^{}]+)\{[^{}]*animation:/g)].map((m) => m[1].trim());
    expect(panel.length).toBeGreaterThan(5);
    for (const selector of panel) expect(selector, selector).toMatch(/data-motion="alive"|\.jp-done|\.jp-donemark/);
  });

  it("adds the two skeleton tokens in both themes and uses no colour literal in the loader sheets", () => {
    const tokens = sheet("tokens.css");
    expect(tokens.match(/--skeleton:/g)).toHaveLength(2);
    expect(tokens.match(/--skeleton-sheen:/g)).toHaveLength(2);
    for (const name of ["loader.css", "loader-scenes.css", "loader-motion.css", "loader-gallery.css", "motion.css", "job-progress.css", "job-progress-motion.css", "art.css"]) {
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

/** The selector list of every rule whose block holds this declaration. */
function rulesWith(css: string, declaration: string): string[] {
  return [...strip(css).matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => m[2].includes(declaration)).map((m) => m[1].replace(/\s+/g, " ").trim());
}

describe("equal controls (docs/UX.md 8.3): sizes are decided in one place", () => {
  it("every button of a wizard footer shares one minimum height and padding, whatever its look", () => {
    const selectors = rulesWith(sheet("flows.css"), "min-height: var(--target-min)").join(", ");
    for (const cls of ["btn-primary", "btn-secondary", "btn-danger", "btn-ghost", "btn-quiet"]) expect(selectors, cls).toContain(`.wizard-footer .${cls}`);
    expect(rulesWith(sheet("flows.css"), "padding-inline: var(--space-5)").join(", ")).toContain(".wizard-footer .btn-secondary");
  });

  it("a text field, a select and a segmented control in a toolbar row all take the control height", () => {
    expect(rulesWith(sheet("base.css"), "height: var(--control-h)").join(" ")).toMatch(/input[\s\S]*select/);
    expect(rulesWith(sheet("controls.css"), "height: var(--control-h)").join(" ")).toContain(".toolbar .segmented");
  });

  it("a button in a wizard footer that is outlined keeps its visible edge (the text-only looks get one there)", () => {
    expect(rulesWith(sheet("flows.css"), "border-color: var(--control-border)").join(", ")).toContain(".wizard-footer .btn-ghost");
  });
});

describe("the motion language", () => {
  it("lights the same tiles the pointer listener follows (every part of the spotlight selector has its own rule)", () => {
    for (const part of SPOTLIGHT_PARTS) expect(sheet("motion-screens.css"), part).toContain(`${part}::after`);
  });

  it("never staggers a virtualized list: its rows come and go as the person scrolls, so an arrival would replay forever", () => {
    const css = strip(sheet("motion-screens.css"));
    expect(css).not.toMatch(/virtual|vlist|windowed/i);
  });
});
