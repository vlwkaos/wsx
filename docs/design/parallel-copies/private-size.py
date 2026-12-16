#!/usr/bin/env python3
"""The disk a folder really holds on APFS. ref: docs/design/parallel-copies.md

    private-size.py <folder>...

Per folder: `apparent_mb` is what `du` adds up (a cloned file counts in full in every clone),
`private_mb` is what deleting the folder would give back: the sum of each file's
`ATTR_CMNEXT_PRIVATESIZE` (getattrlist(2)), the blocks no other file shares. `unread` counts the
files the call refused: `private_mb` is that much too low. Read only.
"""
import ctypes
import json
import os
import struct
import sys

LIBC = ctypes.CDLL("/usr/lib/libSystem.dylib", use_errno=True)
ATTR_BIT_MAP_COUNT = 5
ATTR_CMNEXT_PRIVATESIZE = 0x00000008
FSOPT_NOFOLLOW = 0x00000001
FSOPT_ATTR_CMN_EXTENDED = 0x00000020
# ^ struct attrlist: bitmapcount, reserved, commonattr, volattr, dirattr, fileattr, forkattr.
REQUEST = struct.pack("HHIIIII", ATTR_BIT_MAP_COUNT, 0, 0, 0, 0, 0, ATTR_CMNEXT_PRIVATESIZE)


def private_bytes(path):
    reply = ctypes.create_string_buffer(12)
    code = LIBC.getattrlist(os.fsencode(path), REQUEST, reply, 12,
                            FSOPT_NOFOLLOW | FSOPT_ATTR_CMN_EXTENDED)
    return struct.unpack("=Iq", reply.raw)[1] if code == 0 else None


def measure(folder):
    seen, apparent, private, files, unread = set(), 0, 0, 0, 0
    for root, _, names in os.walk(folder):
        for name in names:
            path = os.path.join(root, name)
            try:
                stat = os.lstat(path)
            except OSError:
                continue
            if stat.st_ino in seen:
                continue
            seen.add(stat.st_ino)
            files += 1
            apparent += stat.st_blocks * 512
            own = private_bytes(path)
            if own is None:
                unread += 1
            else:
                private += own
    return {"folder": folder, "files": files, "unread": unread,
            "apparent_mb": round(apparent / 1048576), "private_mb": round(private / 1048576)}


if __name__ == "__main__":
    for folder in sys.argv[1:] or sys.exit(__doc__):
        print(json.dumps(measure(folder)))
