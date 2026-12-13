#!/usr/bin/env python3
"""Generate eccodes' `typeOfLevel` names for `MessageFilter` (#2053).

`MessageFilter`'s `typeOfLevel` key compares a message's surface by the name
eccodes gives it (`isobaricInhPa`, `surface`, `heightAboveGround`), as
`grib_ls -w typeOfLevel=...` does. eccodes computes that name from a concept:
a list of entries, each a name and the key values a message must have to
take it. This script turns the concept files into Rust data, and
`crates/fieldglass/src/session/lookup/type_of_level.rs` evaluates them by
eccodes' rule.

Source: an eccodes install's definitions (Apache-2.0), pinned to **2.34.1**,
the version the rest of the repo validates against:

* GRIB1: `grib1/typeOfLevel.def`, and `grib1/localConcepts/<centre>/typeOfLevel.def`;
* GRIB2: `grib2/typeOfLevelConcept.def`, and
  `grib2/localConcepts/<centre>/typeOfLevelConcept.def`;
* `common/c-1.table` (GRIB1) and `common/c-11.table` (GRIB2), whose
  abbreviation column is the `<centre>` directory name, to key the local
  files by center code.

The rule, from eccodes' `action_class_concept` and `grib_accessor_class_concept`:
a center's local file is read first and the master file after it, as one list.
An entry matches when every one of its conditions holds; the match with the
most conditions wins, and of several with as many, the last in the list. So a
master entry beats a local one it ties with. With no match, GRIB2 is
`unknown`; GRIB1 asks the same question of ECMWF's local file and the master
(eccodes' `typeOfLevelECMF`) before it is `unknown`.

A condition on a key this script does not know stops it rather than being
dropped, since an entry with a condition left out would match messages eccodes
does not give that name.

Regenerate:

    python3 tools/gen_type_of_level.py && cargo fmt

Add `--oracle` to rebuild `crates/fieldglass/tests/fixtures/type_of_level.eccodes.ref.json`
too, which needs the eccodes tools on PATH: the name eccodes 2.34.1 gives
every GRIB2 first-surface type at ECMWF and NCEP, alone and as a layer, and
every GRIB1 level type at every center with a local file and one without. The
Rust tests compare the table's answer with it, so they need no eccodes.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFINITIONS = Path("/usr/share/eccodes/definitions")
OUT = ROOT / "crates/fieldglass/src/session/lookup/type_of_level_table.rs"
ORACLE = ROOT / "crates/fieldglass/tests/fixtures/type_of_level.eccodes.ref.json"
BASE1 = ROOT / "crates/fieldglass-grib1/tests/fixtures/j_consecutive_latlon.grib1"
BASE2 = ROOT / "crates/fieldglass-grib2/tests/fixtures/j_consecutive_latlon.grib2"

# Each key a condition may name, and the Rust variant that holds it.
GRIB1_KEYS = {"indicatorOfTypeOfLevel": "IndicatorOfTypeOfLevel", "level": "Level"}
GRIB2_KEYS = {
    "typeOfFirstFixedSurface": "TypeOfFirstFixedSurface",
    "scaleFactorOfFirstFixedSurface": "ScaleFactorOfFirstFixedSurface",
    "scaledValueOfFirstFixedSurface": "ScaledValueOfFirstFixedSurface",
    "typeOfSecondFixedSurface": "TypeOfSecondFixedSurface",
    "scaleFactorOfSecondFixedSurface": "ScaleFactorOfSecondFixedSurface",
    "scaledValueOfSecondFixedSurface": "ScaledValueOfSecondFixedSurface",
    "pressureUnits": "PressureUnits",
    "genVertHeightCoords": "GenVertHeightCoords",
    "NV": "Nv",
}
# The keys a `missing()` value is allowed on: the ones eccodes can code missing.
MAY_BE_MISSING = {
    "level",
    "scaleFactorOfFirstFixedSurface",
    "scaledValueOfFirstFixedSurface",
    "scaleFactorOfSecondFixedSurface",
    "scaledValueOfSecondFixedSurface",
}

ENTRY = re.compile(r"'([^']+)'\s*=\s*\{([^}]*)\}", re.S)


def parse(path: Path, keys: dict[str, str]) -> list[tuple[str, list[str]]]:
    """The entries of one concept file, each a name and its conditions as Rust
    expressions."""
    text = "\n".join(
        line.split("#", 1)[0] for line in path.read_text(encoding="utf-8").splitlines()
    )
    entries = []
    for name, body in ENTRY.findall(text):
        conditions = []
        for part in body.split(";"):
            part = part.strip()
            if not part:
                continue
            key, value = (s.strip() for s in part.split("=", 1))
            if key == "dummyc":
                # 2.34.1 has no `unknown = {dummyc=1;}` entry; a later one
                # would be the fallback, which the evaluator already is.
                raise SystemExit(f"{path}: `dummyc` is the fallback; read it by hand")
            if key not in keys:
                raise SystemExit(f"{path}: entry {name!r} has a condition on {key!r}")
            variant = keys[key]
            if value == "missing()":
                if key not in MAY_BE_MISSING:
                    raise SystemExit(f"{path}: {key} cannot be missing")
                conditions.append(f"{variant}(None)")
            elif value.startswith("'") or value.startswith('"'):
                conditions.append(f"{variant}({json.dumps(value[1:-1])})")
            elif key in MAY_BE_MISSING:
                conditions.append(f"{variant}(Some({int(value)}))")
            else:
                conditions.append(f"{variant}({int(value)})")
        entries.append((name, conditions))
    return entries


def centres(table: str) -> dict[str, list[int]]:
    """Every center code of a common code table, by its abbreviation."""
    by_name: dict[str, list[int]] = {}
    path = DEFINITIONS / "common" / table
    for line in path.read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if line.startswith("#") or len(parts) < 2 or not parts[0].isdigit():
            continue
        by_name.setdefault(parts[1], []).append(int(parts[0]))
    return by_name


def local_files(edition: str, filename: str, table: str) -> list[tuple[int, Path]]:
    codes = centres(table)
    files = []
    for directory in sorted((DEFINITIONS / edition / "localConcepts").iterdir()):
        path = directory / filename
        if path.is_file():
            for code in codes.get(directory.name, []):
                files.append((code, path))
    return sorted(files)


def rust_entries(entries: list[tuple[str, list[str]]]) -> str:
    rows = []
    for name, conditions in entries:
        rows.append(f"    Entry {{ name: {json.dumps(name)}, conditions: &[{', '.join(conditions)}] }},")
    return "&[\n" + "\n".join(rows) + "\n]"


def generate() -> None:
    sections = []
    names: set[str] = {"unknown"}
    for edition, filename, table, keys, code_type in (
        ("grib1", "typeOfLevel.def", "c-1.table", GRIB1_KEYS, "u8"),
        ("grib2", "typeOfLevelConcept.def", "c-11.table", GRIB2_KEYS, "u16"),
    ):
        master = parse(DEFINITIONS / edition / filename, keys)
        names.update(name for name, _ in master)
        upper = edition.upper()
        sections.append(
            f"/// `{edition}/{filename}`.\npub(crate) static {upper}_MASTER: &[Entry] = {rust_entries(master)};\n"
        )
        local_rows = []
        for code, path in local_files(edition, filename, table):
            entries = parse(path, keys)
            names.update(name for name, _ in entries)
            relative = path.relative_to(DEFINITIONS).as_posix()
            local_rows.append(f"    // `{relative}`\n    ({code}, {rust_entries(entries)}),")
        sections.append(
            f"/// Each center's local file, by center code.\n"
            f"pub(crate) static {upper}_LOCAL: &[({code_type}, &[Entry])] = &[\n"
            + "\n".join(local_rows)
            + "\n];\n"
        )
    sections.append(
        "/// Every name either edition's concept gives, sorted, `unknown` included.\n"
        "pub(crate) static NAMES: &[&str] = &[\n"
        + "\n".join(f"    {json.dumps(n)}," for n in sorted(names))
        + "\n];\n"
    )
    header = (
        "// @generated by tools/gen_type_of_level.py from the eccodes 2.34.1\n"
        "// definitions; do not edit. Regenerate with the script.\n\n"
        "use super::Condition::*;\n"
        "use super::Entry;\n\n"
    )
    OUT.write_text(header + "\n".join(sections), encoding="utf-8")


def grib_ls(path: Path) -> list[str]:
    out = subprocess.run(
        ["grib_get", "-p", "typeOfLevel", str(path)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    ).stdout
    return out.split()


def build(base: Path, settings: list[str]) -> list[str]:
    """The `typeOfLevel` of `base` rewritten by each of `settings`."""
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "all.grib"
        with out.open("wb") as all_messages:
            for i, s in enumerate(settings):
                one = Path(tmp) / f"{i}.grib"
                subprocess.run(["grib_set", "-s", s, str(base), str(one)], check=True)
                all_messages.write(one.read_bytes())
        names = grib_ls(out)
    if len(names) != len(settings):
        raise SystemExit(f"grib_ls named {len(names)} of {len(settings)} messages")
    return names


def oracle() -> None:
    require_pinned_eccodes()
    v = subprocess.run(["grib_get", "-V"], capture_output=True, text=True, encoding="utf-8", check=True).stdout
    grib2_cases = []
    for centre in (98, 7):
        for first in range(256):
            for second in (255, first):
                grib2_cases.append(
                    {"centre": centre, "first": first, "second": second}
                )
    grib2 = build(
        BASE2,
        [
            f"centre={c['centre']},typeOfFirstFixedSurface={c['first']},"
            f"typeOfSecondFixedSurface={c['second']}"
            for c in grib2_cases
        ],
    )
    grib1_cases = [
        {"centre": centre, "type": t} for centre in (98, 7, 78, 34, 82, 233, 74) for t in range(256)
    ]
    grib1 = build(
        BASE1,
        [f"centre={c['centre']},indicatorOfTypeOfLevel={c['type']}" for c in grib1_cases],
    )
    for case, name in zip(grib2_cases, grib2):
        case["typeOfLevel"] = name
    for case, name in zip(grib1_cases, grib1):
        case["typeOfLevel"] = name
    ORACLE.write_text(
        json.dumps({"eccodes": v.strip(), "grib2": grib2_cases, "grib1": grib1_cases}, indent=1) + "\n",
        encoding="utf-8",
    )


def require_pinned_eccodes() -> None:
    """Refuse to run on any eccodes but the pin: the definitions read and the
    tools the oracle runs come from the one installed package."""
    version = subprocess.run(
        ["grib_get", "-V"], capture_output=True, text=True, encoding="utf-8", check=True
    ).stdout.strip()
    if "2.34.1" not in version:
        raise SystemExit(f"needs the pinned eccodes 2.34.1, found {version}")


if __name__ == "__main__":
    require_pinned_eccodes()
    generate()
    if "--oracle" in sys.argv[1:]:
        oracle()
