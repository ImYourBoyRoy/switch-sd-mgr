#!/usr/bin/env python3
# DEPRECATED: replaced by `switch-sd-mgr device-hash` (Rust, same gates, all platforms). Kept until the Rust path has been used on a real card on each platform.
"""SHA-256 of a file or block device, read in large chunks with the page cache dropped as it goes.

Usage:
  hash-device.py PATH [LENGTH [START]]          hash LENGTH bytes (default: all) from START (default 0)
  hash-device.py --consistency PATH START LENGTH [PASSES]
                                                read the same region several times with direct I/O and
                                                report whether every pass gives the same digest
Prints "<hex digest> <bytes hashed>" (or the per-pass digests for --consistency). Read-only.

Why this exists: the system `dd` rejects `iflag=direct` on some machines, and a hash of empty input
(e3b0c442...) is easy to mistake for a real mismatch. This tool fails loudly on a short read.
"""
import hashlib
import mmap
import os
import sys

CHUNK = 8 << 20


def hash_range(path, length=None, start=0):
    fd = os.open(path, os.O_RDONLY)
    try:
        h = hashlib.sha256()
        done = 0
        pos = start
        while length is None or done < length:
            want = CHUNK if length is None else min(CHUNK, length - done)
            data = os.pread(fd, want, pos)
            if not data:
                break
            h.update(data)
            done += len(data)
            pos += len(data)
            if done % (256 << 20) == 0:
                os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
        if length is not None and done != length:
            sys.exit(f"short read: wanted {length} bytes, got {done}")
        if done == 0:
            sys.exit("read nothing: wrong device, wrong offset, or the card was removed")
        return h.hexdigest(), done
    finally:
        os.close(fd)


def consistency(path, start, length, passes=3):
    chunk = 1 << 20
    buf = mmap.mmap(-1, chunk)  # page-aligned, as O_DIRECT requires
    digests = []
    for _ in range(passes):
        fd = os.open(path, os.O_RDONLY | os.O_DIRECT)
        try:
            h = hashlib.sha256()
            done = 0
            while done < length:
                n = os.preadv(fd, [buf], start + done)
                if n <= 0:
                    sys.exit("short direct read")
                h.update(buf[: min(n, length - done)])
                done += n
            digests.append(h.hexdigest()[:16])
        finally:
            os.close(fd)
    return digests


def main(argv):
    if len(argv) >= 5 and argv[1] == "--consistency":
        digests = consistency(argv[2], int(argv[3]), int(argv[4]), int(argv[5]) if len(argv) > 5 else 3)
        print(argv[2], "pass digests:", digests, "CONSISTENT" if len(set(digests)) == 1 else "INCONSISTENT READS")
        return 0 if len(set(digests)) == 1 else 2
    if len(argv) < 2:
        sys.exit(__doc__)
    length = int(argv[2]) if len(argv) > 2 else None
    start = int(argv[3]) if len(argv) > 3 else 0
    digest, count = hash_range(argv[1], length, start)
    print(digest, count)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
