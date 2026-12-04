// ./scripts/package-portable.mjs
/**
 * Assemble a portable workspace from the reviewed public configs/ allowlist, never build/.
 * Run: node scripts/package-portable.mjs --binary <file> [--build-dir <new-directory>]
 * [--repo-root <root>]. Outputs one JSON summary; no network, archive, or deletion occurs.
 * Destinations must not exist, their parent must exist, and links are rejected. Move old
 * packages aside explicitly before rebuilding. Failed assembly is retained for inspection.
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { loadPublicSeeds } from "./public-configs.mjs";

export const executableName = process.platform === "win32" ? "Switch_SD_Manager.exe" : "Switch_SD_Manager";
export const requiredDirectories = ["configs", "Custom_stuff", "SD", "RCMLoader"];

export const publicSeeds = loadPublicSeeds;

export function parseOptions(args, allowed) {
  const result = {};
  for (let index = 0; index < args.length; index += 2) {
    const key = args[index];
    const value = args[index + 1];
    if (!allowed.includes(key) || Object.hasOwn(result, key)) throw new Error(`Unknown or duplicate option: ${key}`);
    if (!value || value.startsWith("-")) throw new Error(`Missing value for ${key}`);
    result[key] = value;
  }
  return result;
}

export function assertNoLinks(target) {
  let current = path.resolve(target);
  while (true) {
    const stat = fs.lstatSync(current, { throwIfNoEntry: false });
    if (stat?.isSymbolicLink()) throw new Error(`Symbolic links/junctions are not allowed: ${current}`);
    const parent = path.dirname(current);
    if (parent === current) return;
    current = parent;
  }
}

function isWithin(root, candidate) {
  const relative = path.relative(root, candidate);
  return relative === "" || (!relative.startsWith(`..${path.sep}`) && relative !== ".." && !path.isAbsolute(relative));
}

export function assemblePortable({ binary, buildDir, repoRoot = path.resolve(import.meta.dirname, "..") }) {
  if (!binary) throw new Error("--binary is required");
  repoRoot = path.resolve(repoRoot);
  buildDir = path.resolve(buildDir ?? path.join(repoRoot, "build_portable"));
  binary = path.resolve(binary);
  for (const candidate of [repoRoot, buildDir, binary]) assertNoLinks(candidate);
  if (!fs.statSync(repoRoot).isDirectory()) throw new Error("Repository root must be a directory");
  if (isWithin(buildDir, repoRoot) || isWithin(buildDir, binary)) {
    throw new Error("Output must not contain the repository or input binary");
  }
  if (isWithin(repoRoot, buildDir) && !isWithin(path.join(repoRoot, "build_portable"), buildDir)) {
    throw new Error("Inside the repository only build_portable and its folders are an allowed output");
  }
  if (fs.lstatSync(buildDir, { throwIfNoEntry: false })) {
    throw new Error(`Refusing existing output; move it aside explicitly: ${buildDir}`);
  }
  if (!fs.statSync(path.dirname(buildDir)).isDirectory()) throw new Error("Output parent must exist");
  if (!fs.statSync(binary).isFile() || fs.statSync(binary).size === 0) {
    throw new Error(`Release binary must be a nonempty regular file: ${binary}`);
  }

  const seeds = publicSeeds(repoRoot);
  // Exclusive creation fails even if another builder claimed the destination after preflight.
  // Never recursively delete a caller-supplied path, including on failure.
  fs.mkdirSync(buildDir);
  fs.copyFileSync(binary, path.join(buildDir, executableName), fs.constants.COPYFILE_EXCL);
  if (process.platform !== "win32") fs.chmodSync(path.join(buildDir, executableName), 0o755);
  for (const directory of requiredDirectories) fs.mkdirSync(path.join(buildDir, directory));
  for (const [name, value] of Object.entries(seeds)) {
    fs.writeFileSync(path.join(buildDir, "configs", name), `${JSON.stringify(value, null, 2)}\n`, { flag: "wx" });
  }
  return { status: "ok", buildDir, executable: executableName, seeds: requiredDirectories, seedPolicy: "reviewed-public-configs" };
}

function main() {
  const args = process.argv.slice(2);
  if (args.length === 1 && ["--help", "-h"].includes(args[0])) {
    console.log("Usage: node scripts/package-portable.mjs --binary <file> [--build-dir <new-directory>] [--repo-root <root>]");
    return;
  }
  const options = parseOptions(args, ["--binary", "--build-dir", "--repo-root"]);
  console.log(JSON.stringify(assemblePortable({ binary: options["--binary"], buildDir: options["--build-dir"], repoRoot: options["--repo-root"] })));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(); } catch (error) {
    console.error(`[ERROR] ${error instanceof Error ? error.message : String(error)}`);
    process.exitCode = 1;
  }
}
