#!/usr/bin/env python3
"""Build the GRIB2 §3.150 (HEALPix) fixture whose messages Fieldglass refuses
to place (#2119).

Three messages, each a copy of `healpix_n4_ring.grib2` with one statement of
section 3 changed and nothing else:

0. `Lo` (octets 36-39) coded missing, all ones (WMO Manual on Codes 92.1.4).
   Damage: the file does not say where the pixels go. Placement `refused`.
1. Grid point position (octet 40) 6, which code table 3.8 reserves. Damage
   too. Placement `refused`.
2. Grid point position 0, triangle vertices, which code table 3.8 defines and
   this build does not place. Placement `unsupported`.

The values stay the ramp (pixel `k` holds `k`), and `Grib2Reader` still
decodes them; only where they land is refused. The messages are concatenated,
so one file carries both kinds and a reader's message list shows them side by
side.

No oracle beyond eccodes' metadata snapshot: the refusal is read off the
bytes against the code tables, which this script states.

Usage:  python3 tools/build_grib2_healpix_refused_fixture.py
"""

from __future__ import annotations

import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "crates/fieldglass-grib2/tests/fixtures"
SOURCE = "healpix_n4_ring.grib2"
TARGET = "healpix_n4_ring_refused.grib2"

# (octet of section 3, counted from one, bytes written there)
EDITS = [
    (36, b"\xff\xff\xff\xff"),  # Lo coded missing
    (40, bytes([6])),  # grid point position 6, reserved
    (40, bytes([0])),  # grid point position 0, defined and not placed
]


def section3(data: bytes) -> int:
    """Offset of section 3 in a single-message GRIB2 file."""
    at = 16  # section 0
    while at + 5 <= len(data):
        length = int.from_bytes(data[at : at + 4], "big")
        if data[at + 4] == 3:
            return at
        at += length
    raise SystemExit("no section 3")


def main() -> int:
    source = (FIXTURES / SOURCE).read_bytes()
    s3 = section3(source)
    if int.from_bytes(source[s3 + 12 : s3 + 14], "big") != 150:
        raise SystemExit(f"{SOURCE}: not template 3.150")
    # The source states the standard grid: Lo 45, position 4, scanning 0.
    if (
        int.from_bytes(source[s3 + 35 : s3 + 39], "big") != 45_000_000
        or source[s3 + 39] != 4
        or source[s3 + 41] != 0
    ):
        raise SystemExit(f"{SOURCE}: not the standard grid")
    out = bytearray()
    for octet, patch in EDITS:
        message = bytearray(source)
        message[s3 + octet - 1 : s3 + octet - 1 + len(patch)] = patch
        out += message
    (FIXTURES / TARGET).write_bytes(bytes(out))
    print(f"{TARGET}: {len(EDITS)} messages, {len(out)} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
