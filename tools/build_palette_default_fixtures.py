#!/usr/bin/env python3
"""Build the fixtures the default palettes are tested on (#1972).

A difference map defaults to the diverging `balance` map over a range
symmetric about 0, and a direction to the cyclic `phase` map over 0-360. The
tests need a direction field whose values they know, and two fields whose
difference is signed and lopsided, so a range symmetric about 0 is not the
data's own. No committed fixture has either.

`palette_defaults.grib2`, eight messages on one 5° global grid of 72 x 36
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
    3  the spread of an ensemble's wind direction at 10 m (template 4.12,
       derived forecast 4, `Spread of all members`), 5 to 60 degrees. Its
       parameter and units are the direction's, but it is no bearing.
    4  the standard deviation over 6 hours of the wind direction at 10 m
       (template 4.8, statistical process 6), 5 to 60 degrees: no bearing
       either.
    5  the ensemble mean of the wind direction at 10 m (template 4.12,
       derived forecast 0, averaged over 6 hours): message 0's values. A
       mean of a direction is a direction.
    6  the change in wind direction at 10 m over 6 hours (template 4.8,
       statistical process 8, difference start minus end), about -55 to
       55 degrees: a difference of bearings, which is not one.
    7  the probability that the wind direction at 10 m is above 180 degrees
       (template 4.9, probability type 1, above the upper limit), 0 to 100:
       a probability, not a bearing.

`palette_wind_from_direction.nc`, NetCDF classic: the same wind direction
as `wdir(lat, lon)`, with `standard_name = "wind_from_direction"` and
`units = "degree"`, and CF `lat` and `lon` coordinates. The direction is
recognized there by its CF standard name rather than a GRIB table's name.
Two more variables on the same grid:

    cdir  a current direction, `sea_water_velocity_to_direction` in
          `degree`, over -180 to 180: the same bearings, less 360 above 180,
          stored as `short` with `scale_factor = 0.01` and a packed
          `valid_range` of -18000 to 18000 (-180 to 180 unpacked). Its first
          four points are -180, -179.9, 179.9 and 180.
    mwd   a mean wave direction with no `standard_name`, only ERA5's
          `long_name = "Mean wave direction"` and `units = "Degree true"`.
    wdir_sd  the standard deviation over time of the wind direction:
          `standard_name = "wind_from_direction"` and `units = "degree"`, as
          `wdir`, with `cell_methods = "time: standard_deviation"`, 5 to 60
          degrees. Its CF cell methods say it is no bearing.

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


def spread() -> list[float]:
    """5 to 60 degrees, to the tenth: a spread or a deviation of a direction."""
    return [
        round(32.5 + 27.5 * math.sin(math.radians(lat * 2)) * math.cos(math.radians(lon)), 1)
        for lat in LATS
        for lon in LONS
    ]


def grib2_message(
    category: int,
    number: int,
    level: int,
    values: list[float],
    template: list[tuple[str, int]] | None = None,
) -> bytes:
    h = eccodes.codes_grib_new_from_samples("regular_ll_sfc_grib2")
    try:
        for key, value in (template or []) + [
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


def write_netcdf(path: pathlib.Path, values: list[float], deviation: list[float]) -> None:
    signed = [v - 360.0 if v > 180.0 else v for v in values]
    signed[0:4] = [-180.0, -179.9, 179.9, 180.0]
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
        cdir = ds.createVariable("cdir", "i2", ("lat", "lon"))
        cdir.set_auto_maskandscale(False)
        cdir.standard_name = "sea_water_velocity_to_direction"
        cdir.units = "degree"
        cdir.scale_factor = np.float32(0.01)
        cdir.valid_range = np.array([-18000, 18000], dtype=np.int16)
        cdir[:] = np.array([round(v * 100) for v in signed], dtype=np.int16).reshape(NJ, NI)
        mwd = ds.createVariable("mwd", "f4", ("lat", "lon"))
        mwd.long_name = "Mean wave direction"
        mwd.units = "Degree true"
        mwd[:] = np.array(values, dtype=np.float32).reshape(NJ, NI)
        wdir_sd = ds.createVariable("wdir_sd", "f4", ("lat", "lon"))
        wdir_sd.standard_name = "wind_from_direction"
        wdir_sd.units = "degree"
        wdir_sd.cell_methods = "time: standard_deviation"
        wdir_sd[:] = np.array(deviation, dtype=np.float32).reshape(NJ, NI)


# Template 4.12, a derived forecast of an ensemble over a time range; the
# range is six hours averaged.
def derived(kind: int) -> list[tuple[str, int]]:
    return [
        ("productDefinitionTemplateNumber", 12),
        ("derivedForecast", kind),
        ("numberOfForecastsInEnsemble", 50),
        ("typeOfStatisticalProcessing", 0),
        ("lengthOfTimeRange", 6),
    ]


ENSEMBLE_SPREAD = derived(4)
ENSEMBLE_MEAN = derived(0)
# Template 4.8, a statistic over six hours: here the standard deviation.
STANDARD_DEVIATION = [
    ("productDefinitionTemplateNumber", 8),
    ("typeOfStatisticalProcessing", 6),
    ("lengthOfTimeRange", 6),
]
# Template 4.8 again: the change over six hours, start minus end.
DIFFERENCE = [
    ("productDefinitionTemplateNumber", 8),
    ("typeOfStatisticalProcessing", 8),
    ("lengthOfTimeRange", 6),
]
# Template 4.9, a probability: above an upper limit of 180 (scale 0).
PROBABILITY = [
    ("productDefinitionTemplateNumber", 9),
    ("probabilityType", 1),
    ("scaleFactorOfUpperLimit", 0),
    ("scaledValueOfUpperLimit", 180),
    ("typeOfStatisticalProcessing", 0),
    ("lengthOfTimeRange", 6),
]


def change() -> list[float]:
    """About -55 to 55 degrees, to the tenth: a change of a direction."""
    return [round(2.0 * v - 65.0, 1) for v in spread()]


def probability() -> list[float]:
    """0 to 100, to the tenth: a probability in percent."""
    return [round(100.0 * v / 360.0, 1) for v in direction()]


def main() -> None:
    wdir = direction()
    a = temperature_a()
    b = [round(x - d, 1) for x, d in zip(a, bump())]
    grib = b"".join(
        [
            grib2_message(2, 0, 10, wdir),
            grib2_message(0, 0, 2, a),
            grib2_message(0, 0, 2, b),
            grib2_message(2, 0, 10, spread(), ENSEMBLE_SPREAD),
            grib2_message(2, 0, 10, spread(), STANDARD_DEVIATION),
            grib2_message(2, 0, 10, wdir, ENSEMBLE_MEAN),
            grib2_message(2, 0, 10, change(), DIFFERENCE),
            grib2_message(2, 0, 10, probability(), PROBABILITY),
        ]
    )
    (OUT / "palette_defaults.grib2").write_bytes(grib)
    write_netcdf(OUT / "palette_wind_from_direction.nc", wdir, spread())
    print(f"wrote {OUT / 'palette_defaults.grib2'} ({len(grib)} bytes)")
    print(f"wrote {OUT / 'palette_wind_from_direction.nc'}")


if __name__ == "__main__":
    main()
