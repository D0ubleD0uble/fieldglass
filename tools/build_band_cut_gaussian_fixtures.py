#!/usr/bin/env python3
"""Build the band-cut regular Gaussian fixtures and their lat/lon oracles
(#1986).

A regular Gaussian grid (GRIB2 template 3.40) may be cut to a band of rows, or
to one row. eccodes places its rows on the Gauss-Legendre nodes that
`latitudeOfFirstGridPoint` names and runs on toward `latitudeOfLastGridPoint`;
it refuses a first latitude that is no node. These two files are for checking
that this build places the same rows:

* `band_cut_gaussian_n8.grib2`: N = 8 (16 nodes), 16 columns, rows 3 to 7 of
  the nodes, 49.060719 N down to 5.45204 N.
* `single_row_gaussian_n8.grib2`: the same columns on one row, node 5,
  27.259208 N.
* `off_node_band_gaussian_n8.grib2`: three rows from 30 N to 10 N, which are
  no Gaussian latitudes. eccodes refuses to place it (`Failed to find index for
  latitude=30`), so there is no oracle file; the fixture is what a reader's
  decline is tested on.

The node latitudes are the Gauss-Legendre roots of order 16 in degrees, to the
microdegree a GRIB2 corner holds. Every value is 0: the files are for
placement only. Each starts from eccodes' own `gg_sfc_grib2.tmpl` sample and is
written with `grib_set` and `grib_filter`; the oracle is
`grib_get_data -L '%.9f %.9f'` from the same eccodes, which geolocates every
point. Needs eccodes' command line tools on PATH (the repository pins 2.34.1).
Run from the repository root.
"""

from __future__ import annotations

import json
import subprocess
import tempfile
from pathlib import Path

FIXTURES = Path("crates/fieldglass-grib2/tests/fixtures")
NI = 16
CASES = {
    "band_cut_gaussian_n8.grib2": {
        "nj": 5,
        "first": 49.060719,
        "last": 5.45204,
    },
    "single_row_gaussian_n8.grib2": {
        "nj": 1,
        "first": 27.259208,
        "last": 27.259208,
    },
    "off_node_band_gaussian_n8.grib2": {
        "nj": 3,
        "first": 30.0,
        "last": 10.0,
        "refused": True,
    },
}


def run(*args: str) -> str:
    return subprocess.run(
        args, check=True, capture_output=True, text=True, encoding="utf-8"
    ).stdout


def main() -> None:
    samples = run("codes_info", "-s").strip().splitlines()[-1]
    version = run("codes_info", "-v").strip()
    for name, case in CASES.items():
        out = FIXTURES / name
        count = NI * case["nj"]
        keys = {
            "gridType": "regular_gg",
            "N": 8,
            "Ni": NI,
            "Nj": case["nj"],
            "latitudeOfFirstGridPointInDegrees": case["first"],
            "latitudeOfLastGridPointInDegrees": case["last"],
            "longitudeOfFirstGridPointInDegrees": 0,
            "longitudeOfLastGridPointInDegrees": 337.5,
            "numberOfDataPoints": count,
            "numberOfValues": count,
        }
        with tempfile.TemporaryDirectory() as tmp:
            gridded = Path(tmp) / "grid.grib2"
            run(
                "grib_set",
                "-s",
                ",".join(f"{k}={v}" for k, v in keys.items()),
                f"{samples}/gg_sfc_grib2.tmpl",
                str(gridded),
            )
            rules = Path(tmp) / "values.rules"
            rules.write_text(
                "set values = {" + ",".join(["0"] * count) + "};\n"
                f'write "{out}";\n',
                encoding="utf-8",
            )
            run("grib_filter", str(rules), str(gridded))
        if case.get("refused"):
            # eccodes cannot iterate this grid, which is the point.
            print(f"{name}  {out.stat().st_size} bytes, refused by eccodes {version}")
            continue
        points = []
        for line in run("grib_get_data", "-L", "%.9f %.9f", str(out)).splitlines()[1:]:
            lat, lon, _value = line.split()
            points.append([float(lat), float(lon)])
        assert len(points) == count, (name, len(points))
        oracle = {
            "source": f"grib_get_data -L '%.9f %.9f' (eccodes {version})",
            "ni": NI,
            "nj": case["nj"],
            "points_lat_lon": points,
        }
        (FIXTURES / f"{name}.latlon.json").write_text(
            json.dumps(oracle, indent=1) + "\n", encoding="utf-8"
        )
        print(f"{name}  {out.stat().st_size} bytes, {count} points, eccodes {version}")


if __name__ == "__main__":
    main()
