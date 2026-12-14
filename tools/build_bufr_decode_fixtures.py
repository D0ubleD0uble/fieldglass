#!/usr/bin/env python3
"""Build the BUFR decoder's fixtures and their value oracles (#1995).

Every file written here is read by `crates/fieldglass-bufr/tests/decode.rs`.

The value oracle of a file, `<name>.values.json`, holds each message's
subsets as eccodes flattens them with `bufr_dump -jf`: one `[code, value]`
pair per entry, in order, a delayed replication factor included and a new
reference value 2 03 defines left out. A value is a number, a text, or
`null` for missing.

Two eccodes builds are used, and the oracle says which one each message's
values come from:

  * 2.34.1, the command line tools on the PATH, the version the repository
    pins. It is the oracle for the real fixtures, `dwd_temp.bufr` and
    `ecmwf_tc_tracks.bufr`, which #1994 committed.
  * 2.48.0, the `eccodes` wheel from PyPI (`eccodeslib`, which ships its own
    `bufr_dump`). It encodes the hand-built messages it can, and is the
    value oracle for them, because eccodes fixed bugs in exactly these
    cases after 2.34.1: ECC-971 and ECC-2153 (fixed and nested replication,
    an empty inner one; 2.45), ECC-2189 (2 01 and 2 02 cancelled, and a
    missing value at a changed width; 2.45), ECC-2195 (a descriptor after a
    delayed replication in one sequence; 2.47) and ECC-2300 (a delayed
    factor of 0 followed by more descriptors; 2.48). What 2.34.1 makes of
    each is recorded beside it.

Where eccodes can't encode a case, the message is written here bit by bit
and the values the builder wrote are the expected ones. Where eccodes
decodes a case against the WMO Manual on Codes, the oracle holds the
specification's values and records what eccodes 2.48.0 reads, with the
clause, as a divergence:

  * Table C note 10: operators aren't applied to class 31, so a delayed
    replication factor read while 2 01 is in force keeps its Table B width.
    eccodes 2.34.1 widens it; 2.48.0 no longer does.
  * Table B note 127: under 0 31 011 and 0 31 012, a delayed descriptor and
    data repetition, the value of a single element is read once and
    repeated. Several descriptors are read once and repeated as well, which
    generalizes the note. eccodes reads them once per repetition, as for a
    replication.
  * Table C, 2 06: "YYY bits of data are described by the immediately
    following descriptor", one descriptor. eccodes reads the element after
    a described code table element at the 2 06 width as well.

Run from the repository root:

    python3 tools/build_bufr_decode_fixtures.py
"""
from __future__ import annotations

import json
import subprocess
import tempfile
from pathlib import Path

import eccodes as ec

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "crates" / "fieldglass-bufr" / "tests" / "fixtures"
PINNED = "2.34.1"
NEWER = "2.48.0"
PINNED_DUMP = "bufr_dump"


def run(*args: str) -> str:
    out = subprocess.run(args, check=True, capture_output=True, text=True, encoding="utf-8")
    return out.stdout


def newer_bin() -> Path:
    import eccodeslib  # the wheel's binaries live beside it

    return Path(eccodeslib.__file__).resolve().parent / "bin"


def check_versions() -> None:
    pinned = run("codes_info", "-v").strip()
    if pinned != PINNED:
        raise SystemExit(f"eccodes {pinned} on the PATH; the oracle is pinned to {PINNED}")
    newer = run(str(newer_bin() / "codes_info"), "-v").strip()
    if newer != NEWER or ec.codes_get_api_version() != NEWER:
        raise SystemExit(f"the eccodes wheel is {newer}; this builder wants {NEWER}")


def dump(tool: str, path: Path, count: int) -> list | str:
    """Message `count` of `path` (from 1) as `bufr_dump -jf` flattens it:
    a list of subsets, each a list of `[code, value]`, the code `"text"` for
    the characters of 2 05, which `-jf` gives no code. The first line of the
    error when eccodes can't decode it.

    `-jf` prints a number with `%g`, six significant digits, so these values
    are compared to the exact ones only that far (see `agrees`)."""
    out = subprocess.run(
        [tool, "-jf", "-w", f"count={count}", str(path)],
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    errors = [line for line in out.stderr.splitlines() if "ERROR" in line]
    if out.returncode != 0 or errors:
        return (errors or out.stderr.splitlines() or ["failed"])[0].strip()
    items = json.loads(out.stdout)["messages"]
    subsets: list = []
    for item in items:
        if item["key"] == "subsetNumber":
            subsets.append([])
            continue
        if not subsets:
            subsets.append([])
        code = int(item["code"]) if "code" in item else item["key"]
        subsets[-1].append([code, item["value"]])
    return subsets


def exact(path: Path, count: int) -> list:
    """Message `count` of `path` read with the eccodes 2.48.0 Python API, in
    data order: `[code, value]` per data key, at full double precision."""
    with path.open("rb") as f:
        for _ in range(count - 1):
            ec.codes_release(ec.codes_bufr_new_from_file(f))
        h = ec.codes_bufr_new_from_file(f)
    try:
        ec.codes_set(h, "unpack", 1)
        it = ec.codes_bufr_keys_iterator_new(h)
        out = []
        while ec.codes_bufr_keys_iterator_next(it):
            key = ec.codes_bufr_keys_iterator_get_name(it)
            if not key.startswith("#"):
                continue
            name = key.split("#", 2)[2]
            if name == "text":
                code: int | str = "text"
            else:
                try:
                    code = ec.codes_get(h, f"{key}->code", ktype=int)
                except ec.KeyValueNotFoundError:
                    continue
            if ec.codes_is_missing(h, key):
                value = None
            elif ec.codes_get_native_type(h, key) is str:
                value = ec.codes_get_string(h, key)
            else:
                value = ec.codes_get_double(h, key)
                if value == int(value):
                    value = int(value)
            out.append([code, value])
        ec.codes_bufr_keys_iterator_delete(it)
        return out
    finally:
        ec.codes_release(h)


def split_like(flat: list, subsets: list) -> list:
    """`flat`, cut into the subsets `bufr_dump -jf` printed, whose codes it
    must match one for one."""
    out, at = [], 0
    for subset in subsets:
        part = flat[at : at + len(subset)]
        if [c for c, _ in part] != [c for c, _ in subset]:
            raise SystemExit("the Python API and bufr_dump -jf list different elements")
        out.append(part)
        at += len(subset)
    if at != len(flat):
        raise SystemExit("the Python API lists more elements than bufr_dump -jf")
    return out


def agrees(printed: list | str, values: list) -> bool:
    """Whether `-jf` output says what `values` say, to the six significant
    digits it prints a number with. Text is compared without trailing
    spaces, which eccodes drops."""
    if isinstance(printed, str) or len(printed) != len(values):
        return False
    for a, b in zip(printed, values):
        if len(a) != len(b):
            return False
        for (ca, va), (cb, vb) in zip(a, b):
            if ca != cb and not (ca == "text" and isinstance(cb, int) and cb // 1000 == 205):
                return False
            if isinstance(vb, str):
                if not isinstance(va, str) or va.rstrip(" ") != vb.rstrip(" "):
                    return False
            elif isinstance(vb, dict):
                return False
            elif vb is None or va is None:
                if va is not vb:
                    return False
            elif float(f"{vb:g}") != va:
                return False
    return True


# ---- hand-built messages ---------------------------------------------------


class Bits:
    """Section 4's data, written most significant bit first."""

    def __init__(self) -> None:
        self.bits: list[int] = []

    def put(self, value: int, width: int) -> "Bits":
        if value < 0 or value >= 1 << width:
            raise SystemExit(f"{value} doesn't fit {width} bits")
        self.bits.extend((value >> (width - 1 - i)) & 1 for i in range(width))
        return self

    def ones(self, width: int) -> "Bits":
        return self.put((1 << width) - 1, width)

    def text(self, text: str, chars: int) -> "Bits":
        data = text.encode("ascii").ljust(chars, b" ")
        for b in data[:chars]:
            self.put(b, 8)
        return self

    def octets(self) -> bytes:
        bits = self.bits + [0] * (-len(self.bits) % 8)
        return bytes(int("".join(map(str, bits[i : i + 8])), 2) for i in range(0, len(bits), 8))


def section(body: bytes) -> bytes:
    return (3 + len(body)).to_bytes(3, "big") + body


def descriptor(number: int) -> bytes:
    f, x, y = number // 100000, number // 1000 % 100, number % 1000
    return ((f << 14) | (x << 8) | y).to_bytes(2, "big")


def message(descriptors: list[int], data: Bits, subsets: int = 1) -> bytes:
    """An edition 4 message of master table version 38, uncompressed."""
    section_1 = section(
        bytes([0])  # master table
        + (98).to_bytes(2, "big")  # center
        + (0).to_bytes(2, "big")  # sub-center
        + bytes([0, 0, 0, 0, 255, 38, 0])  # update, flags, category, subcategories, versions
        + (2026).to_bytes(2, "big")
        + bytes([12, 13, 6, 0, 0])
    )
    section_3 = section(
        b"\0" + subsets.to_bytes(2, "big") + bytes([0x80]) + b"".join(map(descriptor, descriptors))
    )
    section_4 = section(b"\0" + data.octets())
    body = section_1 + section_3 + section_4 + b"7777"
    return b"BUFR" + (8 + len(body)).to_bytes(3, "big") + bytes([4]) + body


# ---- messages eccodes encodes ----------------------------------------------


def encoded(
    descriptors: list[int],
    values: dict[str, list],
    subsets: int = 1,
    factors: dict[str, list[int]] | None = None,
    references: list[int] | None = None,
) -> bytes:
    """A message eccodes 2.48.0 encodes: edition 4, master table version 38,
    uncompressed, `values` set by key over every occurrence in order."""
    h = ec.codes_bufr_new_from_samples("BUFR4")
    try:
        ec.codes_set(h, "masterTablesVersionNumber", 38)
        ec.codes_set(h, "localTablesVersionNumber", 0)
        ec.codes_set(h, "numberOfSubsets", subsets)
        ec.codes_set(h, "compressedData", 0)
        for key, counts in (factors or {}).items():
            ec.codes_set_array(h, key, counts)
        if references is not None:
            ec.codes_set_array(h, "inputOverriddenReferenceValues", references)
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


MISSING = None


def cases() -> dict[str, list[dict]]:
    """Each file's messages: how it was built, and, for one written by hand,
    the values expected per the specification."""
    operators = [
        {
            "name": "2 01 and 2 02, cancelled, with a missing value at the changed width (ECC-2189)",
            "bytes": encoded(
                [201134, 202130, 12101, 12101, 201000, 12101, 202000, 12101, 7004],
                {"airTemperature": [287.125, MISSING, 6.25, 287.12], "pressure": [101320]},
            ),
        },
        {
            "name": "2 03: new reference values, applied, then cancelled",
            "bytes": encoded(
                [203012, 12101, 7004, 203255, 12101, 7004, 12101, 203000, 12101],
                {
                    "airTemperature": [-10.5, 0.25, 250.0],
                    "pressure": [-5000],
                },
                references=[-2000, -1000],
            ),
        },
        {
            "name": "2 07: scale, reference and width together, then cancelled",
            "bytes": encoded(
                [207002, 12101, 12101, 207000, 12101, 7004],
                {"airTemperature": [287.1234, MISSING, 287.12], "pressure": [101320]},
            ),
        },
        {
            "name": "2 08: a character field widened, then cancelled",
            "bytes": encoded(
                [208030, 1015, 208000, 1015, 1015],
                {"stationOrSiteName": ["A NAME OF THIRTY CHARACTERS 30", "TWENTY CHARACTERS 20", MISSING]},
            ),
        },
        hand(
            "2 05: characters with no descriptor of their own",
            [12101, 205004, 12101, 205002, 12101],
            Bits().put(28712, 16).text("WMO ", 4).put(28713, 16).text("ab", 2).put(28714, 16),
            [[[12101, 287.12], [205004, "WMO "], [12101, 287.13], [205002, "ab"], [12101, 287.14]]],
        ),
        hand(
            "2 06: a local element skipped, and a numeric element it describes",
            [206020, 63255, 12101, 206012, 12101, 12101],
            Bits().put(0xABCDE, 20).put(28712, 16).put(4000, 12).put(28714, 16),
            # eccodes can't decode 0 63 255, which it has no table for: the
            # values are the specification's, and eccodes' reading of a
            # known numeric element under 2 06 (width YYY, reference 0, scale
            # 0, ADR-0020 decision 6).
            [[[63255, {"skipped": 20}], [12101, 287.12], [12101, 4000], [12101, 287.14]]],
        ),
        {
            "name": "missing values: all ones, except at a width of 1 bit",
            "bytes": encoded(
                [12101, 2001, 2002, 1015, 201113, 12101, 201000],
                {
                    # 0 12 101 is 1 bit under 2 01 113, and 1 is its value.
                    "airTemperature": [MISSING, 0.01],
                    "stationType": [MISSING],
                    "instrumentationForWindMeasurement": [MISSING],
                    "stationOrSiteName": [MISSING],
                },
            ),
        },
    ]
    replications = [
        {
            "name": "fixed replication, nested (ECC-971)",
            "bytes": encoded(
                [103002, 7004, 101002, 12101, 12103],
                {
                    "pressure": [85000, 70000],
                    "airTemperature": [280.1, 279.1, 270.1, 269.1],
                    "dewpointTemperature": [260.5],
                },
            ),
        },
        {
            "name": "delayed replication: 0 31 000, 0 31 001 and 0 31 002",
            "bytes": encoded(
                [101000, 31000, 12101, 101000, 31001, 7004, 101000, 31002, 11001],
                {
                    "airTemperature": [280.5],
                    "pressure": [100000, 85000, 70000],
                    "windDirection": [10, 20, 30, 40, 50],
                },
                factors={
                    "inputShortDelayedDescriptorReplicationFactor": [1],
                    "inputDelayedDescriptorReplicationFactor": [3],
                    "inputExtendedDelayedDescriptorReplicationFactor": [5],
                },
            ),
        },
        {
            "name": "a descriptor after a delayed replication in one sequence (ECC-2195)",
            "bytes": encoded(
                [306017],
                {
                    "indicatorForDigitization": [1],
                    "temperatureOrSalinityMeasurementQualifier": [2, 3],
                    "waterPressure": [100000, 200000],
                    "qualifierForGtsppQualityFlag": [1, 2, 3, 4],
                    "globalGtsppQualityFlag": [1, 1, 2, 2],
                    "oceanographicWaterTemperature": [290.125, 289.5],
                },
                factors={"inputExtendedDelayedDescriptorReplicationFactor": [2]},
            ),
        },
        {
            "name": "a delayed factor of 0, then more descriptors (ECC-2300)",
            "bytes": encoded(
                [101000, 31001, 12101, 7004, 12103],
                {"pressure": [85000], "dewpointTemperature": [270.5]},
                factors={"inputDelayedDescriptorReplicationFactor": [0]},
            ),
        },
        {
            "name": "nested delayed replications, an inner factor 0 (ECC-2153)",
            "bytes": encoded(
                [104000, 31001, 7004, 101000, 31001, 12101, 12103],
                {
                    "pressure": [100000, 85000, 70000],
                    "airTemperature": [280.1, 280.2, 270.1],
                    "dewpointTemperature": [250.5],
                },
                factors={"inputDelayedDescriptorReplicationFactor": [3, 2, 0, 1]},
            ),
        },
        {
            "name": "three levels of delayed replication, the innermost 0 under a middle 1 (ECC-2153)",
            "bytes": encoded(
                [107000, 31001, 7004, 104000, 31001, 12101, 101000, 31001, 12103, 11001],
                {
                    "pressure": [100000, 85000],
                    "airTemperature": [280.1, 270.1],
                    "dewpointTemperature": [260.5],
                    "windDirection": [90],
                },
                factors={"inputDelayedDescriptorReplicationFactor": [2, 1, 0, 1, 1]},
            ),
        },
        {
            "name": "three subsets, with their own delayed factors, and 2 01 left in force at the end",
            "bytes": encoded(
                [101000, 31001, 12101, 7004, 201129, 12103],
                {
                    "airTemperature": [280.1, 280.2, 270.1],
                    "pressure": [100000, 85000, 70000],
                    "dewpointTemperature": [250.5, 251.5, 252.5],
                },
                subsets=3,
                factors={"inputDelayedDescriptorReplicationFactor": [2, 0, 1]},
            ),
        },
    ]
    divergences = [
        hand(
            "Table C note 10: a delayed factor read under 2 01 keeps its Table B width",
            [201130, 101000, 31001, 12101, 201000, 7004],
            # The factor 0 31 001 is 8 bits; 0 12 101 is 16 + 2.
            Bits().put(2, 8).put(28712, 18).put(28713, 18).put(8500, 14),
            [[[31001, 2], [12101, 287.12], [12101, 287.13], [7004, 85000]]],
        ),
        hand(
            "Table B note 127: one element read once and repeated; two, generalizing the note",
            [101000, 31011, 12101, 102000, 31012, 7004, 12103, 11001],
            Bits().put(3, 8).put(28712, 16).put(2, 16).put(8500, 14).put(27050, 16).put(90, 9),
            [
                [
                    [31011, 3],
                    [12101, 287.12],
                    [12101, 287.12],
                    [12101, 287.12],
                    [31012, 2],
                    [7004, 85000],
                    [12103, 270.5],
                    [7004, 85000],
                    [12103, 270.5],
                    [11001, 90],
                ]
            ],
        ),
        hand(
            "Table C, 2 06: it describes one descriptor, a code table element here",
            [206006, 2001, 12101],
            # 0 02 001 is 2 bits in Table B; 2 06 006 says 6.
            Bits().put(3, 6).put(28712, 16),
            [[[2001, 3], [12101, 287.12]]],
        ),
    ]
    return {
        "operators.bufr": operators,
        "replications.bufr": replications,
        "divergences.bufr": divergences,
    }


def hand(name: str, descriptors: list[int], data: Bits, expected: list) -> dict:
    return {"name": name, "bytes": message(descriptors, data), "expected": expected}


def oracle_for(path: Path, built: list[dict]) -> list[dict]:
    newer_tool = str(newer_bin() / "bufr_dump")
    out = []
    for count, case in enumerate(built, start=1):
        newer = dump(newer_tool, path, count)
        pinned = dump(PINNED_DUMP, path, count)
        entry: dict = {"name": case["name"]}
        if "expected" in case:
            entry["built_by"] = "hand"
            entry["values_from"] = "specification"
            entry["subsets"] = case["expected"]
        else:
            if isinstance(newer, str):
                raise SystemExit(f"{path.name} message {count}: eccodes {NEWER} can't decode its own: {newer}")
            entry["built_by"] = f"eccodes {NEWER}"
            entry["values_from"] = f"eccodes {NEWER}"
            entry["subsets"] = split_like(exact(path, count), newer)
        for version, printed in [(NEWER, newer), (PINNED, pinned)]:
            if not agrees(printed, entry["subsets"]):
                entry["eccodes_" + version.replace(".", "_") + "_jf"] = printed
        out.append(entry)
    return out


def write_values(path: Path, messages: list[dict]) -> None:
    lines = ["{", f' "messages": [']
    for i, m in enumerate(messages):
        sep = "," if i + 1 < len(messages) else ""
        lines.append("  " + json.dumps(m, ensure_ascii=True, separators=(",", ":")) + sep)
    lines += [" ]", "}"]
    (path.parent / f"{path.name}.values.json").write_text("\n".join(lines) + "\n", encoding="utf-8")


def real(name: str) -> None:
    """A real fixture's values from the eccodes 2.48.0 Python API, at full
    precision, which the pinned 2.34.1 `bufr_dump -jf` must agree with as
    far as it prints."""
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


def main() -> int:
    check_versions()
    for name in ["dwd_temp.bufr", "ecmwf_tc_tracks.bufr"]:
        real(name)
    for name, built in cases().items():
        path = FIXTURES / name
        path.write_bytes(b"".join(case["bytes"] for case in built))
        write_values(path, oracle_for(path, built))
        print(f"{name}: {len(built)} messages, {path.stat().st_size} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
