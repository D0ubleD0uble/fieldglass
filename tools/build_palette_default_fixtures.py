#!/usr/bin/env python3
"""Build the fixtures the default palettes are tested on (#1972).

A difference map defaults to the diverging `balance` map over a range
symmetric about 0, and a direction to the cyclic `phase` map over 0-360. The
tests need a direction field whose values they know, and two fields whose
difference is signed and lopsided, so a range symmetric about 0 is not the
data's own. No committed fixture has either.

`palette_defaults.grib2`, three messages on one 5° global grid of 72 x 36
points (regular lat/lon, 87.5°N to 87.5°S, 0° to 355°E), simple packing
with a decimal scale factor of 1 and 16 bits, so every value below is exact
to the tenth:

    0  wind direction (GRIB2 0-2-0, WDIR, `degree true`) at 10 m: the
       bearing a wind circling a low at 50°N 180°E blows from, in [0, 360).
       Its first four points, along the top row, are set to 0, 0.1, 359.9
       and 360, which the tests read back.
    1  temperature (0-0-0) at 2 m: 280 K plus a smooth pattern.
    2  temperature at 2 m: message 1 less a bump that runs from -3 K to
       +8 K, so message 1 minus message 2 is the bump, whose range (-3 to 8)
       is not symmetric about 0 and whose symmetric range is -8 to 8.

`palette_wind_from_direction.nc`, NetCDF classic: the same wind direction
as `wdir(lat, lon)`, with `standard_name = "wind_from_direction"` and
`units = "degree"`, and CF `lat` and `lon` coordinates. The direction is
recognized there by its CF standard name rather than a GRIB table's name.

Usage:  python3 tools/build_palette_default_fixtures.py
Needs:  eccodes (the PyPI wheel, 2.48.0 was used), numpy and netCDF4.
"""

from __future__ import annotations

import math
import pathlib

import eccodes
import netCDF4
import numpy as np

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "crates/fieldglass/tests/fixtures"

NI, NJ = 72, 36
LATS = [87.5 - 5.0 * j for j in range(NJ)]
LONS = [5.0 * i for i in range(NI)]


def direction() -> list[float]:
    """The bearing a counter-clockwise wind circling a low at 50°N 180°E
    blows from, in degrees in [0, 360), to the tenth."""
    out = []
    for lat in LATS:
        for lon in LONS:
            dx = (lon - 180.0) * math.cos(math.radians(lat))
            dy = lat - 50.0
            # The wind blows counter-clockwise round the low, so toward a
            # bearing 90° left of the one pointing away from the center;
            # it comes from the opposite bearing.
            away = math.degrees(math.atan2(dx, dy))
            toward = away - 90.0
            frm = (toward + 180.0) % 360.0
            out.append(round(frm, 1) % 360.0)
    # The four values the tests read back, at the first four points.
    out[0:4] = [0.0, 0.1, 359.9, 360.0]
    return out


def temperature_a() -> list[float]:
    return [
        round(280.0 + 20.0 * math.cos(math.radians(lat)) + 3.0 * math.sin(math.radians(2 * lon)), 1)
        for lat in LATS
        for lon in LONS
    ]


def bump() -> list[float]:
    """-3 K to +8 K: a warm bump over the North Atlantic, a cool one over the
    Pacific, both to the tenth."""
    out = []
    for lat in LATS:
        for lon in LONS:
            warm = 8.0 * math.exp(-(((lat - 45.0) / 15.0) ** 2 + ((lon - 330.0) / 25.0) ** 2))
            cool = -3.0 * math.exp(-(((lat + 10.0) / 20.0) ** 2 + ((lon - 200.0) / 30.0) ** 2))
            out.append(round(warm + cool, 1))
    # Pin the extremes, so the range is exactly -3 to 8.
    out[NI * 9 + 66] = 8.0
    out[NI * 20 + 40] = -3.0
    return out


def grib2_message(category: int, number: int, level: int, values: list[float]) -> bytes:
    h = eccodes.codes_grib_new_from_samples("regular_ll_sfc_grib2")
    try:
        for key, value in [
            ("centre", 98),
            ("dataDate", 20261201),
            ("dataTime", 0),
            ("Ni", NI),
            ("Nj", NJ),
            ("latitudeOfFirstGridPointInDegrees", LATS[0]),
            ("longitudeOfFirstGridPointInDegrees", LONS[0]),
            ("latitudeOfLastGridPointInDegrees", LATS[-1]),
            ("longitudeOfLastGridPointInDegrees", LONS[-1]),
            ("iDirectionIncrementInDegrees", 5.0),
            ("jDirectionIncrementInDegrees", 5.0),
            ("discipline", 0),
            ("parameterCategory", category),
            ("parameterNumber", number),
            ("typeOfFirstFixedSurface", 103),
            ("scaleFactorOfFirstFixedSurface", 0),
            ("scaledValueOfFirstFixedSurface", level),
            ("packingType", "grid_simple"),
            ("decimalScaleFactor", 1),
            ("bitsPerValue", 16),
        ]:
            if isinstance(value, float):
                eccodes.codes_set_double(h, key, value)
            elif isinstance(value, str):
                eccodes.codes_set_string(h, key, value)
            else:
                eccodes.codes_set_long(h, key, value)
        eccodes.codes_set_values(h, values)
        return eccodes.codes_get_message(h)
    finally:
        eccodes.codes_release(h)


def write_netcdf(path: pathlib.Path, values: list[float]) -> None:
    path.unlink(missing_ok=True)
    with netCDF4.Dataset(path, "w", format="NETCDF3_CLASSIC") as ds:
        ds.createDimension("lat", NJ)
        ds.createDimension("lon", NI)
        lat = ds.createVariable("lat", "f4", ("lat",))
        lat.units = "degrees_north"
        lat.standard_name = "latitude"
        lat[:] = LATS
        lon = ds.createVariable("lon", "f4", ("lon",))
        lon.units = "degrees_east"
        lon.standard_name = "longitude"
        lon[:] = LONS
        wdir = ds.createVariable("wdir", "f4", ("lat", "lon"))
        wdir.standard_name = "wind_from_direction"
        wdir.units = "degree"
        wdir[:] = np.array(values, dtype=np.float32).reshape(NJ, NI)


def main() -> None:
    wdir = direction()
    a = temperature_a()
    b = [round(x - d, 1) for x, d in zip(a, bump())]
    grib = b"".join(
        [
            grib2_message(2, 0, 10, wdir),
            grib2_message(0, 0, 2, a),
            grib2_message(0, 0, 2, b),
        ]
    )
    (OUT / "palette_defaults.grib2").write_bytes(grib)
    write_netcdf(OUT / "palette_wind_from_direction.nc", wdir)
    print(f"wrote {OUT / 'palette_defaults.grib2'} ({len(grib)} bytes)")
    print(f"wrote {OUT / 'palette_wind_from_direction.nc'}")


if __name__ == "__main__":
    main()
