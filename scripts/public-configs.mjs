// ./scripts/public-configs.mjs
/**
 * Load and check the explicit public configuration allowlist for portable packages.
 * Run `node scripts/public-configs.mjs` to validate repository defaults without writes.
 * Inputs: reviewed configs/*.json only; output: JSON summary or seed objects for callers.
 * Refuses links, oversized files and common secret patterns. Not a general secret scanner.
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, URL } from "node:url";

export const publicConfigNames = Object.freeze([
  "config.json", "sources.json", "sources.defaults.json",
  "switch_configs.json", "hosts_config.json", "web_config.json",
]);

export function assertPublicValues(value, location = "config") {
  if (typeof value === "string") {
    assert(!/-----BEGIN [^-]*PRIVATE KEY-----|\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})/.test(value), `Possible credential at ${location}`);
    assert(!/^(?:[A-Za-z]:[\\/]|\\\\|\/(?:Users|home)\/)/.test(value), `Machine-specific path at ${location}`);
    for (const match of value.matchAll(/https?:\/\/[^\s"<>]+/g)) {
      const url = new URL(match[0]);
      assert(!url.username && !url.password, `URL credentials at ${location}`);
      assert(![...url.searchParams.keys()].some((key) => /token|password|secret|api[_-]?key/i.test(key)), `URL credential query at ${location}`);
    }
  } else if (value && typeof value === "object") {
    for (const [key, child] of Object.entries(value)) {
      assert(!/^(?:password|passwd|access_token|refresh_token|token|secret|api[_-]?key|private[_-]?key|credentials)$/i.test(key), `Credential field at ${location}.${key}`);
      assertPublicValues(child, `${location}.${key}`);
    }
  }
}

export function loadPublicSeeds(repoRoot = path.resolve(import.meta.dirname, "..")) {
  const configDir = path.join(repoRoot, "configs");
  assert(!fs.lstatSync(configDir).isSymbolicLink(), "Linked configs directory is not allowed");
  const seeds = {};
  for (const name of publicConfigNames) {
    const file = path.join(configDir, name);
    const stat = fs.lstatSync(file);
    assert(stat.isFile() && !stat.isSymbolicLink(), `Not a regular public config: ${name}`);
    assert(stat.size <= 4 * 1024 * 1024, `Public config exceeds size limit: ${name}`);
    seeds[name] = JSON.parse(fs.readFileSync(file, "utf8"));
    assertPublicValues(seeds[name], name);
  }
  const config = seeds["config.json"];
  for (const key of ["paths", "network", "archive_rules", "smart_paths"]) {
    assert(config[key] && typeof config[key] === "object" && !Array.isArray(config[key]), `Missing config object: ${key}`);
  }
  for (const value of Object.values(config.paths)) {
    assert(typeof value === "string" && !path.posix.isAbsolute(value) && !path.win32.isAbsolute(value) && !value.split(/[\\/]/).includes(".."), "Default paths must be relative and contained");
  }
  for (const name of ["sources.json", "sources.defaults.json"]) {
    const sources = seeds[name];
    assert(Array.isArray(sources) && sources.length > 0 && sources.length <= 10_000, `Missing or invalid source catalog: ${name}`);
    const ids = new Set();
    for (const source of sources) {
      assert(typeof source.id === "string" && /^[A-Za-z0-9_.-]+$/.test(source.id) && !ids.has(source.id), `Invalid or duplicate source ID in ${name}`);
      ids.add(source.id);
      assert(typeof source.name === "string" && source.name.trim(), `Missing source name: ${source.id}`);
      assert(source.source, `Missing source descriptor: ${source.id}`);
      for (const descriptor of [source.source, source.alt_source].filter(Boolean)) {
        assert(["github_release", "codeberg_release"].includes(descriptor.type), `Unsupported source provider: ${source.id}`);
        assert(typeof descriptor.repo === "string" && /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(descriptor.repo), `Invalid repository: ${source.id}`);
      }
    }
  }
  // Runtime state is generated, never copied from the developer's installation.
  return { ...seeds, "manifest.lock": {} };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const seeds = loadPublicSeeds();
  console.log(JSON.stringify({ status: "ok", publicConfigs: publicConfigNames.length, sources: seeds["sources.json"].length, defaultSources: seeds["sources.defaults.json"].length }));
}
