#!/usr/bin/env python3
"""Build the GRIB files whose decode pins each error class #1061 and #2155 set.

A section the format does not allow is `decode`, and a valid one this build
does not read is `unsupported` (#1061, #2155). The Rust tests patch committed
fixtures in memory; the conformance suite names its fixtures by path, so the
cases that hold every host to the same classes need committed files. Each
message is a committed fixture with one or two octets changed.

`error_classes.grib2`, one message per case:

| Message | Cut from | Change | Decode |
| --- | --- | --- | --- |
| 0 | `ieee32_regular_latlon.grib2` | §1 tables version 35, §5 precision 0 (Code Table 5.7 reserves it) | `decode` |
| 1 | `ieee32_regular_latlon.grib2` | §1 tables version 36, §5 precision 0 | `unsupported` |
| 2 | `complex_regular_latlon.grib2` | §5 missing-value management 3 (Code Table 5.5 reserves it) | `decode` |
| 3 | `complex_spd2_regular_latlon.grib2` | §5 order of spatial differencing 3 (Code Table 5.6 reserves it) | `decode` |
| 4 | `regular_latlon_surface.grib2` | §5 bits per value 33 | `unsupported` |

`error_classes.grib1`, one message per case:

| Message | Built from | Decode |
| --- | --- | --- |
| 0 | a PDS and a 0-bit BDS with no grid description, grid number 255 | `decode` |
| 1 | the same, grid number 7, a predefined grid this build does not know | `unsupported` |
| 2 | `j_consecutive_latlon.grib1`, BDS bits per value 33 | `unsupported` |

The fixtures cut from are eccodes test data and samples (Apache 2.0);
provenance in ``crates/fieldglass/tests/fixtures/NOTICE.md``.

Run from the repo root::

    python3 tools/build_conformance_error_class_fixtures.py
"""

from __future__ import annotations

import hashlib
import struct
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
GRIB2 = HERE / "crates" / "fieldglass-grib2" / "tests" / "fixtures"
GRIB1 = HERE / "crates" / "fieldglass-grib1" / "tests" / "fixtures"
OUT = HERE / "crates" / "fieldglass" / "tests" / "fixtures"

#: The files these are cut from, pinned by SHA-256.
PINNED = {
    "ieee32_regular_latlon.grib2": "cdb46527b9b011ccc0ae4aecd9e7aef5e544a4dd285a815add41a43c4d671f57",
    "complex_regular_latlon.grib2": "39972dd7038df91e1f9da480da3c4171bfaf70f27685d4aafb7d83ea8177c4bc",
    "complex_spd2_regular_latlon.grib2": "0c4f52c48ac24e3ae9aec9ec3f4ce3420c7633432b78bc2b881800ae2c51af9d",
    "regular_latlon_surface.grib2": "8d586747e47d33a9b727136914965de0faa92d8f95ba50afbb5dcd5bdd3f1e61",
    "j_consecutive_latlon.grib1": "ca2d785baf014b49298c9c6606dfe0d6cc75953b4904cb005510cb03ebf91214",
}


def read_pinned(directory: Path, name: str) -> bytes:
    body = (directory / name).read_bytes()
    got = hashlib.sha256(body).hexdigest()
    if got != PINNED[name]:
        raise SystemExit(f"{name}: SHA-256 {got} is not the pinned {PINNED[name]}")
    return body


def grib2_section(message: bytes, number: int) -> int:
    """The offset of section `number` of a one-message GRIB2 file."""
    if message[:4] != b"GRIB" or message[7] != 2:
        raise SystemExit("not a GRIB2 message")
    (total,) = struct.unpack(">Q", message[8:16])
    if total != len(message):
        raise SystemExit("not exactly one message")
    at = 16
    while message[at : at + 4] != b"7777":
        (length,) = struct.unpack(">I", message[at : at + 4])
        if message[at + 4] == number:
            return at
        at += length
    raise SystemExit(f"no section {number}")


def patched(message: bytes, edits: list[tuple[int, int, int, int]]) -> bytes:
    """`message` with each `(section, octet, was, value)` applied; `octet` is
    1-based within the section, and `was` the value it must hold first."""
    out = bytearray(message)
    for section, octet, was, value in edits:
        at = grib2_section(message, section) + octet - 1
        if out[at] != was:
            raise SystemExit(f"§{section} octet {octet} is {out[at]}, not {was}")
        out[at] = value
    return bytes(out)


def grib2_messages() -> bytes:
    ieee = read_pinned(GRIB2, "ieee32_regular_latlon.grib2")
    complex_ = read_pinned(GRIB2, "complex_regular_latlon.grib2")
    spd2 = read_pinned(GRIB2, "complex_spd2_regular_latlon.grib2")
    simple = read_pinned(GRIB2, "regular_latlon_surface.grib2")
    version = ieee[grib2_section(ieee, 1) + 9]
    precision = 1  # §5 octet 12 of template 5.4: 32-bit IEEE
    return b"".join(
        [
            patched(ieee, [(1, 10, version, 35), (5, 12, precision, 0)]),
            patched(ieee, [(1, 10, version, 36), (5, 12, precision, 0)]),
            # Template 5.2 octet 23, missing-value management: 0, none.
            patched(complex_, [(5, 23, 0, 3)]),
            # Template 5.3 octet 48, order of spatial differencing: 2.
            patched(spd2, [(5, 48, 2, 3)]),
            # Template 5.0 octet 20, bits per value.
            patched(simple, [(5, 20, simple[grib2_section(simple, 5) + 19], 33)]),
        ]
    )


def grib1_no_grid(number: int) -> bytes:
    """A GRIB1 message with no grid description and PDS grid `number`: a
    28-octet PDS of zeros but its length and grid, and a 0-bit BDS."""
    pds = bytearray(28)
    pds[0:3] = (28).to_bytes(3, "big")
    pds[6] = number  # octet 7: grid number; octet 8 flags 0, no GDS or BMS
    # BDS: length 12, flags 0 (grid point, simple, float), E = 0, R = 0.0,
    # 0 bits a value, one octet of padding.
    bds = (12).to_bytes(3, "big") + bytes(9)
    body = bytes(pds) + bds + b"7777"
    return b"GRIB" + (8 + len(body)).to_bytes(3, "big") + b"\x01" + body


def grib1_messages() -> bytes:
    simple = bytearray(read_pinned(GRIB1, "j_consecutive_latlon.grib1"))
    if simple[:4] != b"GRIB" or simple[7] != 1:
        raise SystemExit("not a GRIB1 message")

    def length(at: int) -> int:
        return int.from_bytes(simple[at : at + 3], "big")

    pds = 8
    flags = simple[pds + 7]
    if flags != 0x80:
        raise SystemExit("expected a GDS and no bitmap")
    bds = pds + length(pds)
    bds += length(bds)
    if simple[bds + 10] != 16:
        raise SystemExit(f"bits per value is {simple[bds + 10]}, not 16")
    simple[bds + 10] = 33
    return grib1_no_grid(255) + grib1_no_grid(7) + bytes(simple)


def write(name: str, body: bytes) -> None:
    (OUT / name).write_bytes(body)
    print(f"wrote {name} ({len(body)} bytes, sha256 {hashlib.sha256(body).hexdigest()})")


def main() -> int:
    if not GRIB2.is_dir() or not OUT.is_dir():
        raise SystemExit("run from the repo root")
    write("error_classes.grib2", grib2_messages())
    write("error_classes.grib1", grib1_messages())
    return 0


if __name__ == "__main__":
    sys.exit(main())
