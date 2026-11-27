// ./scripts/tests/card-tools.test.mjs
/**
 * Guards the conventions of the shell and Python card tools in tools/card. They write to real
 * cards, so every rule here exists because breaking it once cost time or risked data:
 *  - addressed by label, never a hard-coded device letter;
 *  - the main card's label is refused wherever a script writes;
 *  - no `iflag=direct` reads (the system dd rejects them and the empty-input hash looks like a mismatch);
 *  - unmount by device node, not by mount-point path (paths contain spaces);
 *  - no recursive deletes or mkfs outside the one script that formats a card;
 *  - every script parses (bash -n / py_compile). Nothing here touches a device.
 * Run: node --test scripts/tests/*.test.mjs
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

const dir = path.resolve(import.meta.dirname, "../../tools/card");
const shellFiles = [
  ...fs.readdirSync(dir).filter((f) => f.endsWith(".sh")).map((f) => path.join(dir, f)),
  path.join(dir, "lib", "cards.sh"),
];
const writers = ["repair-sd-fat.sh", "prepare-testsd.sh", "patch-card-boot-regions.sh", "apply-delta.sh"];
const read = (f) => fs.readFileSync(f, "utf8");
const strip = (text) => text.split("\n").filter((l) => !l.trim().startsWith("#")).join("\n");

test("every shell tool parses", () => {
  for (const file of shellFiles) {
    const run = spawnSync("bash", ["-n", file], { encoding: "utf8" });
    assert.equal(run.status, 0, `${file}: ${run.stderr}`);
  }
});

test("the python tools compile", () => {
  for (const name of ["hash-device.py", "apply-delta.py"]) {
    const run = spawnSync("python3", ["-I", "-c", `import ast,sys;ast.parse(open(sys.argv[1]).read())`, path.join(dir, name)], { encoding: "utf8" });
    assert.equal(run.status, 0, `${name}: ${run.stderr}`);
  }
});

test("no tool hard-codes a device letter or reads with direct I/O", () => {
  for (const file of shellFiles) {
    const code = strip(read(file));
    assert.doesNotMatch(code, /\/dev\/sd[a-z]\d*\b/, `${file} hard-codes a device letter`);
    assert.doesNotMatch(code, /iflag=direct/, `${file} uses iflag=direct`);
  }
});

test("scripts that write to a card refuse non-USB disks and the main card", () => {
  for (const name of writers) {
    const code = strip(read(path.join(dir, name)));
    assert.match(code, /require_usb/, `${name} must require a USB disk`);
    assert.match(code, /confirm\s/, `${name} must ask for confirmation unless --yes`);
    assert.match(code, /require_root/, `${name} must require root explicitly`);
  }
  for (const name of ["prepare-testsd.sh", "patch-card-boot-regions.sh", "apply-delta.sh"]) {
    assert.match(strip(read(path.join(dir, name))), /refuse_if_label_on_disk .*MAIN_CARD_LABEL/, `${name} must refuse the main card`);
  }
});

test("destructive commands appear only where they are meant to", () => {
  for (const file of shellFiles) {
    const name = path.basename(file);
    const code = strip(read(file));
    assert.doesNotMatch(code, /rm\s+-[a-z]*r[a-z]*f?\s/, `${name} must not delete recursively`);
    if (name !== "prepare-testsd.sh") assert.doesNotMatch(code, /\bmkfs\.|\bwipefs\b|\bsfdisk\b/, `${name} must not format or repartition`);
  }
});

test("scripts unmount by device node, not by mount-point path", () => {
  for (const file of shellFiles) {
    assert.doesNotMatch(strip(read(file)), /umount\s+"\$m"/, `${path.basename(file)} unmounts by path`);
  }
});

test("read-only tools never use sudo or write to a device", () => {
  for (const name of ["verify-image-on-card.sh", "copy-image-verified.sh"]) {
    const code = strip(read(path.join(dir, name)));
    assert.doesNotMatch(code, /\bsudo\b|of=\/dev|oflag=/, `${name} must stay unprivileged and read-only`);
  }
});

// ---- apply-delta: the only tool that changes a card from an install. -------------------------------

const applyPy = path.join(dir, "apply-delta.py");
const applySh = path.join(dir, "apply-delta.sh");
const sha = (buf) => crypto.createHash("sha256").update(buf).digest("hex");
const PAGE = 4096;

/** Builds a delta file straight from the format description, independent of the Rust writer. */
function buildDelta(base, edits, { label = "SWITCHTEST", window = [0, base.length] } = {}) {
  const ranges = [];
  const chunks = [];
  let at = 0;
  for (const edit of edits) {
    const old = base.subarray(edit.offset, edit.offset + edit.data.length);
    ranges.push({ offset: edit.offset, length: edit.data.length, data_offset: at, old_sha256: sha(old), new_sha256: sha(edit.data) });
    chunks.push(edit.data);
    at += edit.data.length;
  }
  const first = base.subarray(0, 512);
  const manifest = {
    format: 1, kind: "install", created: 1, tool: "test", description: "test delta",
    target: { label, source: "image_file", device_size: base.length, mbr_signature: first.subarray(0x1b8, 0x1bc).toString("hex"), first_sector_sha256: sha(first), base_offset: 0 },
    window, partitions: [], ranges, total_bytes: at,
  };
  const json = Buffer.from(JSON.stringify(manifest));
  const head = Buffer.alloc(16);
  head.write("SSMDELT1");
  head.writeBigUInt64LE(BigInt(json.length), 8);
  const used = 16 + json.length;
  return Buffer.concat([head, json, Buffer.alloc(Math.ceil(used / PAGE) * PAGE - used), ...chunks]);
}

function scratch(name) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `ssm-${name}-`));
}

function randomImage(pages) {
  return crypto.randomBytes(pages * PAGE);
}

const apply = (delta, device, undo, window, extra = []) =>
  spawnSync("python3", ["-I", applyPy, "apply", delta, "--device", device, "--window", window, "--undo-out", undo, "--allow-regular-file", ...extra], { encoding: "utf8" });

test("apply-delta writes the new bytes, verifies them and its undo file restores the original", () => {
  const d = scratch("apply");
  const base = randomImage(32);
  const edits = [
    { offset: 3 * PAGE, data: crypto.randomBytes(2 * PAGE) },
    { offset: 20 * PAGE, data: crypto.randomBytes(PAGE) },
  ];
  const expected = Buffer.from(base);
  for (const e of edits) e.data.copy(expected, e.offset);
  fs.writeFileSync(path.join(d, "x.delta"), buildDelta(base, edits));
  fs.writeFileSync(path.join(d, "dev.img"), base);
  const window = `0:${base.length}`;
  const run = apply(path.join(d, "x.delta"), path.join(d, "dev.img"), path.join(d, "undo.delta"), window);
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, /VERIFIED/);
  assert.deepEqual(fs.readFileSync(path.join(d, "dev.img")), expected);
  assert.equal((fs.statSync(path.join(d, "undo.delta")).mode & 0o777), 0o600, "the undo file is owner-only");
  // Applying again changes nothing (already applied), the undo file restores the original exactly.
  const again = apply(path.join(d, "x.delta"), path.join(d, "dev.img"), path.join(d, "undo-again.delta"), window);
  assert.equal(again.status, 0);
  assert.match(again.stdout, /Already applied/);
  const back = apply(path.join(d, "undo.delta"), path.join(d, "dev.img"), path.join(d, "undo2.delta"), window);
  assert.equal(back.status, 0, back.stderr);
  assert.deepEqual(fs.readFileSync(path.join(d, "dev.img")), base);
});

test("apply-delta refuses, and writes nothing, when the card changed, is another card, or the window is wrong", () => {
  const d = scratch("refuse");
  const base = randomImage(32);
  const edits = [{ offset: 4 * PAGE, data: crypto.randomBytes(PAGE) }, { offset: 10 * PAGE, data: crypto.randomBytes(PAGE) }];
  const delta = path.join(d, "x.delta");
  fs.writeFileSync(delta, buildDelta(base, edits));
  const window = `0:${base.length}`;
  const attempt = (image, name, win = window, extra = []) => {
    const dev = path.join(d, `${name}.img`);
    fs.writeFileSync(dev, image);
    const undo = path.join(d, `${name}.undo`);
    const run = apply(delta, dev, undo, win, extra);
    assert.notEqual(run.status, 0, `${name} must be refused`);
    assert.deepEqual(fs.readFileSync(dev), image, `${name}: a refused apply must not write`);
    assert.equal(fs.existsSync(undo), false, `${name}: no undo file for a refused apply`);
    return run.stderr;
  };
  // One byte differs inside the second range.
  const changed = Buffer.from(base);
  changed[10 * PAGE + 5] ^= 1;
  assert.match(attempt(changed, "changed"), /hold neither/);
  // A different disk signature, a different size, a repartitioned first sector.
  const other = Buffer.from(base);
  other[0x1b8] ^= 0xff;
  assert.match(attempt(other, "signature"), /different card/);
  assert.match(attempt(Buffer.concat([base, Buffer.alloc(PAGE)]), "size"), /size/);
  // A window that does not contain the ranges.
  assert.match(attempt(base, "window", `0:${8 * PAGE}`), /outside the permitted window/);
  // A regular file is not accepted without the explicit test flag the shell wrapper never passes.
  const dev = path.join(d, "plain.img");
  fs.writeFileSync(dev, base);
  const plain = spawnSync("python3", ["-I", applyPy, "apply", delta, "--device", dev, "--window", window, "--undo-out", path.join(d, "p.undo")], { encoding: "utf8" });
  assert.notEqual(plain.status, 0);
  assert.match(plain.stderr, /not a block device/);
  // An existing undo path is never overwritten.
  fs.writeFileSync(path.join(d, "taken.undo"), "x");
  const taken = apply(delta, dev, path.join(d, "taken.undo"), window);
  assert.notEqual(taken.status, 0);
  assert.deepEqual(fs.readFileSync(dev), base);
});

test("apply-delta rejects a damaged delta file", () => {
  const d = scratch("damaged");
  const base = randomImage(16);
  const good = buildDelta(base, [{ offset: 2 * PAGE, data: crypto.randomBytes(PAGE) }]);
  const dev = path.join(d, "dev.img");
  fs.writeFileSync(dev, base);
  for (const [name, bytes] of [["truncated", good.subarray(0, good.length - 1)], ["magic", Buffer.concat([Buffer.from("XXXXXXXX"), good.subarray(8)])]]) {
    const file = path.join(d, `${name}.delta`);
    fs.writeFileSync(file, bytes);
    const run = apply(file, dev, path.join(d, `${name}.undo`), `0:${base.length}`);
    assert.notEqual(run.status, 0, name);
  }
  assert.deepEqual(fs.readFileSync(dev), base);
});

/** A directory of fake lsblk/findfs/id so the wrapper's gates run without any device. */
function fakeTools() {
  const bin = scratch("fakebin");
  const script = (name, body) => {
    fs.writeFileSync(path.join(bin, name), `#!/bin/sh\n${body}\n`, { mode: 0o755 });
  };
  script("id", 'echo 0');
  script("findfs", 'echo /dev/fakedisk1');
  script("lsblk", `case "$*" in
  *PKNAME*) echo fakedisk ;;
  *TRAN*) echo "\${FAKE_TRAN:-usb}" ;;
  *PARTTYPE*) echo "\${FAKE_PARTTYPE:-0xe0}" ;;
  *LABEL*) printf '%s\\n' "\${FAKE_LABELS:-SWITCHTEST}" ;;
esac`);
  return bin;
}

function wrapper(deltaLabel, env) {
  const d = scratch("wrapper");
  const base = randomImage(8);
  const delta = path.join(d, "x.delta");
  fs.writeFileSync(delta, buildDelta(base, [{ offset: 2 * PAGE, data: crypto.randomBytes(PAGE) }], { label: deltaLabel }));
  const bin = fakeTools();
  const undo = path.join(d, "undo.delta");
  const run = spawnSync("bash", [applySh, "SWITCHTEST", delta, "--undo-out", undo, "--yes"], {
    encoding: "utf8",
    env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, ...env },
  });
  assert.equal(fs.existsSync(undo), false, "the wrapper must not create an undo file when it refuses");
  return run;
}

test("apply-delta.sh refuses a non-USB disk, the main card, the wrong card and a label-less delta", () => {
  const sata = wrapper("SWITCHTEST", { FAKE_TRAN: "sata" });
  assert.notEqual(sata.status, 0);
  assert.match(sata.stderr, /not a USB disk/);
  const main = wrapper("SWITCHTEST", { FAKE_LABELS: "SWITCHTEST\nSWITCH SD" });
  assert.notEqual(main.status, 0);
  assert.match(main.stderr, /holds a partition labelled/);
  const wrong = wrapper("SWITCHTEST", { FAKE_LABELS: "OTHERCARD" });
  assert.notEqual(wrong.status, 0);
  assert.match(wrong.stderr, /no partition labelled SWITCHTEST/);
  const targetsMain = wrapper("SWITCH SD", { FAKE_LABELS: "SWITCH SD" });
  assert.notEqual(targetsMain.status, 0);
  assert.match(targetsMain.stderr, /main card/);
  const noLabel = wrapper(null, {});
  assert.notEqual(noLabel.status, 0);
  assert.match(noLabel.stderr, /does not name a card label/);
});

test("apply-delta.sh with every gate satisfied stops at the missing block device and writes nothing", () => {
  const run = wrapper("SWITCHTEST", {});
  assert.notEqual(run.status, 0);
  assert.match(run.stderr, /fakedisk2 not found/);
  assert.doesNotMatch(run.stdout, /VERIFIED/);
  const notEmummc = wrapper("SWITCHTEST", { FAKE_PARTTYPE: "0xc" });
  assert.notEqual(notEmummc.status, 0);
});

test("apply-delta.sh writes only through the python tool and never uses the test flag or dd", () => {
  const code = strip(read(applySh));
  assert.doesNotMatch(code, /allow-regular-file/, "the wrapper must never pass the test-only flag");
  assert.doesNotMatch(code, /\bdd\b|of=\/dev|oflag=|>\s*"?\$\{?(disk|part)/, "the wrapper must not write a device itself");
  assert.match(code, /apply-delta\.py|\$helper/, "the wrapper must call the python tool");
  assert.match(code, /confirm APPLY/, "the wrapper must ask for confirmation unless --yes");
});
