#!/usr/bin/env python3
"""Build the placement fixtures for projection parameters (#1978) and their
GDAL oracles.

Two sets, one per format that states a projection by its parameters:

* `crates/fieldglass-geotiff/tests/fixtures/crs/`: one small GeoTIFF per
  supported projection method and per raster-space case (PixelIsArea and
  PixelIsPoint, GeoTIFF 1.0 and 1.1, north-up and south-up, a rotated
  transform). Each is written by GDAL's own `gdal_translate` with an explicit
  geotransform (`-a_gt`) and CRS (`-a_srs`), so the tags are the ones GDAL
  writes, not ours. `crs.gdal.ref.json` holds, per file, what `gdalinfo -json`
  reports for its geotransform and `AREA_OR_POINT`, and where `gdaltransform`
  puts the center of each corner pixel and of the middle pixel.
* `crates/fieldglass-netcdf/tests/fixtures/cf_projected_mappings.nc`: one
  variable per CF `grid_mapping` the placement reads, plus the ones it must
  refuse, written with netCDF4-python. `cf_projected_mappings.nc.gdal.ref.json`
  holds, per variable, where GDAL puts the cells at the four corners and the
  middle of the grid: `gdaltransform` takes the cell's own `x` and `y`
  coordinate values (in metres) to longitude and latitude, from the PROJ
  string each mapping's CF attributes name (CF 1.11 Appendix F, written out
  by hand below as `proj`). The pinned image is GDAL's small build, which
  has no netCDF driver, so it cannot read the attributes itself.

The pixel and line GDAL is asked for are its own corner-based ones, so the
center of pixel `(i, j)` is `(i + 0.5, j + 0.5)` whatever the raster type.
`gdaltransform` prints longitude first for every target here: the targets
are PROJ strings (`+proj=longlat ...`), whose axis order is easting first.

GDAL 3.12.2, from the official Docker image pinned by digest (the same pin as
`tools/build_geotiff_fixtures.py`), run with no network. The tests need
neither GDAL nor the network: the fixtures and oracles are committed.

Run from the repository root:

    python3 tools/build_crs_fixtures.py
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
GEOTIFF = REPO / "crates" / "fieldglass-geotiff" / "tests" / "fixtures" / "crs"
NETCDF = REPO / "crates" / "fieldglass-netcdf" / "tests" / "fixtures"
CF_NAME = "cf_projected_mappings.nc"

GDAL_IMAGE = (
    "ghcr.io/osgeo/gdal@sha256:885caba325a405ab08793feba1510170ef19d9758c41849f8554ac97e7221dd3"
)
GDAL_VERSION = "3.12.2"

SPHERE = "+R=6371229"
LONLAT_SPHERE = f"+proj=longlat {SPHERE} +no_defs"
LONLAT_WGS84 = "+proj=longlat +datum=WGS84 +no_defs"
LONLAT_GRS80 = "+proj=longlat +ellps=GRS80 +no_defs"

# 7 x 5 pixels: odd both ways, so the middle of the raster is a pixel center.
WIDTH, HEIGHT = 7, 5

# name -> (source CRS, geotransform, AREA_OR_POINT, extra creation options,
#          geographic CRS the oracle reports in). The geotransform is GDAL's:
# (x of the top-left corner, pixel width, row rotation, y of the top-left
# corner, column rotation, pixel height), corner-based whatever the raster type.
GEOTIFFS: dict[str, tuple[str, list[float], str, list[str], str]] = {
    # Geographic, 0.5 degrees, north-up: written as tie point and pixel scale.
    "latlon_area": ("EPSG:4326", [47.5, 0.5, 0, -16.0, 0, -0.5], "Area", [], LONLAT_WGS84),
    # The same raster as PixelIsPoint: GDAL writes the tie point at the first
    # pixel's center and RasterPixelIsPoint, so the placement must not move.
    "latlon_point": ("EPSG:4326", [47.5, 0.5, 0, -16.0, 0, -0.5], "Point", [], LONLAT_WGS84),
    # The same raster as GeoTIFF 1.1. Model space is longitude then latitude in
    # both versions (OGC 19-008r4 section 7.3), whatever EPSG:4326's own order.
    "latlon_v11": (
        "EPSG:4326", [47.5, 0.5, 0, -16.0, 0, -0.5], "Area", ["GEOTIFF_VERSION=1.1"], LONLAT_WGS84,
    ),
    # South-up: the first row is the southernmost. GDAL writes a positive
    # pixel height as a ModelTransformation, since the pixel scale is unsigned
    # in its writer.
    "latlon_south_up": ("EPSG:4326", [47.5, 0.5, 0, -18.5, 0, 0.5], "Area", [], LONLAT_WGS84),
    # A rotated transform, which the placement refuses.
    "latlon_rotated": ("EPSG:4326", [47.5, 0.5, 0.1, -16.0, 0.1, -0.5], "Area", [], LONLAT_WGS84),
    # Web Mercator, 500 km pixels.
    "web_mercator": (
        "EPSG:3857", [-2.0e6, 5.0e5, 0, 7.0e6, 0, -5.0e5], "Area", [], LONLAT_WGS84,
    ),
    # Mercator on a sphere with a latitude of true scale and a false origin.
    "mercator_sphere": (
        f"+proj=merc +lat_ts=30 +lon_0=100 +x_0=1000 +y_0=2000 {SPHERE} +units=m +no_defs",
        [-1.5e6, 3.0e5, 0, 3.0e6, 0, -3.0e5], "Area", [], LONLAT_SPHERE,
    ),
    # UTM zone 33N, 10 km pixels.
    "utm33n_area": (
        "EPSG:32633", [300000.0, 10000.0, 0, 5600000.0, 0, -10000.0], "Area", [], LONLAT_WGS84,
    ),
    "utm33n_point": (
        "EPSG:32633", [300000.0, 10000.0, 0, 5600000.0, 0, -10000.0], "Point", [], LONLAT_WGS84,
    ),
    "utm33n_south_up": (
        "EPSG:32633", [300000.0, 10000.0, 0, 5550000.0, 0, 10000.0], "Area", [], LONLAT_WGS84,
    ),
    # ETRS89-extended / LAEA Europe, 100 km pixels.
    "laea_europe": (
        "EPSG:3035", [3500000.0, 1.0e5, 0, 3500000.0, 0, -1.0e5], "Area", [], LONLAT_GRS80,
    ),
    # Lambert conformal conic, two standard parallels, on a sphere.
    "lcc_sphere": (
        f"+proj=lcc +lat_1=33 +lat_2=45 +lat_0=40 +lon_0=-97 +x_0=500000 +y_0=300000 {SPHERE}"
        " +units=m +no_defs",
        [-1.5e6, 5.0e5, 0, 1.0e6, 0, -5.0e5], "Area", [], LONLAT_SPHERE,
    ),
    # The same on a cone that opens south (both parallels south, n < 0).
    "lcc_south_sphere": (
        f"+proj=lcc +lat_1=-10 +lat_2=-40 +lat_0=-25 +lon_0=135 +x_0=0 +y_0=0 {SPHERE}"
        " +units=m +no_defs",
        [-1.5e6, 5.0e5, 0, 1.0e6, 0, -5.0e5], "Area", [], LONLAT_SPHERE,
    ),
    # Polar stereographic, north, latitude of true scale 60 (EPSG variant B).
    "stere_north": (
        f"+proj=stere +lat_0=90 +lat_ts=60 +lon_0=-105 +x_0=0 +y_0=0 {SPHERE} +units=m +no_defs",
        [-3.5e6, 1.0e6, 0, 1.0e6, 0, -1.0e6], "Area", [], LONLAT_SPHERE,
    ),
    # Polar stereographic, south, scale factor at the pole (EPSG variant A),
    # with a false origin.
    "stere_south_k": (
        f"+proj=stere +lat_0=-90 +lon_0=0 +k=0.97 +x_0=200000 +y_0=-100000 {SPHERE}"
        " +units=m +no_defs",
        [-3.0e6, 1.0e6, 0, 2.5e6, 0, -1.0e6], "Area", [], LONLAT_SPHERE,
    ),
}


LONLAT_NAD83 = "+proj=longlat +datum=NAD83 +no_defs"
LONLAT_AIRY = "+proj=longlat +ellps=airy +no_defs"
LONLAT_INTL = "+proj=longlat +ellps=intl +no_defs"

# The GeoKeys half (#1979): files whose CRS the reader takes from the GeoKeys
# alone, each with the CRS stated the way GDAL writes it. Same shape as
# `GEOTIFFS`, on the same blank raster.
#
# PRISM's grid, for the NAD83 case: PRISM's 4 km CONUS rasters are on NAD83
# (EPSG:4269) with 1/24 degree pixels from (125 + 1/48) W, 49.9375 N. The
# crop starts at column 600 and row 200 of it. No PRISM data is in the file:
# PRISM's terms ask for an arrangement before any commercial use, which this
# repository's licenses allow, so only the grid's numbers are used.
PRISM_STEP = 1.0 / 24.0
PRISM_X0 = -(125.0 + 1.0 / 48.0) + 600 * PRISM_STEP
PRISM_Y0 = 49.9375 - 200 * PRISM_STEP
GRAD_WKT = (
    'GEOGCS["WGS 84 in grads",DATUM["WGS_1984",SPHEROID["WGS 84",6378137,298.257223563]],'
    'PRIMEM["Greenwich",0],UNIT["grad",0.015707963267948967,AUTHORITY["EPSG","9105"]],'
    'AXIS["Longitude",EAST],AXIS["Latitude",NORTH]]'
)
GEOKEY_TIFFS: dict[str, tuple[str, list[float], str, list[str], str]] = {
    "prism_nad83": (
        "EPSG:4269", [PRISM_X0, PRISM_STEP, 0, PRISM_Y0, 0, -PRISM_STEP], "Area", [], LONLAT_NAD83,
    ),
    # NAD83 / Conus Albers: a valid CRS the placement has no Albers for
    # (#1983), so it opens unplaced, naming it.
    "albers_5070": (
        "EPSG:5070", [-2.0e6, 3.0e5, 0, 3.0e6, 0, -3.0e5], "Area", [], LONLAT_NAD83,
    ),
    # Transverse Mercator in US survey feet on NAD83, user-defined: the
    # model coordinates and false easting are in feet (ProjLinearUnitsGeoKey
    # 9003).
    "tmerc_us_ft": (
        "+proj=tmerc +lat_0=0 +lon_0=-93 +k=0.9996 +x_0=1640416.6667 +y_0=0 +datum=NAD83"
        " +units=us-ft +no_defs",
        [1.4e6, 3.0e4, 0, 1.64e7, 0, -3.0e4], "Area", [], LONLAT_NAD83,
    ),
    # Geographic, in grads (GeogAngularUnitsGeoKey 9105).
    "latlon_grads": (GRAD_WKT, [50.0, 0.5, 0, 50.0, 0, -0.5], "Area", [], LONLAT_WGS84),
    # A prime meridian other than Greenwich (Paris), which the reader refuses.
    "latlon_paris": (
        f"+proj=longlat {SPHERE} +pm=paris +no_defs", [0.0, 0.5, 0, 50.0, 0, -0.5], "Area", [],
        LONLAT_SPHERE,
    ),
    # PROJ's south-pole stereographic true at the equator, which GDAL writes
    # with ProjNatOriginLatGeoKey 0 and so loses its pole: refused.
    "stere_south_ts0": (
        f"+proj=stere +lat_0=-90 +lat_ts=0 +lon_0=0 {SPHERE} +units=m +no_defs",
        [-3.5e6, 1.0e6, 0, 2.5e6, 0, -1.0e6], "Area", [], LONLAT_SPHERE,
    ),
    # NSIDC's sea-ice polar stereographic on WGS 84, by EPSG code: an
    # ellipsoidal polar stereographic, refused until #1982.
    "nsidc_3413": (
        "EPSG:3413", [-3.5e6, 1.0e6, 0, 2.5e6, 0, -1.0e6], "Area", [], LONLAT_WGS84,
    ),
    # EASE-Grid 2.0 North: Lambert azimuthal equal-area on WGS 84, by code.
    "ease2_north_6931": (
        "EPSG:6931", [-3.5e6, 1.0e6, 0, 2.5e6, 0, -1.0e6], "Area", [], LONLAT_WGS84,
    ),
    # EASE-Grid North (version 1): the spherical Lambert azimuthal method
    # (EPSG 1027) on the International 1924 authalic sphere, by code.
    "easegrid_north_3408": (
        "EPSG:3408", [-3.5e6, 1.0e6, 0, 2.5e6, 0, -1.0e6], "Area", [],
        "+proj=longlat +R=6371228 +no_defs",
    ),
    # British National Grid: transverse Mercator on the Airy ellipsoid, by
    # code.
    "osgb_27700": (
        "EPSG:27700", [2.0e5, 5.0e4, 0, 6.0e5, 0, -5.0e4], "Area", [], LONLAT_AIRY,
    ),
    # UTM zone 33N on the International 1924 ellipsoid with no datum, which
    # GDAL writes as a user-defined CRS naming the UTM conversion.
    "utm33_intl": (
        "+proj=utm +zone=33 +ellps=intl +units=m +no_defs",
        [300000.0, 10000.0, 0, 5600000.0, 0, -10000.0], "Area", [], LONLAT_INTL,
    ),
    # Lambert conformal conic with one parallel on a sphere
    # (CT_LambertConfConic_1SP).
    "lcc_1sp_sphere": (
        f"+proj=lcc +lat_1=25 +lat_0=25 +lon_0=-95 +k_0=1 {SPHERE} +units=m +no_defs",
        [-1.5e6, 5.0e5, 0, 1.0e6, 0, -5.0e5], "Area", [], LONLAT_SPHERE,
    ),
}

# Real data: the CHIRPS crop the decode fixtures are made of
# (`../strips_le_f32.tif`, public domain), cut to 7 x 5 pixels as it is, and
# warped by GDAL to a UTM zone and to Web Mercator. Each command reads the
# committed fixture, so nothing is downloaded. `gdalwarp`'s target size is
# fixed, so the output is a coarse 7 x 5 copy of the warped field.
CHIRPS_SOURCE = "strips_le_f32.tif"
CHIRPS_TIFFS: dict[str, tuple[list[str], str]] = {
    "chirps_4326": (
        ["gdal_translate", "-q", "-srcwin", "20", "10", str(WIDTH), str(HEIGHT)], LONLAT_WGS84,
    ),
    # Madagascar's east coast is in UTM zone 39 south.
    "chirps_utm39s": (
        ["gdalwarp", "-q", "-t_srs", "EPSG:32739", "-ts", str(WIDTH), str(HEIGHT), "-r", "near"],
        LONLAT_WGS84,
    ),
    "chirps_web_mercator": (
        ["gdalwarp", "-q", "-t_srs", "EPSG:3857", "-ts", str(WIDTH), str(HEIGHT), "-r", "near"],
        LONLAT_WGS84,
    ),
}


def docker(*args: str, mount: Path, stdin: str | None = None) -> str:
    """Run one GDAL tool in the pinned image with `mount` as the working directory."""
    cmd = [
        "docker", "run", "--rm", "-i", "--network", "none",
        "--user", f"{os.getuid()}:{os.getgid()}", "-e", "GDAL_PAM_ENABLED=NO",
        "-v", f"{mount}:/work", "-w", "/work", GDAL_IMAGE, *args,
    ]
    return subprocess.run(
        cmd, check=True, capture_output=True, text=True, encoding="utf-8", input=stdin,
    ).stdout


def transform(points: list[tuple[float, float]], *args: str, mount: Path) -> list[list[float]]:
    """`gdaltransform` over `points`, one `x y` line each; returns `[x, y]` per point."""
    text = "".join(f"{x!r} {y!r}\n" for x, y in points)
    out = docker("gdaltransform", "-output_xy", *args, mount=mount, stdin=text)
    rows = [line.split() for line in out.splitlines() if line.strip()]
    if len(rows) != len(points):
        sys.exit(f"gdaltransform answered {len(rows)} of {len(points)} points: {out!r}")
    return [[float(v) for v in row] for row in rows]


def pixel_centers(width: int, height: int) -> list[tuple[int, int]]:
    """The corner pixels in scan order, then the middle one."""
    return [
        (0, 0), (width - 1, 0), (0, height - 1), (width - 1, height - 1),
        (width // 2, height // 2),
    ]


def build_geotiffs() -> dict:
    GEOTIFF.mkdir(parents=True, exist_ok=True)
    base = "_base.tif"
    docker(
        "gdal_create", "-q", "-of", "GTiff", "-outsize", str(WIDTH), str(HEIGHT), "-bands", "1",
        "-ot", "Byte", "-burn", "1", base, mount=GEOTIFF,
    )
    oracle: dict = {}
    try:
        for name, (srs, gt, area_or_point, options, lonlat) in {**GEOTIFFS, **GEOKEY_TIFFS}.items():
            out = f"{name}.tif"
            creation = [arg for opt in options for arg in ("-co", opt)]
            docker(
                "gdal_translate", "-q", "--config", "GDAL_PAM_ENABLED", "NO",
                "-a_srs", srs, "-a_gt", *[repr(float(v)) for v in gt],
                "-mo", f"AREA_OR_POINT={area_or_point}", *creation, base, out, mount=GEOTIFF,
            )
            oracle[name] = {"srs": srs, **gdal_oracle(out, lonlat)}
        for name, (command, lonlat) in CHIRPS_TIFFS.items():
            out = f"{name}.tif"
            # The source is one directory up, so the parent is mounted.
            docker(
                *command, "--config", "GDAL_PAM_ENABLED", "NO", CHIRPS_SOURCE, f"crs/{out}",
                mount=GEOTIFF.parent,
            )
            oracle[name] = {"srs": " ".join(command), **gdal_oracle(out, lonlat)}
    finally:
        (GEOTIFF / base).unlink()
    return oracle


def gdal_oracle(out: str, lonlat: str) -> dict:
    """What GDAL reports for one fixture: its size, geotransform and raster
    type, and where `gdaltransform` puts the center of each corner pixel and
    of the middle pixel, in model coordinates and in `lonlat`."""
    info = json.loads(docker("gdalinfo", "-json", out, mount=GEOTIFF))
    width, height = info["size"]
    centers = pixel_centers(width, height)
    queries = [(i + 0.5, j + 0.5) for i, j in centers]
    lonlat_out = transform(queries, "-t_srs", lonlat, out, mount=GEOTIFF)
    model = transform(queries, out, mount=GEOTIFF)
    print(f"{out}  {(GEOTIFF / out).stat().st_size} bytes")
    return {
        "geographic": lonlat,
        "size": info["size"],
        "geoTransform": info["geoTransform"],
        "area_or_point": info["metadata"][""]["AREA_OR_POINT"],
        "points": [
            {"pixel": [i, j], "model": xy, "lonlat": ll}
            for (i, j), xy, ll in zip(centers, model, lonlat_out)
        ],
    }


# CF grid mappings. Each variable has its own `y_<name>` and `x_<name>`
# dimensions, with 1-D coordinates in `units`, spaced `dx` and `dy` from
# `(x0, y0)`. `gdal` says whether GDAL is the oracle for it, through `proj`,
# the PROJ string CF Appendix F maps the attributes to; the refusals and the
# kilometre twin are checked against the spec in the tests instead.
CF_SPHERE = {"earth_radius": 6371229.0}
CF_WGS84 = {"semi_major_axis": 6378137.0, "inverse_flattening": 298.257223563}
CF_GRS80 = {"semi_major_axis": 6378137.0, "semi_minor_axis": 6356752.314140356}
CF_LCC = {
    "grid_mapping_name": "lambert_conformal_conic",
    "standard_parallel": [33.0, 45.0],
    "longitude_of_central_meridian": -97.0,
    "latitude_of_projection_origin": 40.0,
    "false_easting": 500000.0,
    "false_northing": 300000.0,
}
CF_VARIABLES: dict[str, dict] = {
    # South-first rows, as CF files usually store them.
    "lcc": {"proj": f"+proj=lcc +lat_1=33 +lat_2=45 +lat_0=40 +lon_0=-97 +x_0=500000 +y_0=300000 {SPHERE}",
            "mapping": {**CF_LCC, **CF_SPHERE}, "x0": -1.5e6, "dx": 5.0e5, "y0": -1.0e6,
            "dy": 4.0e5, "units": "m", "gdal": True},
    # One standard parallel, north-first rows, the sphere stated by
    # `semi_major_axis` alone.
    "lcc_1sp": {
        "proj": f"+proj=lcc +lat_1=25 +lat_2=25 +lat_0=25 +lon_0=-95 {SPHERE}",
        "mapping": {
            "grid_mapping_name": "lambert_conformal_conic", "standard_parallel": 25.0,
            "longitude_of_central_meridian": -95.0, "latitude_of_projection_origin": 25.0,
            "semi_major_axis": 6371229.0,
        },
        "x0": -2.0e6, "dx": 6.0e5, "y0": 3.0e6, "dy": -5.0e5, "units": "m", "gdal": True,
    },
    # The `lcc` grid with its coordinates and false origin in kilometres.
    "lcc_km": {
        "mapping": {**CF_LCC, "false_easting": 500.0, "false_northing": 300.0, **CF_SPHERE},
        "x0": -1.5e3, "dx": 5.0e2, "y0": -1.0e3, "dy": 4.0e2, "units": "km", "gdal": False,
    },
    # Refused: an ellipsoidal cone, until #1982.
    "lcc_ellipsoid": {"mapping": {**CF_LCC, **CF_WGS84}, "x0": -1.5e6, "dx": 5.0e5,
                      "y0": -1.0e6, "dy": 4.0e5, "units": "m", "gdal": False},
    # Refused: no figure of the Earth at all.
    "lcc_no_earth": {"mapping": dict(CF_LCC), "x0": -1.5e6, "dx": 5.0e5, "y0": -1.0e6,
                     "dy": 4.0e5, "units": "m", "gdal": False},
    # Refused: columns that are not evenly spaced.
    "lcc_uneven": {"mapping": {**CF_LCC, **CF_SPHERE}, "x": [-1.5e6, -1.0e6, -4.0e5, 0.0],
                   "y0": -1.0e6, "dy": 4.0e5, "units": "m", "gdal": False},
    # Refused: a prime meridian other than Greenwich (Paris), which the
    # placement does not shift longitudes by.
    "lcc_prime_meridian": {
        "mapping": {**CF_LCC, **CF_SPHERE, "longitude_of_prime_meridian": 2.337229167},
        "x0": -1.5e6, "dx": 5.0e5, "y0": -1.0e6, "dy": 4.0e5, "units": "m", "gdal": False,
    },
    # Refused as ellipsoidal, with a NaN in its `x` axis: refused before the
    # axis is read, so it stays source-only instead of failing.
    "lcc_ellipsoid_nan_axis": {
        "mapping": {**CF_LCC, **CF_WGS84}, "x": [-1.5e6, float("nan"), -5.0e5, 0.0],
        "y0": -1.0e6, "dy": 4.0e5, "units": "m", "gdal": False,
    },
    # Placeable but for a NaN in its `x` axis: the read refuses it.
    "lcc_nan_axis": {
        "mapping": {**CF_LCC, **CF_SPHERE}, "x": [-1.5e6, float("nan"), -5.0e5, 0.0],
        "y0": -1.0e6, "dy": 4.0e5, "units": "m", "gdal": False,
    },
    # A fine grid far from its origin with `f32` axes in kilometres: 3 m
    # cells 4000 km east, which `f32` rounds by more than a thousandth of a
    # step and which is still the even grid it was written from.
    "lcc_km_f32": {
        "mapping": {**CF_LCC, "false_easting": 500.0, "false_northing": 300.0, **CF_SPHERE},
        "x0": 4.0e3, "dx": 3.0e-3, "y0": 1.0e3, "dy": 3.0e-3, "units": "km", "dtype": "f4",
        "gdal": False,
    },
    # A cone that opens south (n < 0).
    "lcc_south": {
        "proj": f"+proj=lcc +lat_1=-10 +lat_2=-40 +lat_0=-25 +lon_0=135 {SPHERE}",
        "mapping": {
            "grid_mapping_name": "lambert_conformal_conic", "standard_parallel": [-10.0, -40.0],
            "longitude_of_central_meridian": 135.0, "latitude_of_projection_origin": -25.0,
            **CF_SPHERE,
        },
        "x0": -1.5e6, "dx": 5.0e5, "y0": 1.0e6, "dy": -4.0e5, "units": "m", "gdal": True,
    },
    "polar": {
        "proj": f"+proj=stere +lat_0=90 +lat_ts=60 +lon_0=-105 {SPHERE}",
        "mapping": {
            "grid_mapping_name": "polar_stereographic", "latitude_of_projection_origin": 90.0,
            "longitude_of_projection_origin": -105.0, "standard_parallel": 60.0, **CF_SPHERE,
        },
        "x0": -3.0e6, "dx": 1.0e6, "y0": -4.0e6, "dy": 1.0e6, "units": "m", "gdal": True,
    },
    # Variant A, with the deprecated name for the meridian.
    "polar_south_k": {
        "proj": f"+proj=stere +lat_0=-90 +lon_0=0 +k_0=0.97 +x_0=200000 +y_0=-100000 {SPHERE}",
        "mapping": {
            "grid_mapping_name": "polar_stereographic", "latitude_of_projection_origin": -90.0,
            "straight_vertical_longitude_from_pole": 0.0,
            "scale_factor_at_projection_origin": 0.97, "false_easting": 200000.0,
            "false_northing": -100000.0, **CF_SPHERE,
        },
        "x0": -2.5e6, "dx": 1.0e6, "y0": 2.0e6, "dy": -1.0e6, "units": "m", "gdal": True,
    },
    # UTM zone 33N.
    "tmerc": {
        "proj": "+proj=tmerc +lat_0=0 +lon_0=15 +k_0=0.9996 +x_0=500000 +y_0=0 +a=6378137"
        " +rf=298.257223563",
        "mapping": {
            "grid_mapping_name": "transverse_mercator", "scale_factor_at_central_meridian": 0.9996,
            "longitude_of_central_meridian": 15.0, "latitude_of_projection_origin": 0.0,
            "false_easting": 500000.0, "false_northing": 0.0, **CF_WGS84,
        },
        "x0": 305000.0, "dx": 10000.0, "y0": 5595000.0, "dy": -10000.0, "units": "m",
        "gdal": True,
    },
    # LAEA Europe.
    "laea": {
        "proj": "+proj=laea +lat_0=52 +lon_0=10 +x_0=4321000 +y_0=3210000 +a=6378137"
        " +b=6356752.314140356",
        "mapping": {
            "grid_mapping_name": "lambert_azimuthal_equal_area",
            "longitude_of_projection_origin": 10.0, "latitude_of_projection_origin": 52.0,
            "false_easting": 4321000.0, "false_northing": 3210000.0, **CF_GRS80,
        },
        "x0": 3550000.0, "dx": 1.0e5, "y0": 3050000.0, "dy": 1.0e5, "units": "m", "gdal": True,
    },
    "merc": {
        "proj": f"+proj=merc +lat_ts=30 +lon_0=100 +x_0=1000 +y_0=2000 {SPHERE}",
        "mapping": {
            "grid_mapping_name": "mercator", "longitude_of_projection_origin": 100.0,
            "standard_parallel": 30.0, "false_easting": 1000.0, "false_northing": 2000.0,
            **CF_SPHERE,
        },
        "x0": -1.35e6, "dx": 3.0e5, "y0": 1.65e6, "dy": 3.0e5, "units": "m", "gdal": True,
    },
}
CF_GEOGRAPHIC = {
    "lcc": LONLAT_SPHERE, "lcc_south": LONLAT_SPHERE, "lcc_1sp": "+proj=longlat +R=6371229 +no_defs",
    "polar": LONLAT_SPHERE, "polar_south_k": LONLAT_SPHERE, "tmerc": LONLAT_WGS84,
    "laea": LONLAT_GRS80, "merc": LONLAT_SPHERE,
}
CF_NX, CF_NY = 4, 3


def build_netcdf() -> dict:
    import netCDF4  # noqa: PLC0415 (only the NetCDF half needs it)
    import numpy as np  # noqa: PLC0415

    path = NETCDF / CF_NAME
    ds = netCDF4.Dataset(path, "w", format="NETCDF3_CLASSIC")
    ds.Conventions = "CF-1.11"
    ds.title = "CF grid mappings placed by projection parameters (fieldglass #1978)"
    axes: dict[str, tuple[list[float], list[float]]] = {}
    for name, spec in CF_VARIABLES.items():
        xs = spec.get("x") or [spec["x0"] + k * spec["dx"] for k in range(CF_NX)]
        ys = [spec["y0"] + k * spec["dy"] for k in range(CF_NY)]
        axes[name] = (xs, ys)
        xd, yd = f"x_{name}", f"y_{name}"
        ds.createDimension(xd, len(xs))
        ds.createDimension(yd, len(ys))
        dtype = spec.get("dtype", "f8")
        x = ds.createVariable(xd, dtype, (xd,))
        x.standard_name = "projection_x_coordinate"
        x.units = spec["units"]
        x[:] = np.array(xs)
        y = ds.createVariable(yd, dtype, (yd,))
        y.standard_name = "projection_y_coordinate"
        y.units = spec["units"]
        y[:] = np.array(ys)
        crs = ds.createVariable(f"crs_{name}", "i4")
        for key, value in spec["mapping"].items():
            crs.setncattr(key, value)
        v = ds.createVariable(name, "f4", (yd, xd))
        v.grid_mapping = f"crs_{name}"
        v.units = "K"
        v[:] = np.arange(len(xs) * len(ys), dtype="f4").reshape(len(ys), len(xs))
    ds.close()
    print(f"{CF_NAME}  {path.stat().st_size} bytes")

    oracle: dict = {}
    for name, spec in CF_VARIABLES.items():
        if not spec["gdal"]:
            continue
        xs, ys = axes[name]
        source = spec["proj"] + " +units=m +no_defs"
        cells = pixel_centers(len(xs), len(ys))
        lonlat = transform(
            [(xs[i], ys[j]) for i, j in cells], "-s_srs", source, "-t_srs", CF_GEOGRAPHIC[name],
            mount=NETCDF,
        )
        oracle[name] = {
            "srs": source,
            "geographic": CF_GEOGRAPHIC[name],
            "points": [
                {"cell": [i, j], "xy": [xs[i], ys[j]], "lonlat": ll}
                for (i, j), ll in zip(cells, lonlat)
            ],
        }
    return oracle


def write_json(path: Path, value: object) -> None:
    path.write_text(json.dumps(value, indent=1, sort_keys=True) + "\n", encoding="utf-8")


def main() -> None:
    if shutil.which("docker") is None:
        sys.exit("docker is required: the GDAL command-line tools come from the pinned image")
    version = subprocess.run(
        ["docker", "run", "--rm", "--network", "none", GDAL_IMAGE, "gdalinfo", "--version"],
        check=True, capture_output=True, text=True, encoding="utf-8",
    ).stdout
    if not version.startswith(f"GDAL {GDAL_VERSION} "):
        sys.exit(f"{GDAL_IMAGE} reports {version!r}")
    write_json(GEOTIFF / "crs.gdal.ref.json", {"gdal": version.strip(), "files": build_geotiffs()})
    write_json(
        NETCDF / f"{CF_NAME}.gdal.ref.json",
        {"gdal": version.strip(), "variables": build_netcdf()},
    )
    stray = sorted(p.name for p in [*GEOTIFF.glob("*.aux.xml"), *NETCDF.glob("*.aux.xml")])
    if stray:
        sys.exit(f"unexpected sidecars: {stray}")


if __name__ == "__main__":
    main()
