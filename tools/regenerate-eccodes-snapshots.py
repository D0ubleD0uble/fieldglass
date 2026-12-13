#!/usr/bin/env python3
"""Regenerate eccodes reference snapshots for the GRIB test fixtures.

For each fixture under ``crates/fieldglass-grib{1,2}/tests/fixtures/``, this
script invokes ``grib_dump -j`` (from the ``libeccodes-tools`` package) and
writes a curated subset of the result to ``{fixture}.eccodes.ref.json``. The
Rust integration tests ``crates/fieldglass-grib{1,2}/tests/eccodes_reference.rs``
read each snapshot and assert that our parser produces the same values for the
curated keys.

The snapshot is intentionally a *subset* of what eccodes emits — only the
fields our parser is expected to expose. Adding a field to an edition's
``keys`` and re-running this script is how you grow coverage; the Rust side
needs the matching arm in its ``assert_message_matches`` dispatch, or it fails
loudly on the unmapped key.

The two editions keep separate key lists because GRIB1 and GRIB2 are different
formats, not two spellings of one: GRIB1's identity is
``table2Version`` + ``indicatorOfParameter`` + center where GRIB2 has
discipline/category/number, its grid is a data-representation type rather than
a template number, and its packing variants live in BDS flag bits that GRIB2
spends a whole section on.

Run this only after upgrading eccodes or adding a new fixture; the generated
``.eccodes.ref.json`` files are checked into git so the tests themselves have
zero external dependencies.

Usage:
    python3 tools/regenerate-eccodes-snapshots.py            # both editions
    python3 tools/regenerate-eccodes-snapshots.py --edition 1

Requires: ``grib_dump`` on PATH (Debian/Ubuntu: ``apt install
libeccodes-tools``).
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

# Curated subset of eccodes keys for GRIB2. Keep ordered by section for
# human-readable diffs when the snapshot regenerates.
GRIB2_KEYS: list[str] = [
    # §0 Indicator
    "discipline",
    "editionNumber",
    "totalLength",
    # §1 Identification
    "centre",
    "subCentre",
    "significanceOfReferenceTime",
    "dataDate",
    "dataTime",
    "productionStatusOfProcessedData",
    "typeOfProcessedData",
    # §3 Grid Definition
    "gridDefinitionTemplateNumber",
    "shapeOfTheEarth",
    "numberOfDataPoints",
    "Ni",
    "Nj",
    "latitudeOfFirstGridPointInDegrees",
    "longitudeOfFirstGridPointInDegrees",
    "latitudeOfLastGridPointInDegrees",
    "longitudeOfLastGridPointInDegrees",
    "iDirectionIncrementInDegrees",
    "jDirectionIncrementInDegrees",
    # Flag Table 3.4, the two bits the *decoder* acts on rather than the
    # geometry: bit 3 makes the stored run a meridian and bit 4 reverses
    # alternate rows. `Grib2Reader` refuses their combination, which a snapshot
    # pinning only one of them could not see. The direction bits (1 and 2) move
    # where a row starts, which is the projection's business, not the decode's.
    "jPointsAreConsecutive",
    "alternativeRowScanning",
    # Template 3.101, the general unstructured grid: what names the grid in
    # place of coordinates (#1985). `grib_dump -j` leaves out the UUID, a byte
    # array, and `grib_get` prints it as 32 hex digits.
    "numberOfGridUsed",
    "numberOfGridInReference",
    "uuidOfHGrid",
    # §4 Product Definition
    "productDefinitionTemplateNumber",
    "parameterCategory",
    "parameterNumber",
    "typeOfGeneratingProcess",
    "indicatorOfUnitOfTimeRange",
    "forecastTime",
    "typeOfFirstFixedSurface",
    "scaleFactorOfFirstFixedSurface",
    "scaledValueOfFirstFixedSurface",
    "typeOfSecondFixedSurface",
    "scaleFactorOfSecondFixedSurface",
    "scaledValueOfSecondFixedSurface",
    # The statistical interval of 4.8, 4.11 and the templates laid out like
    # them (4.9, 4.10, 4.12): what was done, over how long, ending when (#959).
    "typeOfStatisticalProcessing",
    "indicatorOfUnitForTimeRange",
    "lengthOfTimeRange",
    "yearOfEndOfOverallTimeInterval",
    "monthOfEndOfOverallTimeInterval",
    "dayOfEndOfOverallTimeInterval",
    "hourOfEndOfOverallTimeInterval",
    # The ensemble block of 4.1, 4.11 and the chemistry and aerosol members
    # (4.41, 4.43, 4.45, 4.47), and what the chemistry and aerosol templates
    # (4.40-4.48) put between the parameter and the generating process: the
    # constituent, the size range and, for 4.48, the wavelength range (#1130).
    "typeOfEnsembleForecast",
    "perturbationNumber",
    "numberOfForecastsInEnsemble",
    "constituentType",
    "typeOfSizeInterval",
    "scaleFactorOfFirstSize",
    "scaledValueOfFirstSize",
    "scaleFactorOfSecondSize",
    "scaledValueOfSecondSize",
    "typeOfWavelengthInterval",
    "scaleFactorOfFirstWavelength",
    "scaledValueOfFirstWavelength",
    "scaleFactorOfSecondWavelength",
    "scaledValueOfSecondWavelength",
    # §5 Data Representation
    "dataRepresentationTemplateNumber",
    "referenceValue",
    "binaryScaleFactor",
    "decimalScaleFactor",
    "bitsPerValue",
    # §6 Bit-Map
    "bitMapIndicator",
]

# Curated subset for GRIB1, ordered by section: PDS, GDS, BDS. Every key here
# has a field in `fieldglass-grib1` behind it — the point is to compare two
# implementations of the same octets, so a key eccodes *derives* (`stepRange`,
# `isConstant`, the statistics) is deliberately absent.
GRIB1_KEYS: list[str] = [
    # Product Definition Section (§1)
    "editionNumber",
    "table2Version",
    "centre",
    "subCentre",
    "generatingProcessIdentifier",
    "indicatorOfParameter",
    "indicatorOfTypeOfLevel",
    "level",
    "timeRangeIndicator",
    "dataDate",
    "dataTime",
    "decimalScaleFactor",
    "GDSPresent",
    "bitmapPresent",
    # Grid Description Section (§2)
    "gridType",
    "Ni",
    "Nj",
    "Nx",
    "Ny",
    "numberOfDataPoints",
    "latitudeOfFirstGridPointInDegrees",
    "longitudeOfFirstGridPointInDegrees",
    "latitudeOfLastGridPointInDegrees",
    "longitudeOfLastGridPointInDegrees",
    "iDirectionIncrementInDegrees",
    "jDirectionIncrementInDegrees",
    "DxInMetres",
    "DyInMetres",
    "orientationOfTheGridInDegrees",
    "southPoleOnProjectionPlane",
    "earthIsOblate",
    "uvRelativeToGrid",
    "iScansNegatively",
    "jScansPositively",
    "jPointsAreConsecutive",
    "N",
    # The reduced grids' row-length list. It is the geometry every reduced
    # decode walks, and it is long — which is the point: an off-by-one in the
    # PL block shows up nowhere else in the metadata.
    "pl",
    "J",
    "K",
    "M",
    # Binary Data Section (§4)
    "packingType",
    "sphericalHarmonics",
    "complexPacking",
    "integerPointValues",
    "additionalFlagPresent",
    "bitsPerValue",
    # Octet 11 under its complex-packing name: the same octet that carries the
    # per-point width for simple packing is the first-order width for
    # second-order, and eccodes renames it accordingly.
    "widthOfFirstOrderValues",
    "binaryScaleFactor",
    "referenceValue",
    "matrixOfValues",
    "secondaryBitmapPresent",
    "secondOrderOfDifferentWidth",
    "generalExtended2ordr",
    "boustrophedonicOrdering",
    "twoOrdersOfSPD",
    "plusOneinOrdersOfSPD",
]


@dataclass(frozen=True)
class Edition:
    """One GRIB edition's fixture directory, key list and exemptions."""

    number: int
    crate: str
    patterns: tuple[str, ...]
    keys: list[str]
    # Fixtures eccodes cannot decode, so there is no snapshot to generate.
    # These are deliberately exceed-eccodes cases; their decode is
    # cross-checked against a different oracle in the Rust tests instead. Keep
    # in step with `NO_ECCODES_SNAPSHOT` in the matching
    # `tests/eccodes_reference.rs`, which the Rust side checks for staleness.
    undecodable: frozenset[str]


EDITIONS: tuple[Edition, ...] = (
    Edition(
        number=1,
        crate="fieldglass-grib1",
        patterns=("*.grib1", "*.grib"),
        keys=GRIB1_KEYS,
        undecodable=frozenset(
            {
                # True `matrixOfValues`: eccodes 2.34.1 aborts inside its own
                # secondary-bitmap accessor ("assertion failed: `m <=
                # secondary_len'").
                "hand_matrix_of_values.grib1",
                # Second-order packing on a reduced grid with
                # boustrophedonicOrdering = 1: eccodes' own
                # `DataApplyBoustrophedonic` pl branch writes one element past
                # the end of the value buffer on this 64-row grid, and 2.34.1
                # segfaults on any key that decodes (#605). Its encoder is
                # correct, so the fixture's oracle is the forward-stored
                # sibling's decode in `reduced_gg_second_order_boust_expected.json`.
                "reduced_gg_second_order_boust.grib1",
            }
        ),
    ),
    Edition(
        number=2,
        crate="fieldglass-grib2",
        patterns=("*.grib2",),
        keys=GRIB2_KEYS,
        undecodable=frozenset(
            {
                # Local template 5.40010, which eccodes has no definition for
                # and errors on with "No final 7777".
                "png_local_40010.grib2",
                # A §6 of 254 after one of 255: Code Table 6.0 applies the
                # earlier bitmap the 255 did not replace, and eccodes 2.34.1
                # applies the 255, then fails "Geoiterator: numberOfPoints !=
                # size(values)" (#1840).
                "multi_field_bitmap_254_after_none.grib2",
                # §5 numberOfValues edited to disagree with the T63 truncation
                # (#2062): eccodes 2.34.1 aborts on both, "assertion failed:
                # `*len >= i'" (100) and "`size2 == size'" (9999).
                "spectral_complex_t63_values_100.grib2",
                "spectral_complex_t63_values_9999.grib2",
            }
        ),
    ),
)


def grib_dump_json(path: Path) -> dict:
    """Run ``grib_dump -j`` and return the parsed JSON."""
    result = subprocess.run(
        ["grib_dump", "-j", str(path)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    )
    return json.loads(result.stdout)


def grib_get_values(path: Path, key: str) -> list[str] | None:
    """One value of ``key`` per message via ``grib_get -p``, or ``None`` if
    eccodes cannot supply it for this file.

    ``grib_dump -j`` prints only what is in eccodes' *dump* namespace, and for
    GRIB2 that leaves out the whole §5 Data Representation group —
    ``dataRepresentationTemplateNumber``, ``referenceValue``,
    ``binaryScaleFactor``, ``decimalScaleFactor``, ``bitsPerValue``. They sat in
    the curated list producing nothing, so the section that decides how every
    value is packed had no cross-check at all (found while building the GRIB1
    counterpart, #475). ``grib_get`` reads the same keys through the accessor
    layer and does return them.
    """
    result = subprocess.run(
        ["grib_get", "-p", key, str(path)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    if result.returncode != 0:
        return None
    lines = [line.strip() for line in result.stdout.splitlines() if line.strip()]
    # eccodes prints this in place of a value the message does not define.
    if not lines or any(line == "not_found" for line in lines):
        return None
    return lines


# What eccodes prints for a key whose octets hold the all-ones missing
# sentinel (`Nx` on a reduced grid, say). It is not a value, so the snapshot
# records `null` — the same thing the dump does when it omits a key, and the
# same thing the Rust side skips.
MISSING = "MISSING"

# Keys whose printed value is text whatever it looks like. A UUID's 32 hex
# digits can be all decimal digits, or read as a float with an exponent, and
# `typed` would then turn it into a number.
TEXT_KEYS = frozenset({"uuidOfHGrid"})


def typed(value: str) -> int | float | str:
    """``grib_get`` prints everything as text; the snapshot needs the JSON type
    the dump would have produced, so the Rust side's integer / float / string
    check picks the right comparison."""
    try:
        return int(value)
    except ValueError:
        pass
    try:
        return float(value)
    except ValueError:
        return value


def curate(path: Path, messages: list[list[dict]], keys: list[str]) -> list[dict]:
    """Flatten each message's ``[{key,value}, ...]`` into a dict, then keep
    only the curated keys (in declaration order), filling in any the dump
    omitted from ``grib_get``."""
    dumped = [{pair["key"]: pair["value"] for pair in kv_list} for kv_list in messages]
    missing = [k for k in keys if not any(k in kv for kv in dumped)]
    for key in missing:
        values = grib_get_values(path, key)
        if values is None or len(values) != len(dumped):
            continue
        for kv, value in zip(dumped, values):
            if value == MISSING:
                kv[key] = None
            elif key in TEXT_KEYS:
                kv[key] = value
            else:
                kv[key] = typed(value)
    return [{k: kv[k] for k in keys if k in kv} for kv in dumped]


# How many points to record per message. Statistics alone cannot see a
# permutation — a scan-order bug leaves the min, max and mean untouched (it is
# how #285 survived a range oracle) — so the snapshot also pins a spread of
# individual points, which any reordering moves.
VALUE_SAMPLE_POINTS = 16


def is_missing(value) -> bool:
    """Whether eccodes emitted this array entry as a masked point.

    `grib_dump -j` writes the missing sentinel two ways in the same array —
    `null` for most entries and the raw `-1e+100` for others — so both are
    folded to one representation here, and the Rust side gets a single rule:
    `null` means the bitmap masks this point.
    """
    return value is None or (isinstance(value, (int, float)) and value <= -1e99)


# eccodes' default `missingValue`, which it decodes a masked point to.
ECCODES_MISSING_VALUE = 9999


def masked_rule(values: list, number_of_missing) -> Callable[[object], bool]:
    """How this message's array marks a masked point.

    Usually `is_missing`. For some messages, though, `grib_dump -j` writes a
    masked point as eccodes' `missingValue` (9999) rather than either sentinel:
    DWD's ICON-D2 2 m temperature, whose 16,968 masked cells all come out as
    9999 (#1985). That is read as masked only when no entry uses the usual
    sentinels and the 9999s are exactly as many as `numberOfMissing`, so a
    real value of 9999 in a field without a bitmap stays a value.
    """
    if not isinstance(number_of_missing, int) or number_of_missing == 0:
        return is_missing
    if any(is_missing(v) for v in values):
        return is_missing
    if sum(1 for v in values if v == ECCODES_MISSING_VALUE) != number_of_missing:
        return is_missing
    return lambda v: is_missing(v) or v == ECCODES_MISSING_VALUE


def value_block(kv: dict) -> dict | None:
    """The value-level oracle for one message: how many points eccodes decoded,
    how many the bitmap masks, the statistics over the rest, and a sample of
    individual points.

    Returns ``None`` when eccodes decoded nothing to compare against — a
    spherical-harmonic GRIB2 message, say, whose values key it does not fill.
    """
    count = kv.get("numberOfDataPoints")
    values = kv.get("values")
    if not isinstance(values, list):
        # No array: keep the statistics if eccodes computed them, since they
        # still pin the magnitudes. `numberOfValues` is the coded count, which
        # for a bitmapped field is smaller than the field.
        if "average" not in kv:
            return None
        return {
            "count": count if isinstance(count, int) else kv.get("numberOfValues"),
            "numberOfMissing": kv.get("numberOfMissing"),
            "minimum": kv.get("minimum"),
            "maximum": kv.get("maximum"),
            "average": kv.get("average"),
        }

    n = len(values)
    step = max(1, n // VALUE_SAMPLE_POINTS)
    indices = sorted({0, n - 1, *range(0, n, step)})[:VALUE_SAMPLE_POINTS + 2]
    masked = masked_rule(values, kv.get("numberOfMissing"))
    return {
        "count": n,
        "numberOfMissing": kv.get("numberOfMissing"),
        "minimum": kv.get("minimum"),
        "maximum": kv.get("maximum"),
        "average": kv.get("average"),
        "sample": [[i, None if masked(values[i]) else values[i]] for i in indices],
    }


def regenerate(edition: Edition, repo_root: Path) -> int:
    """Write every snapshot for one edition. Returns a process exit code."""
    fixtures = repo_root / "crates" / edition.crate / "tests" / "fixtures"
    grib_files = sorted(
        {path for pattern in edition.patterns for path in fixtures.glob(pattern)}
    )
    if not grib_files:
        print(f"No GRIB{edition.number} fixtures found in {fixtures}", file=sys.stderr)
        return 1

    shipped: set[str] = set()
    for grib in grib_files:
        if grib.name in edition.undecodable:
            print(f"skipping {grib.name} (eccodes cannot decode it)")
            continue
        dump = grib_dump_json(grib)
        curated = curate(grib, dump["messages"], edition.keys)
        values = [
            value_block({pair["key"]: pair["value"] for pair in kv_list})
            for kv_list in dump["messages"]
        ]
        # Suffix the whole filename rather than replacing an extension: GRIB1
        # fixtures carry both `.grib1` and `.grib`, and this keeps every
        # snapshot named `<fixture>.eccodes.ref.json` either way.
        ref_path = grib.with_name(grib.name + ".eccodes.ref.json")
        snapshot = {"messages": curated, "values": values}
        ref_path.write_text(json.dumps(snapshot, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {ref_path.relative_to(repo_root)} ({len(curated)} msg)")
        for message in curated:
            shipped.update(k for k, v in message.items() if v is not None)

    # The failure that hid the missing §5 coverage: a curated key eccodes never
    # emits is dropped silently by `curate`, leaving the Rust dispatch arm dead
    # and the section unchecked. Say so here, where the curated list lives.
    never = [k for k in edition.keys if k not in shipped]
    if never:
        print(
            f"GRIB{edition.number}: {len(never)} curated key(s) reached no snapshot "
            f"and are checking nothing: {never}",
            file=sys.stderr,
        )
        return 1
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--edition",
        type=int,
        choices=[e.number for e in EDITIONS],
        help="regenerate only this GRIB edition (default: both)",
    )
    args = parser.parse_args()

    # Both tools ship in the same package, and the fallback is not optional:
    # without `grib_get` the §5 keys silently vanish from the snapshots, which
    # is the exact failure this script now checks for at the end.
    missing_tools = [t for t in ("grib_dump", "grib_get") if shutil.which(t) is None]
    if missing_tools:
        print(
            f"{', '.join(missing_tools)} not on PATH. Install eccodes "
            "(Debian/Ubuntu: `apt install libeccodes-tools`) and re-run.",
            file=sys.stderr,
        )
        return 1

    repo_root = Path(__file__).resolve().parent.parent
    for edition in EDITIONS:
        if args.edition is not None and edition.number != args.edition:
            continue
        code = regenerate(edition, repo_root)
        if code != 0:
            return code
    return 0


if __name__ == "__main__":
    sys.exit(main())
