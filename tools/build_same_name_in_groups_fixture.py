#!/usr/bin/env python3
"""Build the NetCDF-4 fixture of one variable name in two groups (#1071).

`Session::variable` finds a variable by its name or by the end of its
path-qualified name. A file can hold the same name in two groups, and then
the end of the name (`t2m`) could mean either variable: the lookup refuses it
and names both. This writes the smallest file that has that, with the
canonical Unidata ``netCDF4`` library:

  * root dimensions ``lat`` (3) and ``lon`` (4) with their coordinate
    variables, used by every variable below,
  * a root variable ``msl``,
  * group ``/analysis`` with a variable ``t2m``,
  * group ``/forecast`` with a variable ``t2m`` and a variable ``msl``.

So ``t2m`` is the end of two paths and the whole name of none (refused), and
``msl`` is the whole name of the root variable and the end of
``forecast/msl`` (the whole name wins).

Run from the repo root (needs ``netCDF4`` and ``numpy``):

    python3 tools/build_same_name_in_groups_fixture.py
"""
from __future__ import annotations

from pathlib import Path

import netCDF4
import numpy as np

PATH = Path("crates/fieldglass/tests/fixtures/netcdf4_same_name_in_groups.nc")


def grid_variable(group, name: str, units: str, offset: float) -> None:
    variable = group.createVariable(name, "f4", ("lat", "lon"))
    variable.units = units
    variable[:] = (np.arange(3 * 4, dtype="f4") + offset).reshape(3, 4)


def build(path: Path) -> None:
    with netCDF4.Dataset(path, "w", format="NETCDF4") as f:
        f.title = "fieldglass fixture: one variable name in two groups"
        f.createDimension("lat", 3)
        f.createDimension("lon", 4)
        lat = f.createVariable("lat", "f4", ("lat",))
        lat.units = "degrees_north"
        lat.standard_name = "latitude"
        lat[:] = [10.0, 20.0, 30.0]
        lon = f.createVariable("lon", "f4", ("lon",))
        lon.units = "degrees_east"
        lon.standard_name = "longitude"
        lon[:] = [100.0, 110.0, 120.0, 130.0]

        grid_variable(f, "msl", "Pa", 100000.0)
        grid_variable(f.createGroup("analysis"), "t2m", "K", 280.0)
        forecast = f.createGroup("forecast")
        grid_variable(forecast, "t2m", "K", 290.0)
        grid_variable(forecast, "msl", "Pa", 101000.0)


if __name__ == "__main__":
    build(PATH)
    print(f"wrote {PATH} ({PATH.stat().st_size} bytes)")
