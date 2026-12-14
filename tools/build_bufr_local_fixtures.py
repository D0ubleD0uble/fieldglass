#!/usr/bin/env python3
"""Build the fixtures and value oracles for local BUFR tables (#2054).

Every file written here is read by `crates/fieldglass-bufr/tests/local.rs`.
The value oracles have the shape `tools/build_bufr_decode_fixtures.py`
gives them, `<name>.values.json`, and are read the same way: each
message's subsets as eccodes flattens them with `bufr_dump -jf`, at full
precision from the eccodes 2.48.0 Python API, with what each `bufr_dump -jf`
printed recorded where it disagrees.

  * `dwd_synop.bufr.values.json`: the values of #1994's real DWD SYNOP,
    whose seven messages use DWD's local elements 0 20 237 to 0 20 239 from
    local table version 8. Both eccodes builds carry that table.
  * `dwd_local.bufr`: a message eccodes 2.48.0 encodes with DWD's local
    table version 8, its 0 20 237 to 239 present, and local elements with
    a scale or a reference value.
  * `ecmwf_local.bufr`: messages eccodes 2.48.0 encodes with ECMWF's local
    tables (center 98): local elements and a local sequence under local
    table version 1, local table version 101's own definition of 0 07 065,
    an element in the WMO's range, and local table version 0, which eccodes
    2.48.0 has a table for.
  * `ncep_dx.bufr`: part of an NCEP observation dump from NOAA's public
    server, cut at message boundaries and kept byte for byte: two runs of
    DX tables messages (data category 11), each ended by a tables message
    of no subsets, each followed by data messages that use NCEP's local
    descriptors. The data messages name local table version 0, so neither
    eccodes build reads them alone: eccodes has no NCEP local tables, and
    doesn't apply a file's tables messages. Their oracle is eccodes 2.48.0
    reading them with the file's own tables, as NCEP's BUFRLIB applies them
    (`readmg` and `rdbfdx` in NCEPLIBS-bufr): each run's Table B and D
    entries, read from its messages by eccodes' own decode, are written as
    an eccodes local table for the data messages after it, in a definitions
    directory searched before eccodes' own.

US government work, public domain: the NCEP file. DWD's open data is CC BY
4.0; the ECMWF messages are hand-built here.

Run from the repository root, with network access for the NCEP file:

    python3 tools/build_bufr_local_fixtures.py

`--encoded-only` writes only the two fixtures eccodes encodes, with no
network.
"""
from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from urllib.request import urlopen

import eccodes as ec

from build_bufr_decode_fixtures import (
    FIXTURES,
    NEWER,
    PINNED,
    PINNED_DUMP,
    agrees,
    check_versions,
    dump,
    exact,
    newer_bin,
    run,
    split_like,
    write_values,
)

# The NCEP dump: GDAS upper air (adpupa) of 2026-12-13 06 UTC, fetched
# 2026-12-14. NOMADS keeps about two days, so the URL stops working soon
# after; the committed bytes are the record, and the pin says which bytes
# they are.
NCEP_URL = "https://nomads.ncep.noaa.gov/pub/data/nccf/com/obsproc/prod/gdas.20261213/gdas.t06z.adpupa.tm00.bufr_d"
NCEP_SHA256 = "86b0c9112280f2a7fc3b06c5196f66000f088b232b2504cceba8f4cc4a941f6f"
# The byte ranges kept: messages 0 to 9 (the first tables run, NCEP's two
# messages of no subsets that carry the dump times, and three data messages)
# and 20 to 25 (the second tables run and two data messages).
NCEP_KEEP = [(0, 37168), (80224, 104416)]


# ---- DWD -----------------------------------------------------------------


def real(name: str) -> None:
    """A real fixture's values from the eccodes 2.48.0 Python API, which the
    pinned 2.34.1 `bufr_dump -jf` must agree with as far as it prints."""
    path = FIXTURES / name
    count = int(run("bufr_count", str(path)).strip())
    messages = []
    for n in range(1, count + 1):
        pinned = dump(PINNED_DUMP, path, n)
        if isinstance(pinned, str):
            raise SystemExit(f"{name} message {n}: {pinned}")
        values = split_like(exact(path, n), pinned)
        if not agrees(pinned, values):
            raise SystemExit(f"{name} message {n}: eccodes {PINNED} and {NEWER} disagree")
        messages.append({"values_from": f"eccodes {NEWER}, agreeing with {PINNED}", "subsets": values})
    write_values(path, messages)
    print(f"{name}: {count} messages")


# ---- ECMWF ---------------------------------------------------------------


def ecmwf(local_version: int, descriptors: list[int], values: dict[str, list], centre: int = 98) -> bytes:
    """A message eccodes 2.48.0 encodes for `centre` (ECMWF's 98 unless
    given), sub-center 0, master table version 38, under `local_version`."""
    h = ec.codes_bufr_new_from_samples("BUFR4")
    try:
        ec.codes_set(h, "bufrHeaderCentre", centre)
        ec.codes_set(h, "bufrHeaderSubCentre", 0)
        ec.codes_set(h, "masterTablesVersionNumber", 38)
        ec.codes_set(h, "localTablesVersionNumber", local_version)
        ec.codes_set(h, "numberOfSubsets", 1)
        ec.codes_set(h, "compressedData", 0)
        ec.codes_set_array(h, "unexpandedDescriptors", descriptors)
        for key, value in values.items():
            for rank, v in enumerate(value, start=1):
                if v is None:
                    ec.codes_set_missing(h, f"#{rank}#{key}")
                else:
                    ec.codes_set(h, f"#{rank}#{key}", v)
        ec.codes_set(h, "pack", 1)
        return ec.codes_get_message(h)
    finally:
        ec.codes_release(h)


def ecmwf_cases() -> list[dict]:
    return [
        {
            "name": "local table version 1: local elements, and local sequence 3 01 193",
            "bytes": ecmwf(
                1,
                [1192, 301193, 1208, 12101],
                {
                    "modelVersionNumber": [17],
                    "satelliteIdentifier": [784],
                    "centre": [98],
                    "velocityOfPlatformX": [-7123.45678],
                    "airTemperature": [271.35],
                },
            ),
        },
        {
            "name": "local table version 101: its own 0 07 065, in the WMO's range, and local 0 12 193",
            "bytes": ecmwf(
                101,
                [7065, 12193, 12101],
                {"waterPressure": [12.34], "coldestClusterTemperature": [210.4], "airTemperature": [None]},
            ),
        },
        {
            "name": "local table version 0, which eccodes 2.48.0 has a table for",
            "bytes": ecmwf(0, [1192, 1205], {"modelVersionNumber": [3], "satelliteIdentifier": [None]}),
        },
    ]


def dwd_cases() -> list[dict]:
    """DWD's local elements with values present, which the real SYNOP's
    are not, and local elements with a scale or reference value."""
    return [
        {
            "name": "local table version 8: 0 20 237 to 239 present, and elements with a scale or reference value",
            "bytes": ecmwf(
                8,
                [20237, 20238, 20239, 7231, 11192, 1243],
                {
                    "meteorologicalOpticalRange": [5000],
                    "minimumMeteorologicalOpticalRange": [1200],
                    "maximumMeteorologicalOpticalRange": [70000],
                    "heightOfModelOrography": [350],
                    "uComponentAt10M": [-3.7],
                    "routesKilometerOfRoad": [123400],
                },
                centre=78,
            ),
        },
    ]


def built(name: str, cases: list[dict]) -> None:
    path = FIXTURES / name
    path.write_bytes(b"".join(case["bytes"] for case in cases))
    write_values(path, encoded_oracle(path, cases))
    print(f"{name}: {len(cases)} messages, {path.stat().st_size} bytes")


def encoded_oracle(path: Path, built: list[dict]) -> list[dict]:
    newer_tool = str(newer_bin() / "bufr_dump")
    out = []
    for count, case in enumerate(built, start=1):
        newer = dump(newer_tool, path, count)
        if isinstance(newer, str):
            raise SystemExit(f"{path.name} message {count}: eccodes {NEWER} can't decode its own: {newer}")
        entry = {
            "name": case["name"],
            "built_by": f"eccodes {NEWER}",
            "values_from": f"eccodes {NEWER}",
            "subsets": split_like(exact(path, count), newer),
        }
        pinned = dump(PINNED_DUMP, path, count)
        for version, printed in [(NEWER, newer), (PINNED, pinned)]:
            if not agrees(printed, entry["subsets"]):
                entry["eccodes_" + version.replace(".", "_") + "_jf"] = printed
        out.append(entry)
    return out


# ---- NCEP DX -------------------------------------------------------------


def header(path: Path, count: int) -> dict:
    with path.open("rb") as f:
        for _ in range(count - 1):
            ec.codes_release(ec.codes_bufr_new_from_file(f))
        h = ec.codes_bufr_new_from_file(f)
    try:
        keys = ["dataCategory", "bufrHeaderCentre", "bufrHeaderSubCentre", "localTablesVersionNumber", "numberOfSubsets"]
        return {k: ec.codes_get(h, k) for k in keys}
    finally:
        ec.codes_release(h)


def text(value) -> str:
    return value.strip() if isinstance(value, str) else ""


def dx_entries(pairs: list) -> tuple[list[str], list[str]]:
    """Table B rows and Table D definitions, in eccodes' `element.table` and
    `sequence.def` syntax, from a tables message's `[code, value]` pairs."""
    records: list[list] = []
    for code, value in pairs:
        if code == 10:
            records.append([])
        if records:
            records[-1].append((code, value))
    rows, sequences = [], []
    for record in records:
        fields: dict = {}
        members = []
        for code, value in record:
            if code == 30:
                members.append(text(value))
            elif isinstance(code, int):
                fields.setdefault(code, text(value))
        number = fields[10] + fields[11] + fields[12]
        if fields[10] == "0":
            unit = fields[15]
            scale = int((fields[16] or "+").replace("+", "") + "1") * int(fields[17])
            reference = int((fields[18] or "+").replace("+", "") + "1") * int(fields[19])
            width = int(fields[20])
            upper = unit.upper()
            kind = (
                "string" if upper == "CCITT IA5"
                else "table" if "CODE TABLE" in upper
                else "flag" if "FLAG TABLE" in upper
                else "double" if scale > 0
                else "long"
            )
            name = " ".join(f"{fields[13]} {fields.get(14, '')}".split())
            rows.append(f"{number}|ncep{number}|{kind}|{name}|{unit}|{scale}|{reference}|{width}|NA|0|0")
        elif fields[10] == "3":
            # NCEP's tables list some WMO sequences (3 03 051, 3 03 054)
            # with no members. That defines nothing, and the reader keeps
            # the master table's definition, as this does.
            if members:
                sequences.append((number, members))
        else:
            raise SystemExit(f"a tables message defines {number}")
    return rows, sequences


def ends_open(members: list[str]) -> bool:
    """Whether a sequence ends with a replication whose descriptors are all
    after it: `1 XX YYY` last, or `1 XX 000` and its factor last. NCEP's
    tables do this (3 60 001 to 3 60 004, BUFRLIB's replication
    mnemonics): the replication repeats what follows the sequence where it
    is used."""
    if members[-1].startswith("1"):
        return True
    return len(members) >= 2 and members[-2].startswith("1") and members[-2].endswith("000") and members[-1].startswith("031")


def sequence_def(sequences: list[tuple[str, list[str]]]) -> str:
    """The sequences as an eccodes `sequence.def`, with every sequence that
    `ends_open` written out in place wherever another sequence names it.
    eccodes expands each sequence on its own and refuses a replication that
    runs past its end; written out, the replication and what it repeats are
    in one list, which is what BUFRLIB reads."""
    table = dict(sequences)
    open_ = {number for number, members in sequences if ends_open(members)}

    def inline(members: list[str], depth: int = 0) -> list[str]:
        if depth > 32:
            raise SystemExit("sequences that end open name each other in a loop")
        out: list[str] = []
        for m in members:
            out += inline(table[m], depth + 1) if m in open_ else [m]
        return out

    return "".join(f'"{n}" = [ ' + ", ".join(inline(m)) + " ]\n" for n, m in sequences if n not in open_)


def exact_with(definitions: Path, path: Path, count: int) -> list:
    """`exact` in a child process whose eccodes searches `definitions`
    first: eccodes caches what it read, so one process reads with one
    path."""
    env = dict(os.environ, ECCODES_DEFINITION_PATH=f"{definitions}:{ec.codes_definition_path()}")
    out = subprocess.run(
        [sys.executable, __file__, "--exact", str(path), str(count)],
        env=env, check=True, capture_output=True, text=True, encoding="utf-8",
    )
    return json.loads(out.stdout)


def dump_with(tool: str, defaults: str, definitions: Path, path: Path, count: int) -> list | str:
    previous = os.environ.get("ECCODES_DEFINITION_PATH")
    os.environ["ECCODES_DEFINITION_PATH"] = f"{definitions}:{defaults}"
    try:
        return dump(tool, path, count)
    finally:
        if previous is None:
            del os.environ["ECCODES_DEFINITION_PATH"]
        else:
            os.environ["ECCODES_DEFINITION_PATH"] = previous


def ncep() -> None:
    with urlopen(NCEP_URL) as response:  # single-argument urlopen, see the repository's semgrep rule
        payload = response.read()
    digest = hashlib.sha256(payload).hexdigest()
    if digest != NCEP_SHA256:
        raise SystemExit(f"{NCEP_URL} hashes to {digest}, pinned {NCEP_SHA256}")
    path = FIXTURES / "ncep_dx.bufr"
    path.write_bytes(b"".join(payload[a:b] for a, b in NCEP_KEEP))
    count = int(run("bufr_count", str(path)).strip())
    newer_tool = str(newer_bin() / "bufr_dump")
    pinned_defaults = run("codes_info", "-d").strip()
    messages = []
    with tempfile.TemporaryDirectory() as scratch:
        rows: list[str] = []
        sequences: list[str] = []
        run_open = False
        run_number = 0
        definitions: Path | None = None
        first = last = None
        for n in range(1, count + 1):
            info = header(path, n)
            if info["dataCategory"] == 11:
                if not run_open:
                    rows, sequences, run_open, first = [], [], True, n - 1
                    run_number += 1
                if info["numberOfSubsets"] == 0:
                    run_open = False
                else:
                    b, d = dx_entries(exact(path, n))
                    rows += b
                    sequences += d
                    last = n - 1
                values = exact(path, n)
                pinned = dump(PINNED_DUMP, path, n)
                newer = dump(newer_tool, path, n)
                entry = {
                    "name": f"tables message, run {run_number}",
                    "values_from": f"eccodes {NEWER}",
                    "subsets": split_like(values, newer) if info["numberOfSubsets"] else [],
                }
                if info["numberOfSubsets"]:
                    for version, printed in [(NEWER, newer), (PINNED, pinned)]:
                        if not agrees(printed, entry["subsets"]):
                            entry["eccodes_" + version.replace(".", "_") + "_jf"] = printed
                messages.append(entry)
                continue
            run_open = False
            if definitions is None or definitions.name != f"run{run_number}":
                definitions = Path(scratch) / f"run{run_number}"
                local = definitions / "bufr" / "tables" / "0" / "local" / str(info["localTablesVersionNumber"])
                local = local / str(info["bufrHeaderCentre"]) / str(info["bufrHeaderSubCentre"])
                local.mkdir(parents=True)
                (local / "element.table").write_text(
                    "#code|abbreviation|type|name|unit|scale|reference|width|crex_unit|crex_scale|crex_width\n"
                    + "\n".join(rows) + "\n", encoding="utf-8")
                (local / "sequence.def").write_text(sequence_def(sequences), encoding="utf-8")
            entry = {
                "name": f"data message, read with the tables of messages {first} to {last}",
                "values_from": f"eccodes {NEWER}, with the file's tables as a local table",
            }
            if info["numberOfSubsets"] == 0:
                entry["subsets"] = []
            else:
                newer = dump_with(newer_tool, ec.codes_definition_path(), definitions, path, n)
                if isinstance(newer, str):
                    raise SystemExit(f"ncep_dx.bufr message {n}: {newer}")
                entry["subsets"] = split_like(exact_with(definitions, path, n), newer)
                pinned = dump_with(PINNED_DUMP, pinned_defaults, definitions, path, n)
                if not agrees(pinned, entry["subsets"]):
                    entry["eccodes_" + PINNED.replace(".", "_") + "_jf"] = pinned
                alone = dump(newer_tool, path, n)
                entry["eccodes_alone"] = alone if isinstance(alone, str) else "decodes"
            messages.append(entry)
    write_values(path, messages)
    print(f"ncep_dx.bufr: {count} messages, {path.stat().st_size} bytes")


def main() -> int:
    if sys.argv[1:2] == ["--exact"]:
        print(json.dumps(exact(Path(sys.argv[2]), int(sys.argv[3]))))
        return 0
    check_versions()
    built("ecmwf_local.bufr", ecmwf_cases())
    built("dwd_local.bufr", dwd_cases())
    if sys.argv[1:2] == ["--encoded-only"]:
        # Without the network: NOMADS keeps the NCEP file about two days.
        return 0
    real("dwd_synop.bufr")
    ncep()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
