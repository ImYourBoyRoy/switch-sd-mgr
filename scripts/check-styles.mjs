// ./scripts/check-styles.mjs
/**
 * Check the project's segregated CSS files for manageable size and a single global entrypoint.
 * Run with `npm run styles:check`; it reads `src/App.css` and `src/styles/*.css` and emits a
 * stable JSON report. It has no side effects and exits nonzero when a stylesheet exceeds 500 lines, when a
 * colour literal (#hex, rgb(), hsl()) appears outside src/styles/tokens.css, or when a stylesheet or a component
 * uses a CSS variable that tokens.css does not define ("design tokens only, no stray colours"), or when an `animation` or a
 * `transition` is written outside `@media (prefers-reduced-motion: no-preference)` (reduced motion gets the still version; docs/UX.md, "Loading and progress").
 */
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const root = path.resolve(import.meta.dirname, "..");
const stylesRoot = path.join(root, "src", "styles");
const entry = path.join(root, "src", "App.css");

function cssFiles(directory) {
  return fs
    .readdirSync(directory, { withFileTypes: true })
    .flatMap((item) => {
      const fullPath = path.join(directory, item.name);
      if (item.isDirectory()) return cssFiles(fullPath);
      return item.name.endsWith(".css") ? [fullPath] : [];
    });
}

const MOTION_PROPERTY = /^\s*(animation|animation-name|transition|transition-property)\s*:/;
const NO_PREFERENCE = /@media[^{]*prefers-reduced-motion\s*:\s*no-preference/;

/** Declarations that move something, with the at-rules they sit in: returns the ones outside the no-preference media query (keyframes themselves are fine). */
export function motionOutsideNoPreference(css) {
  const found = [];
  const stack = [];
  let chunk = "";
  const check = () => {
    if (MOTION_PROPERTY.test(chunk) && !stack.some((header) => NO_PREFERENCE.test(header)) && !stack.some((header) => /^@keyframes|^@-webkit-keyframes/.test(header))) {
      found.push(chunk.trim().replace(/\s+/g, " ").slice(0, 60));
    }
    chunk = "";
  };
  for (const ch of css) {
    if (ch === "{") {
      stack.push(chunk.trim());
      chunk = "";
    } else if (ch === "}") {
      check();
      stack.pop();
    } else if (ch === ";") {
      check();
    } else {
      chunk += ch;
    }
  }
  return found;
}

function main() {
  if (!fs.existsSync(entry) || !fs.existsSync(stylesRoot)) {
    throw new Error("Expected src/App.css and src/styles/ to exist");
  }
  const allStylesheets = [entry, ...cssFiles(stylesRoot)];
  const importPattern = /^@import\s+["']([^"']+)["'];/gm;
  const importCounts = new Map();
  const visited = new Set();

  function visit(file) {
    if (visited.has(file)) return;
    visited.add(file);
    const content = fs.readFileSync(file, "utf8");
    for (const match of content.matchAll(importPattern)) {
      const imported = path.resolve(path.dirname(file), match[1]);
      if (!imported.endsWith(".css") || !fs.existsSync(imported)) {
        throw new Error(`Missing stylesheet import: ${match[1]} from ${path.relative(root, file)}`);
      }
      importCounts.set(imported, (importCounts.get(imported) ?? 0) + 1);
      visit(imported);
    }
  }

  visit(entry);
  const unimported = allStylesheets
    .filter((file) => file !== entry && !visited.has(file))
    .map((file) => path.relative(root, file).replaceAll(path.sep, "/"));
  const multiplyImported = [...importCounts.entries()]
    .filter(([, count]) => count !== 1)
    .map(([file, count]) => `${path.relative(root, file).replaceAll(path.sep, "/")} (${count})`);
  if (unimported.length > 0 || multiplyImported.length > 0) {
    throw new Error(`Stylesheet import graph is incomplete or duplicated. Unimported: ${unimported.join(", ") || "none"}; duplicated: ${multiplyImported.join(", ") || "none"}`);
  }

  const files = [entry, ...cssFiles(stylesRoot)];
  const details = files.map((file) => {
    const lines = fs.readFileSync(file, "utf8").split(/\r?\n/).length - 1;
    return { file: path.relative(root, file).replaceAll(path.sep, "/"), lines };
  });
  const oversized = details.filter(({ lines }) => lines > 500);
  if (oversized.length > 0) {
    throw new Error(`Stylesheets exceed the 500-line limit: ${oversized.map(({ file }) => file).join(", ")}`);
  }
  const tokens = fs.readFileSync(path.join(stylesRoot, "tokens.css"), "utf8");
  const defined = new Set([...tokens.matchAll(/(--[a-z0-9-]+)\s*:/g)].map((m) => m[1]));
  const problems = [];
  const stripComments = (text) => text.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const file of files) {
    const rel = path.relative(root, file).replaceAll(path.sep, "/");
    const text = stripComments(fs.readFileSync(file, "utf8"));
    if (!rel.endsWith("tokens.css") && /#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?)\(/.test(text)) problems.push(`${rel}: colour literal outside tokens.css`);
    for (const m of text.matchAll(/var\((--[a-z0-9-]+)[,)]/g)) if (!defined.has(m[1]) && !text.includes(`${m[1]}:`)) problems.push(`${rel}: ${m[1]} is not defined`);
    for (const declaration of motionOutsideNoPreference(text)) problems.push(`${rel}: motion outside prefers-reduced-motion: no-preference (${declaration})`);
  }
  const sources = [];
  const walk = (dir) => {
    for (const item of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, item.name);
      if (item.isDirectory()) walk(full);
      else if (/\.tsx$/.test(item.name) && !/\.test\./.test(item.name)) sources.push(full);
    }
  };
  walk(path.join(root, "src"));
  for (const file of sources) {
    const rel = path.relative(root, file).replaceAll(path.sep, "/");
    const text = fs.readFileSync(file, "utf8");
    if (/#[0-9a-fA-F]{6}\b|\b(?:rgba?|hsla?)\(/.test(text)) problems.push(`${rel}: colour literal in a component (use a token)`);
    for (const m of text.matchAll(/var\((--[a-z0-9-]+)[,)]/g)) if (!defined.has(m[1])) problems.push(`${rel}: ${m[1]} is not defined`);
  }
  if (problems.length > 0) throw new Error(`Stylesheet token rules broken:\n  ${[...new Set(problems)].join("\n  ")}`);
  console.log(JSON.stringify({ status: "ok", entry: "src/App.css", files: details }));
}

// Run only when started from the command line (the tests import motionOutsideNoPreference).
if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  try {
    main();
  } catch (error) {
    console.error(`[ERROR] ${error instanceof Error ? error.message : String(error)}`);
    process.exitCode = 1;
  }
}
