#!/usr/bin/env python3
# DEPRECATED: replaced by `switch-sd-mgr delta-apply` / `delta-undo` (Rust, same gates, all platforms). Kept until the Rust path has been used on a real card on each platform.
"""Applies a delta file (built by `switch-sd-mgr install --delta-out`) to a device or image.

Usage:
  apply-delta.py info DELTA [--field target.label]
      Prints the manifest summary or one field (never touches a device).
  apply-delta.py check DELTA --device PATH --window START:END [--allow-regular-file]
      Read-only: reports whether the device still holds the delta's old bytes.
  apply-delta.py apply DELTA --device PATH --window START:END --undo-out FILE [--allow-regular-file]
      Writes the delta's new bytes, but only if EVERY range still holds exactly the old bytes the delta
      was computed from. An undo file (the same format, old bytes as the new data) is written and
      verified BEFORE the first byte of the device changes; the device is read back and hashed after.

Safety rules (this tool is the only thing in the project that writes a card, so it is strict):
  * the device must be a block device (a regular file only with --allow-regular-file, which the
    shell wrapper never passes: it exists for tests);
  * its size, disk signature and first sector must match the delta's recorded target;
  * every range must lie inside both the delta's own window and --window (the emuMMC partition);
  * all old-byte hashes are verified before anything is written, a mismatch refuses everything;
  * the undo file is created owner-only and must not exist;
  * nothing is written outside the listed ranges.
Applying an undo file restores the card: it is a delta whose old bytes are the new bytes.
"""
import argparse
import hashlib
import json
import os
import stat
import struct
import sys

MAGIC = b"SSMDELT1"
PAGE = 4096
CHUNK = 1 << 20


def die(message):
    print(f"REFUSED: {message}", file=sys.stderr)
    sys.exit(1)


def align_up(value):
    return -(-value // PAGE) * PAGE


def read_manifest(path):
    with open(path, "rb") as f:
        head = f.read(16)
        if len(head) < 16 or head[:8] != MAGIC:
            die(f"{path} is not a delta file")
        (length,) = struct.unpack("<Q", head[8:])
        if not 0 < length <= 256 << 20:
            die(f"{path}: implausible manifest length")
        raw = f.read(length)
        if len(raw) != length:
            die(f"{path} is truncated inside its manifest")
    manifest = json.loads(raw)
    if manifest.get("format") != 1:
        die(f"unsupported delta format {manifest.get('format')}")
    data_start = align_up(16 + length)
    expect = data_start + sum(r["length"] for r in manifest["ranges"])
    if os.path.getsize(path) != expect:
        die(f"{path} has the wrong size (truncated or damaged)")
    check_structure(manifest)
    return manifest, data_start


def check_structure(manifest):
    start, end = manifest["window"]
    previous = 0
    data = 0
    for i, r in enumerate(manifest["ranges"]):
        stop = r["offset"] + r["length"]
        if r["offset"] % PAGE or r["length"] <= 0:
            die(f"range {i} is not page aligned or is empty")
        if r["offset"] < start or stop > end or stop > manifest["target"]["device_size"]:
            die(f"range {i} lies outside the delta's window")
        if r["offset"] < previous:
            die(f"range {i} overlaps or is out of order")
        if r["data_offset"] != data:
            die(f"range {i} has an inconsistent data offset")
        if len(r["old_sha256"]) != 64 or len(r["new_sha256"]) != 64:
            die(f"range {i} has a malformed hash")
        previous = stop
        data += r["length"]


def hash_range(fd, offset, length):
    h = hashlib.sha256()
    left, pos = length, offset
    while left:
        chunk = os.pread(fd, min(CHUNK, left), pos)
        if not chunk:
            die(f"short read at {pos:#x} (the device returned no data)")
        h.update(chunk)
        left -= len(chunk)
        pos += len(chunk)
    return h.hexdigest()


def open_device(path, allow_file):
    mode = os.stat(path).st_mode
    if not stat.S_ISBLK(mode) and not (allow_file and stat.S_ISREG(mode)):
        die(f"{path} is not a block device")
    return os.open(path, os.O_RDONLY)


def check_identity(fd, manifest):
    target = manifest["target"]
    size = os.lseek(fd, 0, os.SEEK_END)
    if size != target["device_size"]:
        die(f"device size {size} differs from the delta's target {target['device_size']}")
    first = os.pread(fd, 512, 0)
    if first[0x1B8:0x1BC].hex() != target["mbr_signature"]:
        die("the disk signature differs from the delta's target: this is a different card")
    if hashlib.sha256(first).hexdigest() != target["first_sector_sha256"]:
        die("the first sector differs from the delta's target: the card was repartitioned")


def parse_window(text):
    try:
        start, end = (int(x, 0) for x in text.split(":"))
    except ValueError:
        die("--window must be START:END in bytes")
    if not 0 <= start < end:
        die("--window is empty")
    return start, end


def classify(fd, manifest):
    old = new = 0
    bad = []
    for i, r in enumerate(manifest["ranges"]):
        now = hash_range(fd, r["offset"], r["length"])
        if now == r["old_sha256"]:
            old += 1
        elif now == r["new_sha256"]:
            new += 1
        else:
            bad.append(i)
    return old, new, bad


def enforce_windows(manifest, window):
    w0, w1 = window
    for i, r in enumerate(manifest["ranges"]):
        if r["offset"] < w0 or r["offset"] + r["length"] > w1:
            die(f"range {i} lies outside the permitted window {w0:#x}..{w1:#x}")


def chown_like_invoker(path):
    uid, gid = os.environ.get("SUDO_UID"), os.environ.get("SUDO_GID")
    if uid and gid and os.geteuid() == 0:
        os.chown(path, int(uid), int(gid))


def write_undo(fd, manifest, undo_path):
    """Builds the undo delta: the same ranges with the old bytes as data and old/new swapped."""
    undo = dict(manifest)
    undo["kind"] = "undo"
    undo["description"] = "undo of: " + manifest.get("description", "")
    undo["ranges"] = [
        dict(r, old_sha256=r["new_sha256"], new_sha256=r["old_sha256"]) for r in manifest["ranges"]
    ]
    raw = json.dumps(undo, separators=(",", ":")).encode()
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
    out = os.open(undo_path, flags, 0o600)
    try:
        os.write(out, MAGIC + struct.pack("<Q", len(raw)) + raw)
        used = 16 + len(raw)
        os.write(out, b"\0" * (align_up(used) - used))
        for r in manifest["ranges"]:
            left, pos = r["length"], r["offset"]
            h = hashlib.sha256()
            while left:
                chunk = os.pread(fd, min(CHUNK, left), pos)
                if not chunk:
                    die("short read while writing the undo file")
                h.update(chunk)
                os.write(out, chunk)
                left -= len(chunk)
                pos += len(chunk)
            if h.hexdigest() != r["old_sha256"]:
                die("the device changed while the undo file was written")
        os.fsync(out)
    except BaseException:
        os.close(out)
        os.unlink(undo_path)
        raise
    os.close(out)
    chown_like_invoker(undo_path)
    read_manifest(undo_path)  # the undo file must parse and have the right size


def cmd_info(args):
    manifest, _ = read_manifest(args.delta)
    if args.field:
        value = manifest
        for part in args.field.split("."):
            value = value[part]
        print("" if value is None else value)
        return
    total = sum(r["length"] for r in manifest["ranges"])
    t = manifest["target"]
    print(f"kind: {manifest['kind']}  ranges: {len(manifest['ranges'])}  bytes: {total}")
    print(f"target: label={t['label']} source={t['source']} size={t['device_size']} base_offset={t['base_offset']}")
    print(f"description: {manifest.get('description', '')}")


def cmd_check(args):
    manifest, _ = read_manifest(args.delta)
    window = parse_window(args.window)
    enforce_windows(manifest, window)
    fd = open_device(args.device, args.allow_regular_file)
    try:
        check_identity(fd, manifest)
        old, new, bad = classify(fd, manifest)
    finally:
        os.close(fd)
    print(f"ranges {len(manifest['ranges'])}: holding old bytes {old}, already applied {new}, mismatched {len(bad)}")
    sys.exit(0 if not bad and old == len(manifest["ranges"]) else 1)


def cmd_apply(args):
    manifest, data_start = read_manifest(args.delta)
    window = parse_window(args.window)
    enforce_windows(manifest, window)
    if not manifest["ranges"]:
        die("the delta has no ranges")
    if os.path.exists(args.undo_out):
        die(f"{args.undo_out} already exists")
    fd = open_device(args.device, args.allow_regular_file)
    try:
        check_identity(fd, manifest)
        old, new, bad = classify(fd, manifest)
        total = len(manifest["ranges"])
        if bad:
            die(f"{len(bad)} of {total} range(s) hold neither the old nor the new bytes: the card changed "
                f"since the delta was built (first: range {bad[0]}); nothing was written")
        if new == total:
            print("Already applied: every range holds the new bytes. Nothing to do.")
            return
        if old != total:
            die(f"only {old} of {total} range(s) hold the old bytes and {new} hold the new bytes: "
                "a partial apply; nothing was written")
        print(f"All {total} range(s) hold the old bytes. Writing the undo file {args.undo_out} ...")
        write_undo(fd, manifest, args.undo_out)
    finally:
        os.close(fd)
    # Write phase: the only place a device is opened for writing.
    wfd = os.open(args.device, os.O_RDWR)
    try:
        with open(args.delta, "rb") as data:
            written = 0
            for r in manifest["ranges"]:
                data.seek(data_start + r["data_offset"])
                left, pos = r["length"], r["offset"]
                h = hashlib.sha256()
                while left:
                    chunk = data.read(min(CHUNK, left))
                    if not chunk:
                        die("the delta file ended early")
                    h.update(chunk)
                    done = 0
                    while done < len(chunk):
                        done += os.pwrite(wfd, chunk[done:], pos + done)
                    left -= len(chunk)
                    pos += len(chunk)
                    written += len(chunk)
                if h.hexdigest() != r["new_sha256"]:
                    die("a range of the delta file does not match its recorded hash "
                        f"(stopped after {written} bytes; apply the undo file {args.undo_out})")
        os.fsync(wfd)
        os.posix_fadvise(wfd, 0, 0, os.POSIX_FADV_DONTNEED)
    finally:
        os.close(wfd)
    # Verify phase: a fresh read of every range.
    rfd = os.open(args.device, os.O_RDONLY)
    try:
        os.posix_fadvise(rfd, 0, 0, os.POSIX_FADV_DONTNEED)
        _, new, bad = classify(rfd, manifest)
    finally:
        os.close(rfd)
    if new != len(manifest["ranges"]):
        die(f"VERIFY FAILED: {len(bad)} range(s) do not read back as written; apply {args.undo_out} to restore")
    print(f"VERIFIED: {new} range(s), {sum(r['length'] for r in manifest['ranges'])} bytes written and read back.")
    print(f"Undo file: {args.undo_out}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("info")
    p.add_argument("delta")
    p.add_argument("--field", help="print one manifest field, for example target.label")
    for name in ("check", "apply"):
        p = sub.add_parser(name)
        p.add_argument("delta")
        p.add_argument("--device", required=True)
        p.add_argument("--window", required=True)
        p.add_argument("--allow-regular-file", action="store_true")
        if name == "apply":
            p.add_argument("--undo-out", required=True)
    args = parser.parse_args()
    {"info": cmd_info, "check": cmd_check, "apply": cmd_apply}[args.command](args)


if __name__ == "__main__":
    main()
