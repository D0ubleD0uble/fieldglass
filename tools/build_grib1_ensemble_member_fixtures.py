#!/usr/bin/env python3
"""Build the GRIB1 ensemble-member fixtures and their eccodes oracle (#1793).

FM 92 GRIB1 has no octet for the ensemble member. Centers write it in their
own PDS extension, from octet 41:

- ECMWF's local definitions, which eccodes uses for center 98 and for any
  center whose sub-center is 98. Octet 41 is the local definition number,
  42 the MARS class, 43 the MARS type, 44-45 the stream and 46-49 the
  experiment. A definition that carries a perturbation number (eccodes
  `perturbationNumber`, `number`) has it from octet 50, one octet or two, and
  its ensemble size (`numberOfForecastsInEnsemble`) where the definition puts
  it: octet 51 for most, 56 for definition 15, 63 for 12 and 16, 81 for 23.
  eccodes reads definitions 218, 244 and 245 though its
  `localDefinitionNumber.98.table` does not list them.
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
    7  center 80 (Rome), sub-center 98, pf 7 of 50  member 7
    8  message 7 with sub-center 0 (octet 26)       none: Rome's extension
    9  local definition 14, pf 4 of 50              member 4
    10 local definition 40, pf 5 of 50              member 5
    11 local definition 40, pf 5, ensemble size 0   none
    12 local definition 50, pf 6 of 50              member 6
    13 local definition 16, pf 9 of 51 (two-octet
       number, size at octets 63-64)                member 9
    14 local definition 16, pf 300 of 400           none: above 255
    15 local definition 23, pf 11 of 25 (two-octet
       number, size at octets 81-82)                member 11
    16 local definition 15, pf 8, ensemble size 0   member 8
    17 local definition 30, pf 2, ensemble size 0   member 2
    18 local definition 30, es of 50                none
    19 local definition 13 (wave spectra), 7 of 50  none
    20 local definition 19 (extreme forecast
       index), number 10 of 50                      none: a quantile
    21 local definition 1, em of 50, tp (228)       none: the mean
    22 local definition 16, pf 9, ensemble size 0   none
    23 local definition 23, pf 11, ensemble size 0  none
    24 local definition 40, em of 50                none: the mean
    25 local definition 14, em of 50                none: the mean
    26 local definition 218, pf 3, ensemble size 0  member 3
    27 local definition 244, pf 4 of 50             member 4
    28 local definition 244, pf 4, ensemble size 0  none
    29 local definition 245, pf 5 of 50             member 5
    30 local definition 19, sot number 10 of 50     none: a quantile

`ensemble_member_ncep.grib1` (center 7, sub-center 2, table 2 temperature)

    0  type 1, identification 1 (high-res control)  member 0
    1  type 1, identification 2 (low-res control)   member 0
    2  type 2, identification 1 (n1)                member 1
    3  type 3, identification 1 (p1)                member 1
    4  type 3, identification 5 (p5)                member 5
    5  type 5, product 2 (whole ensemble, mean)     none
    6  type 4 (cluster)                             none
    7  message 4 with center 74 (octet 5)           none: UKMO's extension

The oracle, `ensemble_member.eccodes.ref.json`, holds what eccodes reads from
each message, `null` for a key it does not define. For ECMWF, the pinned
2.34.1's `localDefinitionNumber`, `marsType`, `number`,
`numberOfForecastsInEnsemble` and `productDefinitionTemplateNumber`, and
under `wheel` the `number` and `productDefinitionTemplateNumber` of the
`eccodes` PyPI wheel. eccodes sets that template to 1 or 11 (template 4.1 or
4.11, one member) for a member. The wheel is the value oracle because the pin
predates ECC-1954 (eccodes 2.39.0), which maps a perturbation number with an
ensemble size above 0 to a member in every local definition; 2.34.1 does so
only in definitions 1, 15, 18, 26, 30, 36 and 218. For NCEP, `type` and
`identificationNumber`, since eccodes defines no `number` for NCEP's
extension.

Usage:  python3 tools/build_grib1_ensemble_member_fixtures.py
Needs:  eccodes 2.34.1 on PATH (`grib_set`, `grib_get`) to build and as the
        metadata oracle, and the `eccodes` PyPI wheel, 2.39 or later, for the
        member oracle.
"""

from __future__ import annotations

import json
import pathlib
import subprocess
import tempfile

import eccodes as ec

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
WHEEL_KEYS = ["number", "productDefinitionTemplateNumber"]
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
    """Each message's `keys` as the pinned eccodes reads them, `None` where it
    defines none."""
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


def wheel_oracle(path: pathlib.Path, keys: list[str]) -> list[dict]:
    """Each message's `keys` as the eccodes wheel reads them."""
    rows = []
    with path.open("rb") as f:
        while (h := ec.codes_grib_new_from_file(f)) is not None:
            row = {}
            for key in keys:
                row[key] = ec.codes_get(h, key) if ec.codes_is_defined(h, key) else None
            rows.append(row)
            ec.codes_release(h)
    return rows


def main() -> None:
    assert "2.34.1" in version(), f"needs the pinned eccodes 2.34.1, found {version()}"
    wheel = ec.codes_get_api_version()
    assert tuple(int(p) for p in wheel.split(".")[:2]) >= (2, 39), f"needs the wheel at 2.39 or later, found {wheel}"
    base = BASE.read_bytes()

    def ecmwf(settings: str) -> bytes:
        return grib_set(base, settings)

    def member(definition: int, number: int, size: int, kind: str = "pf") -> bytes:
        return ecmwf(
            f"localDefinitionNumber={definition},type={kind},"
            f"perturbationNumber={number},numberOfForecastsInEnsemble={size}"
        )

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
        member(14, 4, 50),
        member(40, 5, 50),
        member(40, 5, 0),
        member(50, 6, 50),
        member(16, 9, 51),
        member(16, 300, 400),
        member(23, 11, 25),
        member(15, 8, 0),
        member(30, 2, 0),
        member(30, 0, 50, "es"),
        member(13, 7, 50),
        ecmwf("localDefinitionNumber=19,type=efi,number=10,ensembleSize=50"),
        ecmwf("indicatorOfParameter=228,type=em,stream=enfo,number=0,numberOfForecastsInEnsemble=50"),
        # The size of 0 is at the definition's own octets, past a number
        # that is not 0.
        member(16, 9, 0),
        member(23, 11, 0),
        # The mean in definitions eccodes maps to a member whatever the type.
        member(40, 0, 50, "em"),
        member(14, 0, 50, "em"),
        # Definitions missing from eccodes' localDefinitionNumber.98.table.
        member(218, 3, 0),
        member(244, 4, 50),
        member(244, 4, 0),
        member(245, 5, 50),
        # The shift of tails, a quantile eccodes maps to template 4.1.
        ecmwf("localDefinitionNumber=19,type=sot,number=10,ensembleSize=50"),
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

    ecmwf_rows = oracle(ECMWF_OUT, ECMWF_KEYS)
    for row, wheel_row in zip(ecmwf_rows, wheel_oracle(ECMWF_OUT, WHEEL_KEYS), strict=True):
        row["wheel"] = wheel_row
    document = {
        "eccodes": "2.34.1",
        "wheel": wheel,
        "builder": "tools/build_grib1_ensemble_member_fixtures.py",
        ECMWF_OUT.name: ecmwf_rows,
        NCEP_OUT.name: oracle(NCEP_OUT, NCEP_KEYS),
    }
    ORACLE.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    for path in (ECMWF_OUT, NCEP_OUT, ORACLE):
        print(f"wrote {path.relative_to(ROOT)} ({path.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
