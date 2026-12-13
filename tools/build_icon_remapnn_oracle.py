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
   in the ``clat`` and ``clon`` coordinate variables ICON's own files use,
   with CLAT in degrees beside it as a second field;
3. runs ``cdo remapnn`` onto two 0.1 degree latitude-longitude grids (nodes
   on each window's edges, the convention a Fieldglass warp of that window
   samples), in a Debian bookworm container that installs Debian's ``cdo``
   package: one inside the domain, over 47 to 54 N and 6 to 15 E (91 x 71
   points), and one across its northern rim, over 56 to 59.5 N and 8 to 14 E
   (61 x 36 points), where the temperature masks its boundary cells and the
   grid ends at 58.16 N;
4. writes each result, north row first, under
   ``crates/fieldglass/tests/fixtures/``: the temperature inside the domain
   as ``icon_d2_t_2m.remapnn.json`` and across the rim as
   ``icon_d2_t_2m.remapnn_rim.json``, and CLAT across the rim as
   ``icon_d2_clat.remapnn_rim.json``.

The temperature masks every boundary cell, so past the grid's edge its
nearest cell is always a masked one, and both tools give no value there
whatever their rule for points off the grid. CLAT masks nothing, so its remap
shows that rule.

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
OUT = HERE / "crates" / "fieldglass" / "tests" / "fixtures"

#: The container CDO runs in: Debian bookworm, whose ``cdo`` package is 2.1.1.
IMAGE = "rust:1-slim-bookworm"

#: The windows, (lat_min, lat_max, lon_min, lon_max), at 0.1 degree.
WINDOWS = {
    "inside": (47.0, 54.0, 6.0, 15.0),
    "rim": (56.0, 59.5, 8.0, 14.0),
}

#: Each oracle: its file name, its window, the NetCDF variable remapped, and
#: the GRIB2 fixture that variable's values are from.
OUTPUTS = [
    ("icon_d2_t_2m.remapnn.json", "inside", "t_2m", "icon_d2_t_2m.grib2"),
    ("icon_d2_t_2m.remapnn_rim.json", "rim", "t_2m", "icon_d2_t_2m.grib2"),
    ("icon_d2_clat.remapnn_rim.json", "rim", "clat_deg", "icon_d2_clat.grib2"),
]


def shape(window: tuple[float, float, float, float]) -> tuple[int, int]:
    """`(width, height)` of a 0.1 degree grid with nodes on the edges."""
    lat_min, lat_max, lon_min, lon_max = window
    return round((lon_max - lon_min) * 10) + 1, round((lat_max - lat_min) * 10) + 1


def grid_text(window: tuple[float, float, float, float]) -> str:
    """The CDO grid description of `window`."""
    width, height = shape(window)
    return (
        f"gridtype = lonlat\nxsize    = {width}\nysize    = {height}\n"
        f"xfirst   = {window[2]}\nxinc     = 0.1\n"
        f"yfirst   = {window[0]}\nyinc     = 0.1\n"
    )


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
            d = nc.createVariable("clat_deg", "f8", ("ncells",), fill_value=-9.0e33)
            d.coordinates = "clat clon"
            d.units = "degrees_north"
            d[:] = lat
        commands = []
        for key, window in WINDOWS.items():
            (work / f"{key}.txt").write_text(grid_text(window), encoding="utf-8")
            commands.append(f"cdo -s -f nc remapnn,/w/{key}.txt /w/in.nc /w/{key}.nc")
        script = " && ".join(
            [
                "apt-get update -qq >/dev/null",
                "apt-get install -y -qq --no-install-recommends cdo >/dev/null",
                "cdo --version 2>&1 | head -1 > /w/version.txt",
                *commands,
            ]
        )
        subprocess.run(
            ["docker", "run", "--rm", "-v", f"{work}:/w", IMAGE, "sh", "-c", script],
            check=True,
        )
        version = (work / "version.txt").read_text(encoding="utf-8").strip()
        for name, key, variable, fixture in OUTPUTS:
            with netCDF4.Dataset(work / f"{key}.nc") as nc:
                grid = np.ma.filled(nc.variables[variable][:].astype(np.float64), np.nan)
                lats = np.array(nc.variables["lat"][:])
            write(name, WINDOWS[key], fixture, version, grid, lats)
    return 0


def write(
    name: str,
    window: tuple[float, float, float, float],
    fixture: str,
    version: str,
    grid: np.ndarray,
    lats: np.ndarray,
) -> None:
    """Write one oracle, north row first."""
    width, height = shape(window)
    grid = grid.reshape(height, width)
    if lats[0] < lats[-1]:
        grid = grid[::-1]
    rows = [
        [None if np.isnan(x) else round(float(x), 4) for x in row] for row in grid
    ]
    out = OUT / name
    out.write_text(
        json.dumps(
            {
                "source": f"{fixture} placed by icon_d2_clat.grib2 and icon_d2_clon.grib2",
                "cdo": version,
                "operator": "remapnn",
                "bounds": list(window),
                "width": width,
                "height": height,
                "rows": "north first",
                "values": rows,
            },
            indent=1,
        )
        + "\n",
        encoding="utf-8",
    )
    print(f"wrote {out.relative_to(HERE)} ({version})")


if __name__ == "__main__":
    sys.exit(main())
