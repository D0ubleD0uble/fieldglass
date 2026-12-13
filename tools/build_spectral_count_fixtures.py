#!/usr/bin/env python3
"""Build spectral messages whose value counts disagree with their truncation.

A triangular truncation `T` holds `(T+1)(T+2)` coefficient parts, real and
imaginary. A GRIB2 message states that count twice more, as §3's number of data
points (octets 7-10) and §5's number of values (octets 6-9), and template 5.51
states the unpacked subset's count as `TS` (octets 31-34), `(KS+1)(KS+2)`. A
GRIB1 message states no count: its data section's length is the only one. Before
#2062 the readers decoded by `T` whatever the counts said, and said nothing.

Every fixture here is a byte edit of a committed fixture, so it carries the
same coefficients:

- GRIB2, from `spectral_complex_t63.grib2` (5.51) and `spectral_simple_t63.grib2`
  (5.50): one count edited, or §7 grown or cut by eight octets with §7's and
  §0's lengths kept in step.
- GRIB1, from `spectral_complex_t63.grib1` and `spectral_simple_t63.grib1`: the
  data section grown or cut by eight octets (so it stays an even length), with
  its length and the indicator's total length kept in step.

The edit is the only change, so a reader that reports the wrong count, or none,
is the one at fault. The outputs sit beside their sources, named after them.

The pinned eccodes 2.34.1 is asked about each output only to record its
reaction in NOTICE.md (it is an oracle, not the definition of correct); this
script prints that reaction and asserts nothing about it.

Usage:  python3 tools/build_spectral_count_fixtures.py
Then:   python3 tools/regenerate-eccodes-snapshots.py
"""

from __future__ import annotations

import json
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
G2 = ROOT / "crates/fieldglass-grib2/tests/fixtures"
G1 = ROOT / "crates/fieldglass-grib1/tests/fixtures"


def u32(b: bytes | bytearray, at: int) -> int:
    return int.from_bytes(b[at : at + 4], "big")


def put_u32(b: bytearray, at: int, v: int) -> None:
    b[at : at + 4] = v.to_bytes(4, "big")


def grib2_sections(b: bytes | bytearray) -> dict[int, int]:
    """Offset of each section's first octet, by section number."""
    at = 16
    out: dict[int, int] = {}
    while b[at : at + 4] != b"7777":
        out[b[at + 4]] = at
        at += u32(b, at)
    return out


def grib2_edit(src: str, *, sec3_points=None, sec5_values=None, ts=None, sec7_delta=0) -> bytes:
    b = bytearray((G2 / src).read_bytes())
    s = grib2_sections(b)
    if sec3_points is not None:
        put_u32(b, s[3] + 6, sec3_points)
    if sec5_values is not None:
        put_u32(b, s[5] + 5, sec5_values)
    if ts is not None:
        put_u32(b, s[5] + 30, ts)
    if sec7_delta:
        at = s[7]
        length = u32(b, at)
        end = at + length
        if sec7_delta > 0:
            # Zero octets past the last value the truncation reads.
            b[end:end] = bytes(sec7_delta)
        else:
            del b[end + sec7_delta : end]
        put_u32(b, at, length + sec7_delta)
        # §0 octets 9-16: the message's total length.
        total = int.from_bytes(b[8:16], "big") + sec7_delta
        b[8:16] = total.to_bytes(8, "big")
    return bytes(b)


def u24(b: bytes | bytearray, at: int) -> int:
    return int.from_bytes(b[at : at + 3], "big")


def put_u24(b: bytearray, at: int, v: int) -> None:
    b[at : at + 3] = v.to_bytes(3, "big")


def grib1_edit(src: str, bds_delta: int) -> bytes:
    b = bytearray((G1 / src).read_bytes())
    pds = 8
    flag = b[pds + 7]
    at = pds + u24(b, pds)
    if flag & 0x80:  # GDS present
        at += u24(b, at)
    if flag & 0x40:  # BMS present
        at += u24(b, at)
    bds = at
    length = u24(b, bds)
    end = bds + length
    if bds_delta > 0:
        b[end:end] = bytes(bds_delta)
    else:
        del b[end + bds_delta : end]
    put_u24(b, bds, length + bds_delta)
    put_u24(b, 4, u24(b, 4) + bds_delta)
    return bytes(b)


# (name, bytes) for each output. T63 holds 4160 values; TS for KS = 20 is 462.
GRIB2 = {
    "spectral_complex_t63_values_100.grib2": lambda: grib2_edit(
        "spectral_complex_t63.grib2", sec5_values=100
    ),
    "spectral_complex_t63_values_9999.grib2": lambda: grib2_edit(
        "spectral_complex_t63.grib2", sec5_values=9999
    ),
    "spectral_complex_t63_points_100.grib2": lambda: grib2_edit(
        "spectral_complex_t63.grib2", sec3_points=100
    ),
    "spectral_complex_t63_ts_100.grib2": lambda: grib2_edit("spectral_complex_t63.grib2", ts=100),
    "spectral_complex_t63_data_long.grib2": lambda: grib2_edit(
        "spectral_complex_t63.grib2", sec7_delta=8
    ),
    "spectral_complex_t63_data_short.grib2": lambda: grib2_edit(
        "spectral_complex_t63.grib2", sec7_delta=-8
    ),
    "spectral_simple_t63_values_100.grib2": lambda: grib2_edit(
        "spectral_simple_t63.grib2", sec5_values=100
    ),
    "spectral_simple_t63_data_long.grib2": lambda: grib2_edit(
        "spectral_simple_t63.grib2", sec7_delta=8
    ),
    "spectral_simple_t63_data_short.grib2": lambda: grib2_edit(
        "spectral_simple_t63.grib2", sec7_delta=-8
    ),
}

GRIB1 = {
    "spectral_complex_t63_data_long.grib1": lambda: grib1_edit("spectral_complex_t63.grib1", 8),
    "spectral_complex_t63_data_short.grib1": lambda: grib1_edit("spectral_complex_t63.grib1", -8),
    "spectral_simple_t63_data_long.grib1": lambda: grib1_edit("spectral_simple_t63.grib1", 8),
    "spectral_simple_t63_data_short.grib1": lambda: grib1_edit("spectral_simple_t63.grib1", -8),
}


def eccodes_reaction(path: pathlib.Path) -> str:
    """What the pinned eccodes says when asked for the values' count and mean."""
    try:
        r = subprocess.run(
            ["grib_get", "-p", "numberOfValues,average", str(path)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=60,
            check=False,
        )
    except FileNotFoundError:
        return "eccodes not on PATH"
    if r.returncode < 0:
        return f"killed by signal {-r.returncode}: {r.stderr.strip()[:160]}"
    text = (r.stdout + r.stderr).strip().replace("\n", " | ")
    return f"exit {r.returncode}: {text[:200]}"


def write_source_oracle(fixture: str, source: str) -> None:
    """`<fixture>_expected.json`: the eccodes 2.34.1 values of `source`.

    For a fixture eccodes reads differently from its source (it counts a GRIB1
    section's values by its length), the source's values, which the edit did
    not touch, are the oracle. Copied from the source's committed snapshot.
    """
    snapshot = json.loads((G1 / f"{source}.eccodes.ref.json").read_text(encoding="utf-8"))
    block = snapshot["values"][0]
    expected = {"source": source, "count": block["count"], "sample": block["sample"]}
    path = G1 / fixture.replace(".grib1", "_expected.json")
    path.write_text(json.dumps(expected, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {path.relative_to(ROOT)}")


def main() -> None:
    for out_dir, table in ((G2, GRIB2), (G1, GRIB1)):
        for name, build in table.items():
            path = out_dir / name
            path.write_bytes(build())
            print(f"{path.relative_to(ROOT)}: {eccodes_reaction(path)}")
    write_source_oracle("spectral_simple_t63_data_long.grib1", "spectral_simple_t63.grib1")


if __name__ == "__main__":
    main()
