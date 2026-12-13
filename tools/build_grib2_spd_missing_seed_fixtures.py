#!/usr/bin/env python3
"""Build the GRIB2 template 5.3 fixtures whose spatial-differencing seeds are
missing (#2067).

Template 5.3 stores the first `order` scaled values (the seeds) verbatim and
every later value as a difference. When the point that would hold a seed is
missing, the seeds go on the first `order` points that carry a value. The
2.34.1 pin predates later decode fixes in eccodes' complex packing, so the value
oracle here is the eccodes 2.48 PyPI wheel, not the CLI pin. The builder also decodes every fixture with the pinned CLI and records
whether it agrees.

Three fixtures, each 20 x 10 = 200 points on a regular lat/lon grid:

- ``spd1_mvm1_seed_missing.grib2``: order 1, missing-value management 1, the
  point that would hold the seed (index 0) and index 57 missing.
- ``spd2_mvm1_seeds_missing.grib2``: order 2, management 1, indexes 0 and 1
  (both seed points) and 133 missing.
- ``spd2_bitmap_leading_masked.grib2``: order 2 behind a section 6 bitmap that
  masks indexes 0-2 and 90, so the seeds land on the first points it keeps.

Each gets a sibling ``<name>_expected.json`` holding every decoded value
(``null`` for a missing point), which the Rust test compares one by one.
The ``.eccodes.ref.json`` metadata snapshots come from
``tools/regenerate-eccodes-snapshots.py`` on the pin.

Usage:  python3 tools/build_grib2_spd_missing_seed_fixtures.py
Needs:  the `eccodes` PyPI wheel (2.48+) and eccodes 2.34.1 on PATH.
"""

from __future__ import annotations

import json
import math
import subprocess
import sys
from pathlib import Path

import eccodes as ec
import numpy as np

FIXTURES = (
    Path(__file__).resolve().parent.parent
    / "crates"
    / "fieldglass-grib2"
    / "tests"
    / "fixtures"
)
SAMPLE = Path("/usr/share/eccodes/samples/regular_ll_sfc_grib2.tmpl")
NI, NJ = 20, 10
MISSING = 9999.0

CASES = [
    # name, order, bitmap, missing indexes
    ("spd1_mvm1_seed_missing", 1, False, [0, 57]),
    ("spd2_mvm1_seeds_missing", 2, False, [0, 1, 133]),
    ("spd2_bitmap_leading_masked", 2, True, [0, 1, 2, 90]),
]


def pinned_values(path: Path) -> list[float | None]:
    """The pinned CLI's decode, printed at full double precision."""
    out = subprocess.run(
        ["grib_get_data", "-F", "%.15g", "-m", "9999", str(path)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    ).stdout
    vals: list[float | None] = []
    for line in out.strip().splitlines()[1:]:
        v = line.split()[2]
        vals.append(None if v == "9999" else float(v))
    return vals


def field() -> list[float]:
    """A smooth field with a little texture, so differences are not all equal."""
    return [
        round(
            280.0
            + 12.0 * math.sin(i / 3.0)
            + 9.0 * math.cos(j / 2.0)
            + 0.37 * ((7 * i + 3 * j) % 5),
            2,
        )
        for j in range(NJ)
        for i in range(NI)
    ]


def build(name: str, order: int, bitmap: bool, missing: list[int]) -> None:
    out = FIXTURES / f"{name}.grib2"
    values = field()
    for k in missing:
        values[k] = MISSING
    with SAMPLE.open("rb") as source:
        h = ec.codes_grib_new_from_file(source)
    try:
        ec.codes_set(h, "Ni", NI)
        ec.codes_set(h, "Nj", NJ)
        ec.codes_set(h, "latitudeOfFirstGridPointInDegrees", 45.0)
        ec.codes_set(h, "longitudeOfFirstGridPointInDegrees", 0.0)
        ec.codes_set(h, "latitudeOfLastGridPointInDegrees", 0.0)
        ec.codes_set(h, "longitudeOfLastGridPointInDegrees", 38.0)
        ec.codes_set(h, "iDirectionIncrementInDegrees", 2.0)
        ec.codes_set(h, "jDirectionIncrementInDegrees", 5.0)
        ec.codes_set(h, "numberOfDataPoints", NI * NJ)
        ec.codes_set(h, "packingType", "grid_complex_spatial_differencing")
        ec.codes_set(h, "orderOfSpatialDifferencing", order)
        ec.codes_set(h, "bitsPerValue", 12)
        ec.codes_set(h, "missingValue", MISSING)
        if bitmap:
            ec.codes_set(h, "bitmapPresent", 1)
        ec.codes_set_values(h, np.array(values, dtype=np.float64))
        out.write_bytes(ec.codes_get_message(h))
    finally:
        ec.codes_release(h)

    # Re-read the written bytes with the wheel, so the oracle is what a reader
    # of the committed file gets, not what the encoder held in memory.
    with out.open("rb") as source:
        h = ec.codes_grib_new_from_file(source)
    try:
        ec.codes_set(h, "missingValue", MISSING)
        decoded = [float(v) for v in ec.codes_get_values(h)]
        got = {
            k: ec.codes_get(h, k)
            for k in (
                "dataRepresentationTemplateNumber",
                "orderOfSpatialDifferencing",
                "missingValueManagementUsed",
                "bitmapPresent",
            )
        }
    finally:
        ec.codes_release(h)
    assert got["dataRepresentationTemplateNumber"] == 3, (name, got)
    assert got["orderOfSpatialDifferencing"] == order, (name, got)
    assert got["bitmapPresent"] == (1 if bitmap else 0), (name, got)
    if not bitmap:
        assert got["missingValueManagementUsed"] == 1, (name, got)
    oracle_values = [None if v == MISSING else v for v in decoded]
    found = [i for i, v in enumerate(oracle_values) if v is None]
    assert found == missing, (name, found)
    assert len(oracle_values) == NI * NJ

    # The pin, as a second opinion. A disagreement is a finding, not noise.
    pinned = pinned_values(out)
    diffs = [
        i
        for i, (a, b) in enumerate(zip(oracle_values, pinned))
        if (a is None) != (b is None) or (a is not None and abs(a - b) > 1e-9)
    ]
    oracle = {
        "count": len(oracle_values),
        "missing_count": len(missing),
        "missing_indexes": missing,
        "tolerance_absolute": 1e-9,
        "order": order,
        "values": oracle_values,
        "source": (
            "eccodes 2.48 PyPI wheel codes_get_values on the committed bytes; "
            "null is a missing point. The 2.34.1 pin "
            + ("agrees at every point" if not diffs else f"differs at indexes {diffs}")
            + ". Provenance in NOTICE.md."
        ),
    }
    (FIXTURES / f"{name}_expected.json").write_text(
        json.dumps(oracle, indent=1) + "\n", encoding="utf-8"
    )
    print(f"{out.name}: {out.stat().st_size} bytes, pin diffs: {diffs}", file=sys.stderr)


def main() -> int:
    if not SAMPLE.is_file():
        raise SystemExit(f"{SAMPLE} is missing; install eccodes' sample files")
    print(f"eccodes wheel {ec.codes_get_api_version()}", file=sys.stderr)
    for case in CASES:
        build(*case)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
