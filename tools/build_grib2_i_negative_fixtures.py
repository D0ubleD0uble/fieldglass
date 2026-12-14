#!/usr/bin/env python3
"""Build GRIB2 grids whose rows scan east to west (Flag Table 3.4 bit 1).

Two committed fixtures are copied with `iScansNegatively` set and their first
and last longitudes swapped, so each grid covers the same area as before but
its columns run from east to west:

* `regular_latlon_surface.grib2` (template 3.0) becomes
  `i_negative_latlon.grib2`: Lo1 = 30, Lo2 = 0, Di = 2.
* `rotated_latlon_surface.grib2` (template 3.1) becomes
  `i_negative_rotated_latlon.grib2`, likewise in the rotated frame.

The values are left as they were: the fixtures exist for where their points
are, not for what they hold.

For each, eccodes' `latitudes` and `longitudes` at a sample of points are
written to `<name>.eccodes.coords.json`: the whole first and last rows and
a few points between, each keyed by its `(i, j)` in the order the message
stores them. They are the oracle for where an east-to-west grid's points
are, for the day Fieldglass places one.

Usage:  python3 tools/build_grib2_i_negative_fixtures.py
Needs:  eccodes (PyPI wheel; 2.48.0 wrote the committed files), in the
        pre-commit venv.
"""

from __future__ import annotations

import json
import pathlib

import eccodes

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "crates" / "fieldglass-grib2" / "tests" / "fixtures"

CASES = [
    ("regular_latlon_surface.grib2", "i_negative_latlon.grib2"),
    ("rotated_latlon_surface.grib2", "i_negative_rotated_latlon.grib2"),
]


def build(source: str, target: str) -> None:
    with open(FIXTURES / source, "rb") as f:
        handle = eccodes.codes_grib_new_from_file(f)
    try:
        lo1 = eccodes.codes_get(handle, "longitudeOfFirstGridPoint")
        lo2 = eccodes.codes_get(handle, "longitudeOfLastGridPoint")
        eccodes.codes_set(handle, "iScansNegatively", 1)
        eccodes.codes_set(handle, "longitudeOfFirstGridPoint", lo2)
        eccodes.codes_set(handle, "longitudeOfLastGridPoint", lo1)
        message = eccodes.codes_get_message(handle)
        (FIXTURES / target).write_bytes(message)
        ni = eccodes.codes_get(handle, "Ni")
        nj = eccodes.codes_get(handle, "Nj")
        lats = eccodes.codes_get_array(handle, "latitudes")
        lons = eccodes.codes_get_array(handle, "longitudes")
        sample = [(i, 0) for i in range(ni)] + [(i, nj - 1) for i in range(ni)]
        sample += [(ni // 2, nj // 2), (1, 1), (ni - 2, nj - 2)]
        coords = {
            "eccodes": eccodes.codes_get_api_version(),
            "Ni": ni,
            "Nj": nj,
            "scanningMode": eccodes.codes_get(handle, "scanningMode"),
            "points": [
                {
                    "i": i,
                    "j": j,
                    "lat": round(float(lats[j * ni + i]), 9),
                    "lon": round(float(lons[j * ni + i]), 9),
                }
                for i, j in sample
            ],
        }
    finally:
        eccodes.codes_release(handle)
    out = FIXTURES / f"{target}.eccodes.coords.json"
    out.write_text(json.dumps(coords, indent=1) + "\n", encoding="utf-8")
    print(f"{target}: {len(message)} bytes, Lo1 {lo2} Lo2 {lo1}, iScansNegatively 1")


def main() -> None:
    for source, target in CASES:
        build(source, target)


if __name__ == "__main__":
    main()
