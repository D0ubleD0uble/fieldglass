#!/usr/bin/env python3
"""Build `southern_lambert.grib2`: a GRIB2 template 3.30 grid on a Lambert
cone that opens south (both standard parallels south of the equator), and its
lat/lon oracle (#1978).

The grid is 6 x 5 points, 100 km apart, first point 35 S 120 E, LoV 135 E,
Latin1 -10, Latin2 -40, LaD -25, on the WMO sphere of 6 371 229 m
(`shapeOfTheEarth` 6), the South Pole on the projection plane
(`projectionCentreFlag` 128) and rows scanned northwards (`scanningMode` 64).
Every value is 0: the fixture is for placement only.

It starts from eccodes' own `GRIB2.tmpl` sample and is written with
`grib_set`; the oracle is `grib_get_data -L` from the same eccodes, whose
`lambert_conformal` iterator geolocates every point. Needs eccodes' command
line tools on PATH (the repository pins 2.34.1). Run from the repository root.
"""

from __future__ import annotations

import json
import subprocess
import tempfile
from pathlib import Path

FIXTURES = Path("crates/fieldglass-grib2/tests/fixtures")
NAME = "southern_lambert.grib2"
KEYS = {
    "gridDefinitionTemplateNumber": 30,
}
GRID = {
    "shapeOfTheEarth": 6,
    "Nx": 6,
    "Ny": 5,
    "latitudeOfFirstGridPointInDegrees": -35,
    "longitudeOfFirstGridPointInDegrees": 120,
    "LaDInDegrees": -25,
    "LoVInDegrees": 135,
    "Latin1InDegrees": -10,
    "Latin2InDegrees": -40,
    "DxInMetres": 100000,
    "DyInMetres": 100000,
    "projectionCentreFlag": 128,
    "scanningMode": 64,
    "latitudeOfSouthernPoleInDegrees": -90,
    "longitudeOfSouthernPoleInDegrees": 0,
}


def run(*args: str) -> str:
    return subprocess.run(args, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def setting(keys: dict) -> str:
    return ",".join(f"{k}={v}" for k, v in keys.items())


def main() -> None:
    samples = run("codes_info", "-s").strip().splitlines()[-1]
    version = run("codes_info", "-v").strip()
    out = FIXTURES / NAME
    with tempfile.TemporaryDirectory() as tmp:
        step = Path(tmp) / "template.grib2"
        run("grib_set", "-s", setting(KEYS), f"{samples}/GRIB2.tmpl", str(step))
        gridded = Path(tmp) / "grid.grib2"
        run("grib_set", "-s", setting(GRID), str(step), str(gridded))
        # The template's data section still holds its own point count, so the
        # values are set to one 0 per point before anything reads them.
        rules = Path(tmp) / "values.rules"
        count = GRID["Nx"] * GRID["Ny"]
        rules.write_text(
            "set values = {" + ",".join(["0"] * count) + "};\n"
            f'write "{out}";\n',
            encoding="utf-8",
        )
        run("grib_filter", str(rules), str(gridded))
    lines = run("grib_get_data", "-L", "%.9f %.9f", str(out)).splitlines()
    points = []
    for line in lines[1:]:
        lat, lon, _value = line.split()
        points.append([float(lat), float(lon)])
    oracle = {
        "source": f"grib_get_data -L '%.9f %.9f' (eccodes {version})",
        "ni": GRID["Nx"],
        "nj": GRID["Ny"],
        "points_lat_lon": points,
    }
    (FIXTURES / f"{NAME}.latlon.json").write_text(
        json.dumps(oracle, indent=1) + "\n", encoding="utf-8"
    )
    print(f"{NAME}  {out.stat().st_size} bytes, {len(points)} points, eccodes {version}")


if __name__ == "__main__":
    main()
