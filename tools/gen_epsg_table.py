#!/usr/bin/env python3
"""Generate the GeoTIFF reader's EPSG table from the EPSG dataset (#1979).

Writes `crates/fieldglass-geotiff/src/epsg_table.rs`: a small subset of the
EPSG Geodetic Parameter Dataset, enough to turn the CRS codes common in
weather and climate GeoTIFFs into projection parameters. Owner decision 3 on
#1975: generated from the EPSG dataset, pinned, with the EPSG terms of use and
IOGP's ownership acknowledged beside the other data notices
(`crates/fieldglass-core/src/data_notices.rs`, the crate's `NOTICE`).

**Source.** The EPSG dataset as PROJ imports it into `proj.db`, read from the
official GDAL Docker image pinned by digest, the same image the GeoTIFF
fixtures are built with (`tools/build_crs_fixtures.py`). That image carries
PROJ 9.7.1 with EPSG dataset v12.029 (2025-10-03); the generator checks both
and stops on any other. The container runs with no network, so the table
depends on nothing but the pinned image. Running the generator twice writes
the same bytes.

**What is taken.** `GEOGRAPHIC` and `PROJECTED` below, chosen by hand, plus
the geographic CRSs the projected ones are based on, their datums and
conversions; every non-deprecated ellipsoid of the Earth (and a deprecated one
that a datum here still names) and every
non-deprecated prime meridian, so a GeoTIFF that states a user-defined CRS by
those codes can be read; and every non-deprecated EPSG length and angle unit
that is a plain scale. The UTM zones of WGS 84 (north and south), NAD83 and
ETRS89 are not rows: the reader computes them from the zone number, and this
generator checks that formula against every one of those CRSs and their
conversions in the dataset, so a zone the formula would get wrong stops the
build of the table.

**What is changed, and why that is allowed.** The EPSG terms of use
(https://epsg.org/terms-of-use.html, revised 8 April 2016) permit a subset,
and permit changing a value's unit with the dataset's own unit factors
(table 1, item 9) and an ellipsoid's defining parameters between equivalent
forms (items 1a and 1b). This table does only that: angles are converted to
degrees, lengths to metres, and an ellipsoid keeps the pair the dataset
gives (semi-major axis with inverse flattening or with semi-minor axis).
Sexagesimal DMS parameter values (unit 9110) are converted to degrees. A
geographic CRS whose axes are in a sexagesimal unit is not selected, since
listing it in degrees would change its coordinate system's definition; the
generator stops if one is. Nothing else is modified, so the entries may be
attributed to the EPSG dataset, and the generated file says so.

Run from the repository root (needs Docker, and `rustfmt` on the host):

    python3 tools/gen_epsg_table.py

The last step formats the output with the host's `rustfmt`, so it is
byte-identical only under the stable `rustfmt` the workspace's
`cargo fmt --check` gate uses (1.11.0 when this was last generated). A
different `rustfmt` may lay a line out differently, never change a value;
the gate catches that.
"""

from __future__ import annotations

import json
import subprocess
import sys
from decimal import Decimal
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
OUT = REPO / "crates" / "fieldglass-geotiff" / "src" / "epsg_table.rs"

GDAL_IMAGE = (
    "ghcr.io/osgeo/gdal@sha256:885caba325a405ab08793feba1510170ef19d9758c41849f8554ac97e7221dd3"
)
PROJ_DB = "/usr/local/share/proj/proj.db"
EPSG_VERSION = "v12.029"
EPSG_DATE = "2025-10-03"
PROJ_VERSION = "9.7.1"

# Geographic CRSs common in weather and climate rasters, and the "unknown
# datum" ones older writers use for a bare ellipsoid or sphere.
GEOGRAPHIC = [4019, 4030, 4047, 4052, 4053, 4258, 4267, 4269, 4283, 4326, 7844]

# Projected CRSs common in the same data: web and world Mercator, the polar
# grids of the sea-ice and snow products (NSIDC, EASE-Grid 1 and 2), the
# continental equal-area and conformal grids, and the national grids of the
# datasets most often met. Several are refused by the placement today (an
# ellipsoidal polar stereographic or Lambert cone until #1982, Albers and
# cylindrical equal-area until #1983); they are here so the notice can name
# them rather than give only a number.
PROJECTED = [
    2163, 3031, 3034, 3035, 3310, 3395, 3408, 3409, 3410, 3411, 3412, 3413, 3577,
    3857, 3976, 3978, 3995, 5070, 6931, 6932, 6933, 9311, 27700, 32661, 32761,
]

# UTM by formula: (first CRS code, base geographic CRS, hemisphere, zones).
# Zone z's CRS is `first + z - 1`, its conversion 16000 + z (north) or
# 16100 + z (south), and its parameters transverse Mercator on the base's
# ellipsoid at latitude 0, longitude 6z - 183, scale 0.9996, false easting
# 500 000 m and false northing 0 (north) or 10 000 000 m (south).
UTM = [
    (32601, 4326, "north", range(1, 61)),
    (32701, 4326, "south", range(1, 61)),
    (26901, 4269, "north", range(1, 24)),
    # 25838, zone 38N, is deprecated in the dataset, so the formula stops at 37.
    (25828, 4258, "north", range(28, 38)),
]

# The EPSG parameter codes the reader takes, by method. Anything else in a
# conversion of a method listed here stops the generator.
METHOD_PARAMS = {
    1024: {8801, 8802, 8806, 8807},  # Popular Visualisation Pseudo Mercator
    1027: {8801, 8802, 8806, 8807},  # Lambert Azimuthal Equal Area (Spherical)
    9801: {8801, 8802, 8805, 8806, 8807},  # Lambert Conic Conformal (1SP)
    9802: {8821, 8822, 8823, 8824, 8826, 8827},  # Lambert Conic Conformal (2SP)
    9804: {8801, 8802, 8805, 8806, 8807},  # Mercator (variant A)
    9805: {8823, 8802, 8806, 8807},  # Mercator (variant B)
    9807: {8801, 8802, 8805, 8806, 8807},  # Transverse Mercator
    9810: {8801, 8802, 8805, 8806, 8807},  # Polar Stereographic (variant A)
    9820: {8801, 8802, 8806, 8807},  # Lambert Azimuthal Equal Area
    9829: {8832, 8833, 8806, 8807},  # Polar Stereographic (variant B)
}

UNIT_METRE = 9001
UNIT_DEGREE = 9102
UNIT_UNITY = 9201
UNIT_SEXAGESIMAL_DMS = 9110
# The EPSG units that write degrees in sexagesimal or hemisphere forms.
SEXAGESIMAL = {9107, 9108, 9110, 9111, 9115, 9116, 9117, 9118, 9119, 9120, 9121}

# Runs inside the image: reads the rows, prints them as JSON. Floats go out
# as Python's shortest round-trip repr, so nothing is lost on the way.
EXTRACT = r"""
import json, sqlite3, sys
db = sqlite3.connect(sys.argv[1])
q = lambda sql, *a: db.execute(sql, a).fetchall()
meta = dict(q("select key, value from metadata"))
conv_cols = [r[1] for r in q("pragma table_info(conversion_table)")]
out = {
    "meta": {k: meta.get(k) for k in ("EPSG.VERSION", "EPSG.DATE", "PROJ.VERSION")},
    "units": q("select code, name, type, conv_factor from unit_of_measure "
               "where auth_name = 'EPSG' and deprecated = 0 and type in ('length', 'angle', 'scale')"),
    "ellipsoids": q("select code, name, semi_major_axis, inv_flattening, semi_minor_axis, uom_code, "
                    "deprecated from ellipsoid where auth_name = 'EPSG' "
                    "and celestial_body_auth_name = 'PROJ' and celestial_body_code = 'EARTH'"),
    "prime_meridians": q("select code, name, longitude, uom_code from prime_meridian "
                         "where auth_name = 'EPSG' and deprecated = 0"),
    "geodetic_crs": q("select g.code, g.name, g.type, g.datum_code, g.coordinate_system_code, g.deprecated "
                      "from geodetic_crs g where g.auth_name = 'EPSG' and g.datum_auth_name = 'EPSG'"),
    "datums": q("select code, name, ellipsoid_code, prime_meridian_code from geodetic_datum "
                "where auth_name = 'EPSG' and ellipsoid_auth_name = 'EPSG' "
                "and prime_meridian_auth_name = 'EPSG'"),
    "projected_crs": q("select code, name, geodetic_crs_code, conversion_code, coordinate_system_code, deprecated "
                       "from projected_crs where auth_name = 'EPSG' and geodetic_crs_auth_name = 'EPSG' "
                       "and conversion_auth_name = 'EPSG'"),
    "axes": q("select coordinate_system_code, coordinate_system_order, orientation, uom_code from axis "
              "where coordinate_system_auth_name = 'EPSG' order by coordinate_system_code, coordinate_system_order"),
    "conversion_cols": conv_cols,
    "conversions": q("select * from conversion_table where auth_name = 'EPSG'"),
    "methods": q("select distinct method_code, method_name from conversion where auth_name = 'EPSG' "
                 "and method_auth_name = 'EPSG'"),
}
json.dump(out, sys.stdout)
"""


def extract() -> dict:
    cmd = [
        "docker", "run", "--rm", "-i", "--network", "none", GDAL_IMAGE,
        "python3", "-I", "-", PROJ_DB,
    ]
    out = subprocess.run(
        cmd, check=True, capture_output=True, text=True, encoding="utf-8", input=EXTRACT,
    ).stdout
    return json.loads(out)


def fail(message: str) -> None:
    sys.exit(f"gen_epsg_table: {message}")


def dms_to_degrees(value: float) -> Decimal:
    """EPSG unit 9110, sexagesimal DMS: `±DDD.MMSSsss`, read from the digits
    as the dataset states them (Python's repr is the shortest decimal that
    round-trips, which is the value as written)."""
    text = repr(float(value))
    sign = -1 if text.startswith("-") else 1
    text = text.lstrip("-")
    if "e" in text or "E" in text:
        fail(f"a sexagesimal value in exponent form: {value!r}")
    whole, _, frac = text.partition(".")
    frac = (frac + "0000")[: max(4, len(frac))]
    minutes = int(frac[0:2])
    seconds = Decimal(frac[2:4] + "." + (frac[4:] or "0"))
    if minutes >= 60 or seconds >= 60:
        fail(f"not a sexagesimal DMS value: {value!r}")
    return sign * (Decimal(whole) + Decimal(minutes) / 60 + seconds / 3600)


class Units:
    def __init__(self, rows: list) -> None:
        self.rows = {code: (name, kind, factor) for code, name, kind, factor in rows}
        self.degree = self.rows[UNIT_DEGREE][2]

    def to_degrees(self, value: float, uom: int) -> float:
        if uom == UNIT_SEXAGESIMAL_DMS:
            return float(dms_to_degrees(value))
        name, kind, factor = self.rows[uom]
        if kind != "angle" or factor is None:
            fail(f"unit {uom} ({name}) is not an angle with a factor")
        return value if uom == UNIT_DEGREE else value * factor / self.degree

    def to_metres(self, value: float, uom: int) -> float:
        name, kind, factor = self.rows[uom]
        if kind != "length" or factor is None:
            fail(f"unit {uom} ({name}) is not a length with a factor")
        return value if uom == UNIT_METRE else value * factor

    def to_unity(self, value: float, uom: int) -> float:
        name, kind, factor = self.rows[uom]
        if kind != "scale" or factor is None:
            fail(f"unit {uom} ({name}) is not a scale with a factor")
        return value if uom == UNIT_UNITY else value * factor


def rust_f64(value: float) -> str:
    text = repr(float(value))
    if "inf" in text or "nan" in text:
        fail(f"not a finite number: {value}")
    if "." not in text and "e" not in text:
        text += ".0"
    return text


def rust_str(text: str) -> str:
    return json.dumps(text, ensure_ascii=False)


def axis_unit(axes: dict, cs: int) -> int:
    units = {uom for _, _, uom in axes[cs]}
    if len(units) != 1:
        fail(f"coordinate system {cs} mixes units {sorted(units)}")
    return units.pop()


def check_orientation(axes: dict, cs: int, code: int) -> None:
    """GeoTIFF model space is easting then northing whatever the CRS's own
    axis order (OGC 19-008r4 section 7.3), so the order is not recorded. An
    axis that points west or south, which a westing or southing CRS has,
    would mirror the raster, and none of the CRSs chosen has one."""
    for _, orientation, _ in axes[cs]:
        if orientation in ("west", "south"):
            fail(f"EPSG:{code} has a {orientation}-pointing axis")


def param_value(units: Units, code: int, value: float, uom: int) -> float:
    kind = units.rows[uom][1] if uom in units.rows else "angle"
    if uom == UNIT_SEXAGESIMAL_DMS or kind == "angle":
        return units.to_degrees(value, uom)
    if kind == "length":
        return units.to_metres(value, uom)
    if kind == "scale":
        return units.to_unity(value, uom)
    fail(f"parameter {code} in unit {uom}")
    return 0.0


def conversion_params(units: Units, cols: list, row: list) -> tuple[int, list[tuple[int, float]]]:
    rec = dict(zip(cols, row))
    method = int(rec["method_code"])
    params = []
    for i in range(1, 8):
        pcode = rec[f"param{i}_code"]
        if pcode is None:
            continue
        params.append(
            (int(pcode), param_value(units, int(pcode), rec[f"param{i}_value"], int(rec[f"param{i}_uom_code"])))
        )
    if method in METHOD_PARAMS:
        got = {p for p, _ in params}
        if got != METHOD_PARAMS[method]:
            fail(f"conversion {rec['code']} (method {method}) has parameters {sorted(got)}")
    return method, params


def check_utm(data_names: dict, units: Units, conversions: dict, projected: dict, axes: dict) -> int:
    """Every UTM CRS the reader computes, against the dataset: its base,
    conversion, name, unit, axes and parameters."""
    checked = 0
    for first, base, hemisphere, zones in UTM:
        for zone in zones:
            code = first + zone - first_zone(zones)
            name, crs_base, conv, cs, deprecated = projected.get(code, (None,) * 5)
            if name is None:
                fail(f"EPSG:{code} is not in the dataset")
            want_conv = (16000 if hemisphere == "north" else 16100) + zone
            if crs_base != base or conv != want_conv or deprecated:
                fail(f"EPSG:{code} ({name}) is not UTM zone {zone} on {base}")
            want_name = f"{data_names[base]} / UTM zone {zone}{'N' if hemisphere == 'north' else 'S'}"
            if name != want_name:
                fail(f"EPSG:{code} is named {name!r}, not {want_name!r}")
            if axis_unit(axes, cs) != UNIT_METRE:
                fail(f"EPSG:{code} is not in metres")
            check_orientation(axes, cs, code)
            method, params = conversions[conv]
            want = {
                8801: 0.0,
                8802: 6.0 * zone - 183.0,
                8805: 0.9996,
                8806: 500000.0,
                8807: 0.0 if hemisphere == "north" else 10000000.0,
            }
            if method != 9807 or dict(params) != want:
                fail(f"conversion {conv} is not the UTM formula for zone {zone}: {params}")
            checked += 1
    return checked


def first_zone(zones: range) -> int:
    return zones.start


def main() -> None:
    data = extract()
    meta = data["meta"]
    if (meta["EPSG.VERSION"], meta["EPSG.DATE"], meta["PROJ.VERSION"]) != (
        EPSG_VERSION, EPSG_DATE, PROJ_VERSION,
    ):
        fail(f"the image holds {meta}, not EPSG {EPSG_VERSION} in PROJ {PROJ_VERSION}")
    units = Units(data["units"])
    axes: dict[int, list] = {}
    for cs, order, orientation, uom in data["axes"]:
        axes.setdefault(int(cs), []).append((order, orientation, None if uom is None else int(uom)))
    method_names = {int(c): n for c, n in data["methods"]}
    cols = data["conversion_cols"]
    conversions_raw = {int(r[cols.index("code")]): r for r in data["conversions"]}
    conversions: dict[int, tuple[int, list]] = {}

    def conversion(code: int) -> tuple[int, list]:
        if code not in conversions:
            conversions[code] = conversion_params(units, cols, conversions_raw[code])
        return conversions[code]

    geodetic = {
        int(c): (n, t, int(d), int(cs), dep) for c, n, t, d, cs, dep in data["geodetic_crs"]
    }
    datums = {int(c): (n, int(e), int(pm)) for c, n, e, pm in data["datums"]}
    projected = {
        int(c): (n, int(b), int(cv), int(cs), dep) for c, n, b, cv, cs, dep in data["projected_crs"]
    }

    # UTM zones and their conversions, against the formula.
    for first, _, hemisphere, zones in UTM:
        for zone in zones:
            conversion((16000 if hemisphere == "north" else 16100) + zone)
    utm_checked = check_utm({c: g[0] for c, g in geodetic.items()}, units, conversions, projected, axes)

    # Projected rows, and the geographic CRSs they need.
    proj_rows = []
    geographic = set(GEOGRAPHIC)
    for code in sorted(PROJECTED):
        name, base, conv, cs, deprecated = projected[code]
        check_orientation(axes, cs, code)
        unit = axis_unit(axes, cs)
        method, params = conversion(conv)
        geographic.add(base)
        proj_rows.append((code, name, base, conv, unit, bool(deprecated)))

    geo_rows = []
    used_datums = set()
    for code in sorted(geographic):
        name, kind, datum, cs, deprecated = geodetic[code]
        if kind != "geographic 2D":
            fail(f"EPSG:{code} is {kind}")
        unit = axis_unit(axes, cs)
        if unit in SEXAGESIMAL:
            # A sexagesimal unit is a way of writing degrees, not a scale.
            # Listing such a CRS in degrees would change its coordinate
            # system's definition, which the terms' table 1 does not clearly
            # permit, so such a CRS is not selected (EPSG:4035, whose axes
            # are in 9108, was dropped for this, #1979 review).
            fail(f"EPSG:{code}'s axes are in the sexagesimal unit {unit}; do not select it")
        geo_rows.append((code, name, datum, unit, bool(deprecated)))
        used_datums.add(datum)

    datum_rows = []
    for code in sorted(used_datums):
        name, ellipsoid, pm = datums[code]
        datum_rows.append((code, name, ellipsoid, pm))

    # Every current ellipsoid, and a deprecated one only where a datum in the
    # table still names it.
    datum_ellipsoids = {e for _, _, e, _ in datum_rows}
    ellipsoids = []
    for code, name, a, rf, b, uom, deprecated in sorted(data["ellipsoids"], key=lambda r: int(r[0])):
        if deprecated and int(code) not in datum_ellipsoids:
            continue
        a_m = units.to_metres(a, int(uom))
        if rf is not None:
            figure = f"Figure::InverseFlattening({rust_f64(rf)})"
        elif b is not None:
            figure = f"Figure::SemiMinor({rust_f64(units.to_metres(b, int(uom)))})"
        else:
            fail(f"ellipsoid {code} has neither 1/f nor b")
        ellipsoids.append((int(code), name, a_m, figure))
    ellipsoid_codes = {e[0] for e in ellipsoids}
    for code, _, ellipsoid, _ in datum_rows:
        if ellipsoid not in ellipsoid_codes:
            fail(f"datum {code}'s ellipsoid {ellipsoid} is not an Earth ellipsoid in the table")

    meridians = []
    for code, name, lon, uom in sorted(data["prime_meridians"], key=lambda r: int(r[0])):
        meridians.append((int(code), name, units.to_degrees(lon, int(uom))))

    unit_rows = []
    for code, name, kind, factor in sorted(data["units"], key=lambda r: int(r[0])):
        if factor is None or kind == "scale":
            continue
        code = int(code)
        if kind == "length":
            size = units.to_metres(1.0, code)
        else:
            size = units.to_degrees(1.0, code)
        unit_rows.append((code, name, "Length" if kind == "length" else "Angle", size))

    conv_rows = []
    for code in sorted(c for c in {r[3] for r in proj_rows}):
        method, params = conversions[code]
        conv_rows.append((code, conversions_raw[code][cols.index("name")], method, params))

    for code, *_ in geo_rows + proj_rows + datum_rows + ellipsoids + meridians + unit_rows + conv_rows:
        if not 0 < code < 32767:
            fail(f"code {code} does not fit a GeoKey")

    lines = [
        "//! A subset of the EPSG Geodetic Parameter Dataset: the CRSs, datums,",
        "//! ellipsoids, prime meridians, units and conversions the GeoTIFF reader",
        "//! looks up by code.",
        "//!",
        f"//! Source: the EPSG dataset {EPSG_VERSION} ({EPSG_DATE}), as PROJ {PROJ_VERSION}'s",
        "//! `proj.db` holds it, in the GDAL Docker image pinned by",
        "//! `tools/gen_epsg_table.py`. The EPSG Facilities are owned by IOGP, the",
        "//! International Association of Oil & Gas Producers, and published at no",
        "//! charge under the EPSG terms of use (<https://epsg.org/terms-of-use.html>),",
        "//! which travel with this data: see the crate's `NOTICE`. Angles are in",
        "//! degrees and lengths in metres, converted with the dataset's own unit",
        "//! factors, as the terms permit (table 1, item 9); nothing else is changed.",
        "//!",
        f"//! The UTM zones of WGS 84, NAD83 and ETRS89 are not rows: the reader",
        f"//! computes them, and the generator checked that formula against all {utm_checked}",
        "//! of those CRSs in the dataset.",
        "",
        "// Do not edit: regenerate with `python3 tools/gen_epsg_table.py`.",
        "",
        "use crate::epsg::{Conversion, Datum, Ellipsoid, Figure, GeographicCrs, PrimeMeridian, ProjectedCrs, Unit, UnitKind};",
        "",
        f"/// The EPSG dataset version this table is from.",
        f"pub(crate) const EPSG_VERSION: &str = {rust_str(EPSG_VERSION)};",
        "",
        "/// Geographic 2D CRSs, by code.",
        "pub(crate) const GEOGRAPHIC_CRS: &[GeographicCrs] = &[",
    ]
    for code, name, datum, unit, deprecated in geo_rows:
        lines.append(
            f"    GeographicCrs {{ code: {code}, name: {rust_str(name)}, datum: {datum}, "
            f"angular_unit: {unit}, deprecated: {str(deprecated).lower()} }},"
        )
    lines += ["];", "", "/// Projected CRSs, by code.", "pub(crate) const PROJECTED_CRS: &[ProjectedCrs] = &["]
    for code, name, base, conv, unit, deprecated in proj_rows:
        lines.append(
            f"    ProjectedCrs {{ code: {code}, name: {rust_str(name)}, base: {base}, "
            f"conversion: {conv}, linear_unit: {unit}, deprecated: {str(deprecated).lower()} }},"
        )
    lines += [
        "];",
        "",
        "/// The conversions of the projected CRSs, by code. Parameters are",
        "/// `(EPSG parameter code, value)`, angles in degrees, lengths in metres.",
        "pub(crate) const CONVERSIONS: &[Conversion] = &[",
    ]
    for code, name, method, params in conv_rows:
        ps = ", ".join(f"({p}, {rust_f64(v)})" for p, v in params)
        lines.append(
            f"    Conversion {{ code: {code}, name: {rust_str(name)}, method: {method}, "
            f"method_name: {rust_str(method_names[method])}, params: &[{ps}] }},"
        )
    lines += ["];", "", "/// Geodetic datums, by code.", "pub(crate) const DATUMS: &[Datum] = &["]
    for code, name, ellipsoid, pm in datum_rows:
        lines.append(
            f"    Datum {{ code: {code}, name: {rust_str(name)}, ellipsoid: {ellipsoid}, prime_meridian: {pm} }},"
        )
    lines += ["];", "", "/// Ellipsoids of the Earth, by code.", "pub(crate) const ELLIPSOIDS: &[Ellipsoid] = &["]
    for code, name, a, figure in ellipsoids:
        lines.append(
            f"    Ellipsoid {{ code: {code}, name: {rust_str(name)}, semi_major_m: {rust_f64(a)}, figure: {figure} }},"
        )
    lines += [
        "];",
        "",
        "/// Prime meridians, by code, with their longitude east of Greenwich in degrees.",
        "pub(crate) const PRIME_MERIDIANS: &[PrimeMeridian] = &[",
    ]
    for code, name, lon in meridians:
        lines.append(f"    PrimeMeridian {{ code: {code}, name: {rust_str(name)}, longitude: {rust_f64(lon)} }},")
    lines += [
        "];",
        "",
        "/// Length and angle units, by code: one unit in metres or in degrees.",
        "pub(crate) const UNITS: &[Unit] = &[",
    ]
    for code, name, kind, size in unit_rows:
        lines.append(
            f"    Unit {{ code: {code}, name: {rust_str(name)}, kind: UnitKind::{kind}, size: {rust_f64(size)} }},"
        )
    lines += ["];", ""]
    OUT.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    subprocess.run(["rustfmt", "--edition", "2024", str(OUT)], check=True)
    print(
        f"{OUT.relative_to(REPO)}: {len(geo_rows)} geographic and {len(proj_rows)} projected CRSs, "
        f"{len(conv_rows)} conversions, {len(datum_rows)} datums, {len(ellipsoids)} ellipsoids, "
        f"{len(meridians)} prime meridians, {len(unit_rows)} units; {utm_checked} UTM zones checked"
    )


if __name__ == "__main__":
    main()
