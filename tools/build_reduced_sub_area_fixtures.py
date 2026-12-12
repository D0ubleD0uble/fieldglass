#!/usr/bin/env python3
"""Build the reduced Gaussian sub-area fixtures (#1967).

An ECMWF MARS `area=` retrieval on a native reduced Gaussian grid cuts every
row to the longitudes inside the area and keeps the **global** list of points
per row: GRIB1 always reads `pl` that way, and GRIB2 says so with Code Table
3.11 code 1 ("numbers of points correspond to full coordinate circles"). The
message then stores fewer points than `sum(pl)`. eccodes derives how many
(`number_of_points_gaussian`), keeping the full-circle mesh `360/pl[j]` apart
and taking the points inside `[lo1, lo2]`.

This build cannot read such a grid yet (#1773). These fixtures are what the
refusal is tested on, so it is tested on files eccodes itself writes and reads.

Both are cut from the N32 fixtures the format crates already carry, to the
longitudes 0..90 on every row; 90 is on the mesh of the 128-point rows. The
values are `100*row + point`, so a point names its own place.

* `reduced_gg_n32_sub_area.grib1`, from `reduced_gg_n32.grib1`. GRIB1 has no
  Code Table 3.11, and eccodes recomputes `numberOfDataPoints` from the
  corners and the global `pl` itself.
* `reduced_gg_n32_sub_area.grib2`, from `reduced_gaussian_pressure_level.grib2`
  (interpretation code 1). GRIB2 states §3's count in octets 7-10, which
  eccodes does not recompute, so the builder sets it to the count the GRIB1
  cut derives: the same N32 `pl` and the same corners.

**Encode with the wheel, verify with the pin.** The PyPI wheel writes the
messages; eccodes 2.34.1 on PATH is the oracle that says what was written. The
builder asserts the keys below, among them `numberOfDataPointsExpected`,
eccodes' own count of an area cut, and that `grib_get_data` lists exactly the
stored points, all at longitudes in 0..90.

Usage:  python3 tools/build_reduced_sub_area_fixtures.py
Needs:  the `eccodes` PyPI wheel (encoding) and eccodes 2.34.1 on PATH (oracle).
"""

from __future__ import annotations

import pathlib
import subprocess
import sys

import eccodes as ec
import numpy as np

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "crates/fieldglass/tests/fixtures"
GRIB1_N32 = ROOT / "crates/fieldglass-grib1/tests/fixtures/reduced_gg_n32.grib1"
GRIB2_N32 = ROOT / "crates/fieldglass-grib2/tests/fixtures/reduced_gaussian_pressure_level.grib2"
# (source, output, whether a bitmap masks some points)
CASES = [
    (GRIB1_N32, OUT_DIR / "reduced_gg_n32_sub_area.grib1", False),
    (GRIB1_N32, OUT_DIR / "reduced_gg_n32_sub_area_bitmap.grib1", True),
    (GRIB2_N32, OUT_DIR / "reduced_gg_n32_sub_area.grib2", False),
]
LON_FIRST = 0.0
LON_LAST = 90.0
MISSING = 9999.0


def oracle(path: pathlib.Path, key: str) -> str:
    """Ask the *pinned* eccodes CLI what it reads back."""
    return subprocess.run(
        ["grib_get", "-p", key, str(path)],
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    ).stdout.strip()


def points_inside(pl: list[int]) -> list[int]:
    """Points of each full-circle row inside `[LON_FIRST, LON_LAST]`."""
    out = []
    for n in pl:
        step = 360.0 / n
        out.append(sum(1 for i in range(n) if LON_FIRST <= i * step <= LON_LAST + 1e-9))
    return out


def build(source: pathlib.Path, out: pathlib.Path, masked: bool) -> None:
    with source.open("rb") as f:
        handle = ec.codes_grib_new_from_file(f)
    try:
        edition = ec.codes_get(handle, "edition")
        pl = [int(n) for n in ec.codes_get_array(handle, "pl")]
        rows = points_inside(pl)
        total = sum(rows)
        ec.codes_set(handle, "longitudeOfFirstGridPointInDegrees", LON_FIRST)
        ec.codes_set(handle, "longitudeOfLastGridPointInDegrees", LON_LAST)
        if edition == 2:
            ec.codes_set(handle, "numberOfDataPoints", total)
        derived = ec.codes_get(handle, "numberOfDataPoints")
        if derived != total:
            raise SystemExit(f"{out.name}: eccodes derives {derived} points, expected {total}")
        values = [
            MISSING if masked and (7 * j + i) % 11 == 0 else float(100 * j + i)
            for j, n in enumerate(rows)
            for i in range(n)
        ]
        if masked:
            ec.codes_set(handle, "bitmapPresent", 1)
            ec.codes_set(handle, "missingValue", MISSING)
        ec.codes_set(handle, "bitsPerValue", 16)
        ec.codes_set_values(handle, np.array(values, dtype=np.float64))
        out.write_bytes(ec.codes_get_message(handle))
    finally:
        ec.codes_release(handle)

    present = sum(1 for v in values if v != MISSING)
    expected = {
        "gridType": "reduced_gg",
        "Nj": str(len(pl)),
        "numberOfDataPoints": str(total),
        # eccodes' own count of an area cut, which fieldglass-core's
        # `reduced_gaussian_sub_area_points` reproduces.
        "numberOfDataPointsExpected": str(total),
        "longitudeOfLastGridPointInDegrees": "90",
        "bitmapPresent": "1" if masked else "0",
    }
    if edition == 2 or not masked:
        # GRIB1's `numberOfValues` with a bitmap counts every grid point.
        expected["numberOfValues"] = str(present)
    if edition == 2:
        expected["interpretationOfNumberOfPoints"] = "1"
    for key, want in expected.items():
        got = oracle(out, key)
        if got != want:
            raise SystemExit(f"{out.name}: eccodes reads {key}={got!r}, expected {want!r}")
    listed = subprocess.run(
        ["grib_get_data", "-m", "MISS", "-F", "%.1f", str(out)],
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    ).stdout.split("\n")[1:]
    points = [line.split() for line in listed if line.strip()]
    if len(points) != total:
        raise SystemExit(f"{out.name}: grib_get_data lists {len(points)} points, not {total}")
    if not all(LON_FIRST <= float(p[1]) <= LON_LAST for p in points):
        raise SystemExit(f"{out.name}: a point lies outside {LON_FIRST}..{LON_LAST}")
    if [p[2] for p in points] != ["MISS" if v == MISSING else f"{v:.1f}" for v in values]:
        raise SystemExit(f"{out.name}: grib_get_data values differ from those written")
    print(
        f"{out.name}: {len(pl)} rows, {total} of sum(pl) = {sum(pl)} points, "
        f"{present} present "
        "(verified against the pin)",
        file=sys.stderr,
    )


def main() -> int:
    for source, out, masked in CASES:
        build(source, out, masked)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
