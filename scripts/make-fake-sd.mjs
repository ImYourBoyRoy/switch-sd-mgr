#!/usr/bin/env node
// ./scripts/make-fake-sd.mjs
/**
 * Builds throwaway "fake SD cards" in the OS temp folder so the SD preflight (GUI or
 * `switch-sd-mgr preflight --path <folder>`) can be exercised without a real card.
 * Operational Notes: it only ever writes inside its own output folder, refuses to clean
 * anything that was not created by this script, and each fake carries a `.fake-sd.json`
 * marker that supplies the filesystem/size the preflight would otherwise read from the OS.
 *
 * Usage: node scripts/make-fake-sd.mjs [--out <dir>] [--clean]
 */
import { mkdirSync, readFileSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const outIndex = args.indexOf("--out");
const out = resolve(outIndex >= 0 ? args[outIndex + 1] : join(tmpdir(), "switch-sd-mgr-fake-sd"));
const SENTINEL = ".made-by-make-fake-sd";

if (existsSync(out) && !existsSync(join(out, SENTINEL))) {
  console.error(`Refusing to use ${out}: it exists and was not created by this script.`);
  process.exit(2);
}
if (args.includes("--clean")) {
  rmSync(out, { recursive: true, force: true });
  console.log(`Removed ${out}`);
  process.exit(0);
}
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
writeFileSync(join(out, SENTINEL), "");

const hosts = JSON.parse(readFileSync(join(root, "configs", "hosts_config.json"), "utf8"));
const put = (card, path, content = "x") => {
  const full = join(out, card, path);
  mkdirSync(dirname(full), { recursive: true });
  writeFileSync(full, content);
};
const marker = (card, fs_type, total_gb, free_gb) =>
  put(card, ".fake-sd.json", JSON.stringify({ fs_type, total_gb, free_gb }));

// 1. virgin: a freshly formatted 64 GB FAT32 card
marker("virgin", "fat32", 64, 63.5);
put("virgin", "System Volume Information/IndexerVolumeGuid");

// 2. ready: a clean, healthy CFW card
marker("ready", "fat32", 128, 100);
for (const [path, content] of [
  ["atmosphere/package3"],
  ["hekate_ctcaer_6.5.5.bin"],
  ["bootloader/update.bin"],
  ["bootloader/sys/nyx.bin"],
  ["bootloader/hekate_ipl.ini", "[config]\nautoboot=0\n\n[CFW]\npkg3=atmosphere/package3\nemummcforce=1\n"],
  ["exosphere.ini", "[exosphere]\ndebugmode=1\n"],
  ["atmosphere/hosts/default.txt", hosts.hosts_default.overrides.content],
  ["atmosphere/hosts/emummc.txt", hosts.hosts_emummc.overrides.content],
  ["backup/ABC123/BOOT0"],
  ["atmosphere/automatic_backups/X_PRODINFO.bin"],
  ["atmosphere/contents/420000000000000B/exefs.nsp"],
  ["emuMMC/SD00/eMMC/boot0"],
  ["emuMMC/SD00/eMMC/boot1"],
  ["emuMMC/SD00/eMMC/00"],
]) put("ready", path, content);

// 3. messy: an old, neglected card full of the problems the preflight looks for
marker("messy", "exfat", 32, 0.4);
for (const [path, content] of [
  ["atmosphere/package3"],
  ["hekate_ctcaer_6.2.0.bin"],
  ["hekate_ctcaer_6.5.5.bin"],
  ["bootloader/update.bin"],
  ["bootloader/hekate_ipl.ini", "[config]\n\n[Broken CFW]\npkg3=atmosphere/old_package3\n"],
  ["atmosphere/exosphere.ini", "[exosphere]\nblank_prodinfo_sysmmc=1\n"],
  ["atmosphere/fusee-secondary.bin"],
  ["sept/payload.bin"],
  ["boot.dat"],
  ["sxos/license.dat"],
  ["atmosphere/contents/0100000000000999/flags/boot2.flag", ""],
  ["atmosphere/contents/420000000000000B/exefs.nsp"],
  ["atmosphere/exefs_patches/sigpatches/old.ips"],
  ["emuMMC/SD01/eMMC/boot0"],
]) put("messy", path, content);

console.log(`Fake SD cards created in ${out}:`);
for (const card of ["virgin", "ready", "messy"]) console.log(`  ${join(out, card)}`);
console.log("\nScan one from the CLI (read-only):");
console.log(`  cargo run --manifest-path src-tauri/Cargo.toml -- preflight --path "${join(out, "messy")}"`);
console.log("or point Settings > SD Target at it and open Utilities > SD Preflight.");
console.log("Remove them with: node scripts/make-fake-sd.mjs --clean");
