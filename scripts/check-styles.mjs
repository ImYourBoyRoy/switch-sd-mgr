// ./scripts/check-styles.mjs
/**
 * Check the project's segregated CSS files for manageable size and a single global entrypoint.
 * Run with `npm run styles:check`; it reads `src/App.css` and `src/styles/*.css` and emits a
 * stable JSON report. It has no side effects and exits nonzero when a stylesheet exceeds 500 lines.
 */
import fs from "node:fs";
import path from "node:path";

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
  console.log(JSON.stringify({ status: "ok", entry: "src/App.css", files: details }));
}

try {
  main();
} catch (error) {
  console.error(`[ERROR] ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}
