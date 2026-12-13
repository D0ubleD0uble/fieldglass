#!/usr/bin/env python3
"""Build the `MessageFilter` level and step fixtures and their eccodes oracle (#2053).

`Session::find_messages` compares `level` and `step` as eccodes' `grib_ls -w`
does: a level in eccodes' units (hPa on an isobaric surface), a layer by its
first surface, and a step by its exact lead. These files hold the cases a
rounded or displayed value got wrong: sub-hour leads, GRIB1 layers, scaled
levels, and the surfaces whose `typeOfLevel` depends on the originating
center.

Every message is a committed 8 x 5 ECMWF field (`j_consecutive_latlon.grib1`
and `.grib2`, both built, see their crates' `NOTICE.md`) with its level, time
or center rewritten by the pinned eccodes 2.34.1 `grib_set`. The values are
the base message's.

`message_filter.grib2`

    0  lead 15 minutes (Code Table 4.4 unit 0), ground surface
    1  lead 30 minutes
    2  lead 45 minutes
    3  lead 60 minutes
    4  isobaric surface (100), 92500 Pa (scale 0)
    5  isobaric surface, 50 Pa
    6  isobaric surface, 1050 Pa
    7  sigma level (104), 9950 x 10^-4
    8  potential vorticity surface (109), 2 x 10^-6
    9  layer of depths below land (106), 0.1 to 0.4 m
    10 height above ground (103), 2 m
    11 NCEP (7): surface type 200, entire atmosphere as a single layer
    12 ECMWF: surface type 200, which ECMWF's tables do not name
    13 isobaric surface, 925 x 10^2 Pa (scale -2)
    14 an accumulation (template 4.8) from 15 to 45 minutes

`message_filter.grib1`

    0  P1 30, unit minute (Table 4 code 0), time range 0
    1  P1 2, unit 15 minutes (code 13)
    2  P1 60, unit minute
    3  layer of depths below land (112), 0 to 10 cm
    4  layer of depths below land, 10 to 40 cm
    5  sigma level (107), 9950
    6  isobaric level (100), 850 hPa
    7  ground surface (1)
    8  isobaric surface in pascals (210), 5000 Pa
    9  DWD (78): level type 222, a satellite level only DWD names

The oracle, `message_filter.eccodes.ref.json`, holds each `grib_ls -w`
clause in `CLAUSES` with the messages eccodes 2.34.1 keeps (counting from
0), and each message's `typeOfLevel`, `level`, `step` and `stepRange`.

Usage:  python3 tools/build_message_filter_fixtures.py
Needs:  eccodes 2.34.1 on PATH (`grib_set`, `grib_ls`, `grib_get`).
"""

from __future__ import annotations

import json
import pathlib
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "crates/fieldglass/tests/fixtures"
BASE1 = ROOT / "crates/fieldglass-grib1/tests/fixtures/j_consecutive_latlon.grib1"
BASE2 = ROOT / "crates/fieldglass-grib2/tests/fixtures/j_consecutive_latlon.grib2"
OUT1 = FIXTURES / "message_filter.grib1"
OUT2 = FIXTURES / "message_filter.grib2"
ORACLE = FIXTURES / "message_filter.eccodes.ref.json"

GRIB2 = [
    "indicatorOfUnitOfTimeRange=0,forecastTime=15",
    "indicatorOfUnitOfTimeRange=0,forecastTime=30",
    "indicatorOfUnitOfTimeRange=0,forecastTime=45",
    "indicatorOfUnitOfTimeRange=0,forecastTime=60",
    "typeOfFirstFixedSurface=100,scaleFactorOfFirstFixedSurface=0,scaledValueOfFirstFixedSurface=92500",
    "typeOfFirstFixedSurface=100,scaleFactorOfFirstFixedSurface=0,scaledValueOfFirstFixedSurface=50",
    "typeOfFirstFixedSurface=100,scaleFactorOfFirstFixedSurface=0,scaledValueOfFirstFixedSurface=1050",
    "typeOfFirstFixedSurface=104,scaleFactorOfFirstFixedSurface=4,scaledValueOfFirstFixedSurface=9950",
    "typeOfFirstFixedSurface=109,scaleFactorOfFirstFixedSurface=6,scaledValueOfFirstFixedSurface=2",
    "typeOfFirstFixedSurface=106,scaleFactorOfFirstFixedSurface=1,scaledValueOfFirstFixedSurface=1,"
    "typeOfSecondFixedSurface=106,scaleFactorOfSecondFixedSurface=1,scaledValueOfSecondFixedSurface=4",
    "typeOfFirstFixedSurface=103,scaleFactorOfFirstFixedSurface=0,scaledValueOfFirstFixedSurface=2",
    "centre=7,typeOfFirstFixedSurface=200",
    "typeOfFirstFixedSurface=200",
    "typeOfFirstFixedSurface=100,scaleFactorOfFirstFixedSurface=-2,scaledValueOfFirstFixedSurface=925",
    None,  # the accumulation, built in two steps below
]
ACCUMULATION = [
    "productDefinitionTemplateNumber=8",
    "indicatorOfUnitOfTimeRange=0,forecastTime=15,indicatorOfUnitForTimeRange=0,lengthOfTimeRange=30",
]

GRIB1 = [
    "unitOfTimeRange=0,P1=30,timeRangeIndicator=0",
    "unitOfTimeRange=13,P1=2,timeRangeIndicator=0",
    "unitOfTimeRange=0,P1=60,timeRangeIndicator=0",
    "indicatorOfTypeOfLevel=112,topLevel=0,bottomLevel=10",
    "indicatorOfTypeOfLevel=112,topLevel=10,bottomLevel=40",
    "indicatorOfTypeOfLevel=107,level=9950",
    "indicatorOfTypeOfLevel=100,level=850",
    "indicatorOfTypeOfLevel=1,level=0",
    "indicatorOfTypeOfLevel=210,level=5000",
    "centre=78,indicatorOfTypeOfLevel=222,level=0",
]

# The clauses the oracle records, per file.
CLAUSES = {
    "grib2": [
        "step=1",
        "step=0",
        "step=0.5",
        "step=15m",
        "step=30m",
        "step=30",
        "step=45m",
        "step=15m/45m",
        "stepRange=15m-45m",
        "level=925",
        "level=92500",
        "level=50",
        "level=10",
        "level=10.5",
        "level=0.995",
        "level=1",
        "level=2000",
        "level=2",
        "level=0.1",
        "level=0",
        "typeOfLevel=isobaricInhPa",
        "typeOfLevel=isobaricInPa",
        "typeOfLevel=sigma",
        "typeOfLevel=potentialVorticity",
        "typeOfLevel=depthBelowLandLayer",
        "typeOfLevel=heightAboveGround",
        "typeOfLevel=atmosphereSingleLayer",
        "typeOfLevel=unknown",
        "typeOfLevel=surface",
        "typeOfLevel=isobaricInPa,level=50",
        "typeOfLevel=isobaricInhPa,level=925",
    ],
    "grib1": [
        "step=1",
        "step=0",
        "step=30m",
        "step=60m",
        "level=0",
        "level=10",
        "level=40",
        "level=9950",
        "level=0.995",
        "level=850",
        "level=5000",
        "typeOfLevel=depthBelowLandLayer",
        "typeOfLevel=sigma",
        "typeOfLevel=isobaricInhPa",
        "typeOfLevel=isobaricInPa",
        "typeOfLevel=surface",
        "typeOfLevel=synSat",
        "typeOfLevel=unknown",
    ],
}
KEYS = ["typeOfLevel", "level", "step", "stepRange"]


def run(*args: str, check: bool = True) -> str:
    return subprocess.run(args, capture_output=True, text=True, encoding="utf-8", check=check).stdout


def grib_set(source: bytes, settings: str) -> bytes:
    """`source` rewritten by `grib_set -s settings`."""
    with tempfile.TemporaryDirectory() as tmp:
        src = pathlib.Path(tmp) / "in.grib"
        dst = pathlib.Path(tmp) / "out.grib"
        src.write_bytes(source)
        subprocess.run(["grib_set", "-s", settings, str(src), str(dst)], check=True)
        return dst.read_bytes()


def kept(path: pathlib.Path, clause: str) -> list[int]:
    """The messages `grib_ls -w clause` keeps, counting from 0."""
    out = run("grib_ls", "-w", clause, "-p", "count", "-M", str(path), check=False)
    rows = [line.split() for line in out.splitlines()]
    return [int(row[0]) - 1 for row in rows if len(row) == 1 and row[0].isdigit()]


def keys(path: pathlib.Path) -> list[dict]:
    """Each message's `KEYS`, as `grib_get` prints them, `None` for one it
    cannot decode. One message at a time, as `grib_get` stops at the first
    key it cannot decode."""
    count = int(run("grib_count", str(path)))
    rows = []
    for i in range(1, count + 1):
        row = {}
        for key in KEYS:
            out = run("grib_get", "-w", f"count={i}", "-f", "-p", key, str(path), check=False).strip()
            row[key] = out if out and " " not in out else None
        rows.append(row)
    return rows


def main() -> None:
    version = run("grib_get", "-V").strip()
    assert "2.34.1" in version, f"needs the pinned eccodes 2.34.1, found {version}"
    base2 = BASE2.read_bytes()
    grib2 = []
    for settings in GRIB2:
        if settings is None:
            message = base2
            for step in ACCUMULATION:
                message = grib_set(message, step)
            grib2.append(message)
        else:
            grib2.append(grib_set(base2, settings))
    OUT2.write_bytes(b"".join(grib2))
    base1 = BASE1.read_bytes()
    OUT1.write_bytes(b"".join(grib_set(base1, settings) for settings in GRIB1))

    oracle = {"eccodes": version}
    for edition, path in (("grib2", OUT2), ("grib1", OUT1)):
        oracle[edition] = {
            "messages": keys(path),
            "kept": {clause: kept(path, clause) for clause in CLAUSES[edition]},
        }
    ORACLE.write_text(json.dumps(oracle, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
