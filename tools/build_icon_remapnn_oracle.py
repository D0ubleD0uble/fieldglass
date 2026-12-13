#!/usr/bin/env python3
"""Record CDO's nearest-cell remap of the ICON-D2 fixture, the oracle for #420.

An ICON field placed by its CLAT and CLON is drawn by taking, for each pixel,
the value of the cell whose center is nearest on the sphere. CDO's `remapnn`
does the same for a field on an unstructured grid, so it is the reference for
`crates/fieldglass/tests/unstructured_attach.rs`. This script:

1. reads the 2 m temperature, CLAT and CLON of
   ``crates/fieldglass-grib2/tests/fixtures/icon_d2_*.grib2`` with the eccodes
   Python bindings (values in the file's own order, masked cells as missing);
2. writes them as one NetCDF field on an unstructured grid, the cell centers
   in the ``clat`` and ``clon`` coordinate variables ICON's own files use;
3. runs ``cdo remapnn`` onto a 0.1 degree latitude-longitude grid over
   47 to 54 N and 6 to 15 E (91 x 71 points, nodes on the window's edges,
   the convention a Fieldglass warp of that window samples), in a Debian
   bookworm container that installs Debian's ``cdo`` package;
4. writes the result, north row first, as
   ``crates/fieldglass/tests/fixtures/icon_d2_t_2m.remapnn.json``.

It needs Docker, eccodes and netCDF4 for Python, and network access for the
container's ``apt-get``. Run from the repo root::

    python3 tools/build_icon_remapnn_oracle.py
"""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import eccodes
import netCDF4
import numpy as np

HERE = Path(__file__).resolve().parent.parent
FIXTURES = HERE / "crates" / "fieldglass-grib2" / "tests" / "fixtures"
ORACLE = HERE / "crates" / "fieldglass" / "tests" / "fixtures" / "icon_d2_t_2m.remapnn.json"

#: The container CDO runs in: Debian bookworm, whose ``cdo`` package is 2.1.1.
IMAGE = "rust:1-slim-bookworm"

LAT_MIN, LAT_MAX, LON_MIN, LON_MAX = 47.0, 54.0, 6.0, 15.0
WIDTH, HEIGHT = 91, 71

GRID = f"""gridtype = lonlat
xsize    = {WIDTH}
ysize    = {HEIGHT}
xfirst   = {LON_MIN}
xinc     = 0.1
yfirst   = {LAT_MIN}
yinc     = 0.1
"""


def values(name: str) -> np.ndarray:
    """The one message of fixture `name`, as float64, masked cells NaN."""
    with open(FIXTURES / name, "rb") as f:
        gid = eccodes.codes_grib_new_from_file(f)
        try:
            eccodes.codes_set(gid, "missingValue", 1e20)
            out = np.array(eccodes.codes_get_values(gid), dtype=np.float64)
        finally:
            eccodes.codes_release(gid)
    out[out == 1e20] = np.nan
    return out


def main() -> int:
    if shutil.which("docker") is None:
        print("docker is not on PATH", file=sys.stderr)
        return 1
    t = values("icon_d2_t_2m.grib2")
    lat = values("icon_d2_clat.grib2")
    lon = values("icon_d2_clon.grib2")
    assert t.shape == lat.shape == lon.shape, (t.shape, lat.shape, lon.shape)

    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        with netCDF4.Dataset(work / "in.nc", "w", format="NETCDF4") as nc:
            nc.createDimension("ncells", t.size)
            clat = nc.createVariable("clat", "f8", ("ncells",))
            clat.standard_name = "latitude"
            clat.units = "radian"
            clat[:] = np.radians(lat)
            clon = nc.createVariable("clon", "f8", ("ncells",))
            clon.standard_name = "longitude"
            clon.units = "radian"
            clon[:] = np.radians(lon)
            v = nc.createVariable("t_2m", "f8", ("ncells",), fill_value=-9.0e33)
            v.coordinates = "clat clon"
            v.units = "K"
            v[:] = np.ma.masked_invalid(t)
        (work / "grid.txt").write_text(GRID, encoding="utf-8")
        script = (
            "apt-get update -qq >/dev/null && "
            "apt-get install -y -qq --no-install-recommends cdo >/dev/null && "
            "cdo --version 2>&1 | head -1 > /w/version.txt && "
            "cdo -s -f nc remapnn,/w/grid.txt /w/in.nc /w/out.nc"
        )
        subprocess.run(
            ["docker", "run", "--rm", "-v", f"{work}:/w", IMAGE, "sh", "-c", script],
            check=True,
        )
        version = (work / "version.txt").read_text(encoding="utf-8").strip()
        with netCDF4.Dataset(work / "out.nc") as nc:
            grid = np.ma.filled(nc.variables["t_2m"][:].astype(np.float64), np.nan)
            lats = np.array(nc.variables["lat"][:])
    grid = grid.reshape(HEIGHT, WIDTH)
    if lats[0] < lats[-1]:
        grid = grid[::-1]
    rows = [
        [None if np.isnan(x) else round(float(x), 4) for x in row] for row in grid
    ]
    ORACLE.write_text(
        json.dumps(
            {
                "source": "icon_d2_t_2m.grib2 placed by icon_d2_clat.grib2 and icon_d2_clon.grib2",
                "cdo": version,
                "operator": "remapnn",
                "bounds": [LAT_MIN, LAT_MAX, LON_MIN, LON_MAX],
                "width": WIDTH,
                "height": HEIGHT,
                "rows": "north first",
                "values": rows,
            },
            indent=1,
        )
        + "\n",
        encoding="utf-8",
    )
    print(f"wrote {ORACLE.relative_to(HERE)} ({version})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
