#!/usr/bin/env python3
"""Build the GRIB1 ensemble-member fixtures and their eccodes oracle (#1793).

FM 92 GRIB1 has no octet for the ensemble member. Centers write it in their
own PDS extension, from octet 41:

- ECMWF, local definition 1 (MARS labelling or ensemble forecast data) and
  36 (the same for the long-window 4D-Var system): octet 41 is the local
  definition number, 42 the MARS class, 43 the MARS type, 44-45 the stream,
  46-49 the experiment, 50 the perturbation number (eccodes `number`) and 51
  the number of forecasts in the ensemble. eccodes uses these definitions for
  centre 98, and for any center whose sub-center is 98.
- NCEP, the ensemble extension of ON388 Appendix C: octet 41 is the
  application identifier (1, ensemble), 42 the type (1 control, 2 negatively
  and 3 positively perturbed, 4 cluster, 5 whole ensemble), 43 the
  identification number (for a control, 1 high and 2 low resolution; for a
  perturbed forecast, its number within the pair), 44 the product identifier
  and 45 the spatial smoothing.

Every message is the committed `j_consecutive_latlon.grib1` (ECMWF, local
definition 1, an analysis, 188 bytes) with its extension rewritten by the
pinned eccodes 2.34.1 `grib_set`. Two messages then have one octet patched by
hand, to put another center's number on an extension eccodes wrote:

`ensemble_member_ecmwf.grib1`

    0  pf, number 7 of 50, enfo                     member 7
    1  cf, number 0 of 50                           member 0 (the control)
    2  em, number 0 of 50 (ensemble mean)           none
    3  es, number 0 of 50 (ensemble spread)         none
    4  an, number 0 of 0 (as committed)             none
    5  pf, number 7, no ensemble size (0)           none
    6  local definition 36, pf, number 3 of 25      member 3
    7  centre 80 (Rome), sub-centre 98, pf 7 of 50  member 7
    8  message 7 with sub-centre 0 (octet 26)       none: Rome's extension

`ensemble_member_ncep.grib1` (centre 7, sub-centre 2, table 2 temperature)

    0  type 1, identification 1 (high-res control)  member 0
    1  type 1, identification 2 (low-res control)   member 0
    2  type 2, identification 1 (n1)                member 1
    3  type 3, identification 1 (p1)                member 1
    4  type 3, identification 5 (p5)                member 5
    5  type 5, product 2 (whole ensemble, mean)     none
    6  type 4 (cluster)                             none
    7  message 4 with centre 74 (octet 5)           none: UKMO's extension

The oracle, `ensemble_member.eccodes.ref.json`, holds what eccodes 2.34.1
reads from each message: for ECMWF `number`, `numberOfForecastsInEnsemble`,
`marsType` and `productDefinitionTemplateNumber`, which eccodes sets to 1 or
11 (template 4.1 or 4.11, one member) only for a member; for NCEP `type` and
`identificationNumber`, since eccodes defines no `number` for NCEP's
extension. Every key eccodes does not define for a message is `null`.

Usage:  python3 tools/build_grib1_ensemble_member_fixtures.py
Needs:  eccodes 2.34.1 on PATH (`grib_set`, `grib_get`).
"""

from __future__ import annotations

import json
import pathlib
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "crates/fieldglass-grib1/tests/fixtures"
BASE = FIXTURES / "j_consecutive_latlon.grib1"
ECMWF_OUT = FIXTURES / "ensemble_member_ecmwf.grib1"
NCEP_OUT = FIXTURES / "ensemble_member_ncep.grib1"
ORACLE = FIXTURES / "ensemble_member.eccodes.ref.json"

# The IS is 8 octets, so PDS octet n is message byte n + 7 (0-based).
PDS = 7

ECMWF_KEYS = [
    "centre",
    "subCentre",
    "section1Length",
    "localDefinitionNumber",
    "marsType",
    "number",
    "numberOfForecastsInEnsemble",
    "productDefinitionTemplateNumber",
]
NCEP_KEYS = [
    "centre",
    "subCentre",
    "section1Length",
    "localDefinitionNumber",
    "type",
    "identificationNumber",
    "productIdentifier",
    "number",
]


def version() -> str:
    out = subprocess.run(["grib_get", "-V"], capture_output=True, text=True, encoding="utf-8", check=True)
    return out.stdout.strip()


def grib_set(source: bytes, settings: str) -> bytes:
    """`source` rewritten by `grib_set -s settings`."""
    with tempfile.TemporaryDirectory() as tmp:
        src = pathlib.Path(tmp) / "in.grib1"
        dst = pathlib.Path(tmp) / "out.grib1"
        src.write_bytes(source)
        subprocess.run(["grib_set", "-s", settings, str(src), str(dst)], check=True)
        return dst.read_bytes()


def patched(message: bytes, octet: int, value: int) -> bytes:
    out = bytearray(message)
    out[PDS + octet] = value
    return bytes(out)


def oracle(path: pathlib.Path, keys: list[str]) -> list[dict]:
    """Each message's `keys` as eccodes reads them, `None` where it defines none."""
    rows = []
    count = int(
        subprocess.run(["grib_count", str(path)], capture_output=True, text=True, encoding="utf-8", check=True).stdout
    )
    for i in range(1, count + 1):
        row = {}
        for key in keys:
            out = subprocess.run(
                ["grib_get", "-w", f"count={i}", "-f", "-p", key, str(path)],
                capture_output=True,
                text=True,
                encoding="utf-8",
                check=True,
            ).stdout.strip()
            row[key] = None if out == "not_found" else (int(out) if out.lstrip("-").isdigit() else out)
        rows.append(row)
    return rows


def main() -> None:
    assert "2.34.1" in version(), f"needs the pinned eccodes 2.34.1, found {version()}"
    base = BASE.read_bytes()

    def ecmwf(settings: str) -> bytes:
        return grib_set(base, settings)

    rome = grib_set(
        grib_set(ecmwf("type=pf,stream=enfo,number=7,numberOfForecastsInEnsemble=50"), "subCentre=98"),
        "centre=80",
    )
    messages = [
        ecmwf("type=pf,stream=enfo,number=7,numberOfForecastsInEnsemble=50"),
        ecmwf("type=cf,stream=enfo,number=0,numberOfForecastsInEnsemble=50"),
        ecmwf("type=em,stream=enfo,number=0,numberOfForecastsInEnsemble=50"),
        ecmwf("type=es,stream=enfo,number=0,numberOfForecastsInEnsemble=50"),
        base,
        ecmwf("type=pf,stream=enfo,number=7,numberOfForecastsInEnsemble=0"),
        ecmwf("localDefinitionNumber=36,type=pf,stream=elda,number=3,numberOfForecastsInEnsemble=25"),
        rome,
        # Octet 26 is the sub-center: Rome's own, no longer ECMWF's.
        patched(rome, 26, 0),
    ]
    ECMWF_OUT.write_bytes(b"".join(messages))

    ncep_base = grib_set(
        grib_set(base, "deleteLocalDefinition=1"),
        "centre=7,subCentre=2,table2Version=2,indicatorOfParameter=11",
    )

    def ncep(kind: int, ident: int, product: int = 1) -> bytes:
        return grib_set(
            ncep_base,
            "setLocalDefinition=1,localDefinitionNumber=1,"
            f"type={kind},identificationNumber={ident},productIdentifier={product},"
            "spatialSmoothingOfProduct=255",
        )

    p5 = ncep(3, 5)
    messages = [
        ncep(1, 1),
        ncep(1, 2),
        ncep(2, 1),
        ncep(3, 1),
        p5,
        ncep(5, 0, 2),
        ncep(4, 1),
        # Octet 5 is the originating center: UKMO, which writes no such
        # extension.
        patched(p5, 5, 74),
    ]
    NCEP_OUT.write_bytes(b"".join(messages))

    document = {
        "eccodes": "2.34.1",
        "builder": "tools/build_grib1_ensemble_member_fixtures.py",
        ECMWF_OUT.name: oracle(ECMWF_OUT, ECMWF_KEYS),
        NCEP_OUT.name: oracle(NCEP_OUT, NCEP_KEYS),
    }
    ORACLE.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    for path in (ECMWF_OUT, NCEP_OUT, ORACLE):
        print(f"wrote {path.relative_to(ROOT)} ({path.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
