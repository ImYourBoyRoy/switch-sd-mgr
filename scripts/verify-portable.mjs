// ./scripts/verify-portable.mjs
/**
 * Verify a portable artifact against public defaults without launching the original copy.
 * Run: node scripts/verify-portable.mjs --build-dir <path> [--binary <original-binary>].
 * Checks the complete allowlisted tree and seed values before executing a fresh temp copy;
 * optionally proves exact binary identity with SHA-256. Runs help/version/doctor offline,
 * checks executable-relative workspace discovery, then deletes only its own temp fixture.
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { isDeepStrictEqual } from "node:util";
import { fileURLToPath } from "node:url";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { assertNoLinks, executableName, publicSeeds, parseOptions, requiredDirectories } from "./package-portable.mjs";

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function digest(file) {
  return createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

export function validatePortableTree(buildDir, binary) {
  buildDir = path.resolve(buildDir);
  assertNoLinks(buildDir);
  assert(fs.statSync(buildDir).isDirectory(), "Portable output must be a directory");
  const seeds = publicSeeds();
  const requiredFiles = Object.keys(seeds).map((name) => `configs/${name}`);
  const allowed = new Set([...requiredDirectories, executableName, ...requiredFiles]);
  function walk(current) {
    for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
      const full = path.join(current, entry.name);
      const relative = path.relative(buildDir, full).split(path.sep).join("/");
      assert(!entry.isSymbolicLink(), `Symbolic link/junction in package: ${relative}`);
      assert(allowed.has(relative), `Unexpected/private artifact: ${relative}`);
      const directory = requiredDirectories.includes(relative);
      assert(directory ? entry.isDirectory() : entry.isFile(), `Wrong artifact type: ${relative}`);
      if (directory) walk(full);
    }
  }
  walk(buildDir);
  for (const directory of requiredDirectories) assert(fs.statSync(path.join(buildDir, directory)).isDirectory(), `Missing directory: ${directory}`);
  for (const [name, expected] of Object.entries(seeds)) {
    const file = path.join(buildDir, "configs", name);
    assert(fs.statSync(file).size <= 64 * 1024, `Seed exceeds size limit: ${name}`);
    assert(isDeepStrictEqual(JSON.parse(fs.readFileSync(file, "utf8")), expected), `Seed differs from reviewed public defaults: ${name}`);
  }
  const executable = path.join(buildDir, executableName);
  assert(fs.statSync(executable).size > 1024, "Executable is missing or empty");
  if (process.platform !== "win32") assert((fs.statSync(executable).mode & 0o111) !== 0, "Executable permission is missing");
  if (binary) {
    assertNoLinks(binary);
    assert(fs.statSync(binary).isFile(), "Original binary must be a regular file");
    assert(digest(executable) === digest(binary), "Packaged binary differs from the exact target binary");
  }
  return { buildDir, requiredFiles };
}

export function verifyPortable({ buildDir, binary, expectedVersion }) {
  const validated = validatePortableTree(buildDir, binary);
  const temporaryRoot = fs.realpathSync(os.tmpdir());
  const temporary = fs.mkdtempSync(path.join(temporaryRoot, "switch-portable-verify-"));
  const fresh = path.join(temporary, "portable");
  try {
    fs.cpSync(validated.buildDir, fresh, { recursive: true, errorOnExist: true, force: false });
    validatePortableTree(fresh, binary);
    const cwd = path.join(temporary, "unrelated-cwd");
    fs.mkdirSync(cwd);
    function run(args) {
      const result = spawnSync(path.join(fresh, executableName), args, { cwd, encoding: "utf8", timeout: 15_000, windowsHide: true });
      assert(!result.error, `Executable ${args.join(" ")} failed to start: ${result.error?.message}`);
      assert(result.status === 0, `Executable ${args.join(" ")} exited ${result.status}: ${result.stderr}`);
      return result.stdout.trim();
    }
    assert(run(["--help"]).includes("Usage:"), "Executable did not emit CLI help");
    assert(run(["--version"]) === `switch-sd-manager ${expectedVersion}`, "Executable version does not exactly match the package version");
    const doctor = JSON.parse(run(["doctor", "--json"]));
    assert(doctor.status === "ok" && Array.isArray(doctor.failures) && doctor.failures.length === 0, "Workspace doctor failed");
    function assertSameDirectory(actual, expected) {
      assert(typeof actual === "string", "Doctor omitted a workspace path");
      assert(fs.realpathSync(actual) === fs.realpathSync(expected), "Doctor escaped the freshly extracted workspace");
    }
    assertSameDirectory(doctor.workspace, fresh);
    for (const [key, directory] of Object.entries({ configs: "configs", sd: "SD", rcmloader: "RCMLoader", custom_stuff: "Custom_stuff" })) {
      assertSameDirectory(doctor.paths?.[key], path.join(fresh, directory));
    }
    validatePortableTree(fresh, binary);
    return { status: "ok", ...validated, executable: executableName, requiredDirectories, freshCopyVerified: true };
  } finally {
    // The only recursive cleanup is a freshly allocated temp child, never --build-dir.
    assert(path.dirname(temporary) === temporaryRoot, "Unsafe temporary cleanup path");
    assertNoLinks(temporary);
    fs.rmSync(temporary, { recursive: true, force: true });
  }
}

function main() {
  const args = process.argv.slice(2);
  if (args.length === 1 && ["--help", "-h"].includes(args[0])) {
    console.log("Usage: node scripts/verify-portable.mjs --build-dir <path> [--binary <original-binary>]");
    return;
  }
  const options = parseOptions(args, ["--build-dir", "--binary"]);
  const expectedVersion = JSON.parse(fs.readFileSync(path.resolve(import.meta.dirname, "../package.json"), "utf8")).version;
  console.log(JSON.stringify(verifyPortable({ buildDir: options["--build-dir"] ?? "build_portable", binary: options["--binary"], expectedVersion })));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(); } catch (error) {
    console.error(`[ERROR] ${error instanceof Error ? error.message : String(error)}`);
    process.exitCode = 1;
  }
}
