// ./scripts/check-release-metadata.mjs
/**
 * Verify that the package, Cargo, Tauri, and lockfile metadata agree on the project version.
 * Run with `node ./scripts/check-release-metadata.mjs`; it is read-only and emits stable JSON.
 */
import fs from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");

function readJson(relativePath) {
  return JSON.parse(fs.readFileSync(path.join(root, relativePath), "utf8"));
}

function main() {
  const packageVersion = readJson("package.json").version;
  const cargo = fs.readFileSync(path.join(root, "src-tauri", "Cargo.toml"), "utf8");
  const tauri = readJson("src-tauri/tauri.conf.json");
  const lock = fs.readFileSync(path.join(root, "src-tauri", "Cargo.lock"), "utf8").replaceAll("\r\n", "\n");
  const cargoVersion = cargo.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
  const tauriVersion = tauri.version;
  if (!cargoVersion || cargoVersion !== packageVersion || tauriVersion !== packageVersion) {
    throw new Error(`Version mismatch: package=${packageVersion}, cargo=${cargoVersion ?? "missing"}, tauri=${tauriVersion ?? "missing"}`);
  }
  if (!lock.includes(`name = "switch-sd-mgr"\nversion = "${packageVersion}"`)) {
    throw new Error(`Cargo.lock does not contain switch-sd-mgr ${packageVersion}`);
  }
  console.log(JSON.stringify({ status: "ok", version: packageVersion }));
}

try {
  main();
} catch (error) {
  console.error(`[ERROR] ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}
