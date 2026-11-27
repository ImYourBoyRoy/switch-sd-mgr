// ./scripts/tests/portable.test.mjs
/**
 * Offline packaging regression tests using disposable, self-owned temporary fixtures.
 * Run: node --test scripts/tests/*.test.mjs. No downloads or real binaries are executed.
 * Verifies public defaults, private-data exclusion, failure safety and artifact validation.
 */
import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { assemblePortable, assertNoLinks, executableName } from "../package-portable.mjs";
import { assertPublicValues, loadPublicSeeds, publicConfigNames } from "../public-configs.mjs";
import { validatePortableTree } from "../verify-portable.mjs";

const repoRoot = path.resolve(import.meta.dirname, "../..");

function fixture(t) {
  const root = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), "sd-public-test-"));
  t.after(() => {
    assert(path.basename(root).startsWith("sd-public-test-"));
    assertNoLinks(root);
    fs.rmSync(root, { recursive: true, force: true });
  });
  const repo = path.join(root, "repo");
  fs.mkdirSync(path.join(repo, "configs"), { recursive: true });
  for (const name of publicConfigNames) fs.copyFileSync(path.join(repoRoot, "configs", name), path.join(repo, "configs", name));
  const binary = path.join(root, "fake-binary");
  fs.writeFileSync(binary, Buffer.alloc(2048, 42));
  return { root, repoRoot: repo, binary, buildDir: path.join(root, "portable") };
}

test("public defaults provide a populated catalog, schemas and fresh manifest", () => {
  const seeds = loadPublicSeeds(repoRoot);
  assert.equal(publicConfigNames.length, 6);
  assert(seeds["sources.json"].some((source) => source.id === "atmosphere"));
  assert(seeds["sources.defaults.json"].some((source) => source.id === "hekate"));
  assert(Object.keys(seeds["switch_configs.json"]).length > 2);
  assert(Object.keys(seeds["hosts_config.json"]).length > 2);
  assert.deepEqual(seeds["manifest.lock"], {});
});

test("packages only public inputs even when private workspace files exist", (t) => {
  const options = fixture(t);
  fs.writeFileSync(path.join(options.repoRoot, ".env"), "PRIVATE_FIXTURE=do-not-copy");
  for (const name of ["manifest.lock", "custom_manifest.lock", "nro_cache.json", "credentials.json"]) {
    fs.writeFileSync(path.join(options.repoRoot, "configs", name), '{"privateFixture":true}');
  }
  fs.mkdirSync(path.join(options.repoRoot, "build", "Custom_stuff"), { recursive: true });
  fs.writeFileSync(path.join(options.repoRoot, "build", "Custom_stuff", "prod.keys"), "fixture-only");
  assemblePortable(options);
  validatePortableTree(options.buildDir, options.binary);
  assert.deepEqual(fs.readdirSync(path.join(options.buildDir, "Custom_stuff")), []);
  assert.deepEqual(fs.readdirSync(path.join(options.buildDir, "configs")).sort(), [...publicConfigNames, "manifest.lock"].sort());
  assert(!fs.existsSync(path.join(options.buildDir, ".env")));
});

test("missing public input fails before creating package", (t) => {
  const options = fixture(t);
  fs.unlinkSync(path.join(options.repoRoot, "configs", "sources.json"));
  assert.throws(() => assemblePortable(options));
  assert(!fs.existsSync(options.buildDir));
});

test("existing output is not overwritten or removed", (t) => {
  const options = fixture(t);
  fs.mkdirSync(options.buildDir);
  const marker = path.join(options.buildDir, "keep.txt");
  fs.writeFileSync(marker, "keep");
  assert.throws(() => assemblePortable(options), /Refusing existing output/);
  assert.equal(fs.readFileSync(marker, "utf8"), "keep");
});

test("known credential fields, URL credentials and machine paths are refused", () => {
  for (const value of [{ password: "fixture" }, { token: "fixture" }, "https://user:pass@example.com", "https://example.com/?api_key=fixture", "C:\\Users\\fixture\\SD", "/home/fixture/SD"]) {
    assert.throws(() => assertPublicValues(value));
  }
  assert.doesNotThrow(() => assertPublicValues({ repo: "Atmosphere-NX/Atmosphere", install_dir: "sd/switch" }));
});

test("duplicate source IDs and traversal in default paths are refused", (t) => {
  const options = fixture(t);
  const file = path.join(options.repoRoot, "configs", "sources.json");
  const sources = JSON.parse(fs.readFileSync(file, "utf8"));
  fs.writeFileSync(file, JSON.stringify([sources[0], sources[0]]));
  assert.throws(() => loadPublicSeeds(options.repoRoot), /duplicate source ID/);
  fs.writeFileSync(file, JSON.stringify(sources));
  const configFile = path.join(options.repoRoot, "configs", "config.json");
  const config = JSON.parse(fs.readFileSync(configFile, "utf8"));
  config.paths.sd_root = "../outside";
  fs.writeFileSync(configFile, JSON.stringify(config));
  assert.throws(() => loadPublicSeeds(options.repoRoot), /relative and contained/);
});

test("verifier rejects extra files, changed defaults and wrong binary", (t) => {
  const options = fixture(t);
  assemblePortable(options);
  const extra = path.join(options.buildDir, "configs", "credentials.json");
  fs.writeFileSync(extra, "{}");
  assert.throws(() => validatePortableTree(options.buildDir), /Unexpected\/private artifact/);
  fs.unlinkSync(extra);
  const config = path.join(options.buildDir, "configs", "config.json");
  const original = fs.readFileSync(config);
  fs.writeFileSync(config, "{}");
  assert.throws(() => validatePortableTree(options.buildDir), /differs from reviewed/);
  fs.writeFileSync(config, original);
  fs.writeFileSync(path.join(options.buildDir, executableName), Buffer.alloc(2048, 13));
  assert.throws(() => validatePortableTree(options.buildDir, options.binary), /differs from the exact target binary/);
});

test("symlinked configuration directory is rejected", (t) => {
  const options = fixture(t);
  const configs = path.join(options.repoRoot, "configs");
  const moved = path.join(options.root, "linked-configs");
  fs.renameSync(configs, moved);
  fs.symlinkSync(moved, configs, process.platform === "win32" ? "junction" : "dir");
  assert.throws(() => assemblePortable(options), /Linked configs/);
});
