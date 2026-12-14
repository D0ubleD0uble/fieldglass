#!/usr/bin/env python3
"""Generate the local BUFR tables `fieldglass-bufr` ships (#2054).

A center may define its own Table B elements and Table D sequences in the
part of each table WMO reserves for local use (class 48 to 63, or entry 192
to 255). A message that uses them names the center, sub-center and local
table version in section 1, and can only be read with that center's table.
This script generates the local tables of the centers in `CENTRES` from
eccodes' definitions, the same pinned archive `tools/gen_wmo_bufr_tables.py`
reads (`ECCODES_TAG`, by commit and by SHA-256).

**How eccodes keys them.** `definitions/bufr/section.3.def` names the
directory `bufr/tables/<master table>/local/<local table version>/<centre>/
<sub-centre>`, except under master table version 19, where it is
`<19>-<local table version>` (eccodes' note on SUP-2302: EUMETSAT reused
codes between 19-1 and 25-1). eccodes reads the master tables first and then
the local directory's `element.table` and `sequence.def`, and a local entry
replaces a master one with the same code (`BufrElementsTable.cc` and
`action/HashArray.cc`). A directory that doesn't exist gives no local table.
So the key here is the same: master table 0, local table version (with the
version-19 case), center and sub-center, exactly; no fallback to sub-center 0.

Many sub-center directories are symbolic links to sub-center 0's, and some
local table versions are copies of others. Each distinct table is written
once, and the key list points at it.

Files in a sub-center directory's own subdirectories (ECMWF has `0/2` and
`0/6`) are not on any path eccodes builds, so they are not read.

Writes two files:

  * `crates/fieldglass-bufr/src/tables/tables_local.rs`: each distinct table
    and the keys that name it.
  * `crates/fieldglass-bufr/tests/fixtures/eccodes_local_tables.ref.json`:
    the source files themselves, as text, and the keys eccodes builds to
    them. `tests/local_tables.rs` parses these with its own reader and checks
    every key's lookup against the compiled tables, so a hand edit to the
    Rust file, or a generator that no longer reads its source, fails a test.

Regenerate:

    python3 tools/gen_bufr_local_tables.py [--cache DIR] [--check]

`--cache` is the same download cache `gen_wmo_bufr_tables.py` takes. `--check`
writes nothing and fails when either file would change.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

from gen_wmo_bufr_tables import (
    ECCODES_COMMIT,
    ECCODES_SHA256,
    ECCODES_TAG,
    ECCODES_URL,
    KIND_RS,
    ElementDef,
    fetch,
    members,
    parse_eccodes_b,
    parse_eccodes_d,
    rs,
)

# The originating centers whose local tables ship (owner decision on #1995,
# 2026-12-13): DWD and ECMWF. NCEP's local tables travel inside its files as
# category 11 messages, which the reader applies; eccodes has none for NCEP.
CENTRES = {78: "DWD", 98: "ECMWF"}

LOCAL = "definitions/bufr/tables/0/local"
TABLES_OUT = Path("crates/fieldglass-bufr/src/tables/tables_local.rs")
ORACLE_OUT = Path("crates/fieldglass-bufr/tests/fixtures/eccodes_local_tables.ref.json")
FILES = ("element.table", "sequence.def")


def version_key(directory: str) -> tuple[int | None, int]:
    """The (master table version, local table version) a version directory
    holds: `8` is (None, 8), any master version but 19; `19-1` is (19, 1)."""
    if re.fullmatch(r"\d+", directory):
        version = int(directory)
        master = None
    else:
        match = re.fullmatch(r"19-(\d+)", directory)
        if not match:
            raise SystemExit(f"local table directory {directory!r} is neither N nor 19-N")
        version = int(match.group(1))
        master = 19
    if not 0 <= version <= 255:
        raise SystemExit(f"local table version {version} in {directory!r} doesn't fit section 1's octet")
    return master, version


def resolve(path: str, links: dict[str, str]) -> str:
    """`path` with every symbolic link along it followed, within the archive."""
    parts = path.split("/")
    for _ in range(64):
        for i in range(1, len(parts) + 1):
            prefix = "/".join(parts[:i])
            if prefix in links:
                target = links[prefix]
                if target.startswith("/"):
                    raise SystemExit(f"{prefix} links outside the archive: {target}")
                base = parts[: i - 1]
                for step in target.split("/"):
                    if step == "..":
                        base.pop()
                    elif step not in ("", "."):
                        base.append(step)
                parts = base + parts[i:]
                break
        else:
            return "/".join(parts)
    raise SystemExit(f"{path} links in a loop")


def load(cache: Path | None) -> tuple[list[tuple[int | None, int, int, int, str]], dict[str, dict[str, str]]]:
    """The keys eccodes builds to a local table of a center in `CENTRES`,
    as (master 19 or None, local table version, center, sub-center, the
    directory they resolve to), and each such directory's files as text."""
    payload = fetch(ECCODES_URL.format(commit=ECCODES_COMMIT), ECCODES_SHA256, cache)
    files, links = members(payload, re.compile(re.escape(LOCAL) + r"/.*"))
    candidates: set[str] = set()
    for path in [*files, *links]:
        rest = path[len(LOCAL) + 1 :].split("/")
        if len(rest) >= 3 and rest[1].isdigit() and int(rest[1]) in CENTRES:
            candidates.add("/".join(rest[:3]))
    keys = []
    directories: dict[str, dict[str, str]] = {}
    for candidate in sorted(candidates):
        version_dir, centre, sub_centre = candidate.split("/")
        if not sub_centre.isdigit():
            raise SystemExit(f"sub-center directory {candidate!r} is not a number")
        master, version = version_key(version_dir)
        real = resolve(f"{LOCAL}/{candidate}", links)
        if not real.startswith(LOCAL + "/"):
            raise SystemExit(f"{candidate} links out of the local tables: {real}")
        texts = {name: files[f"{real}/{name}"].decode("utf-8") for name in FILES if f"{real}/{name}" in files}
        if not texts:
            # Neither file: eccodes finds no local table here.
            continue
        directory = real[len(LOCAL) + 1 :]
        directories[directory] = texts
        keys.append((master, version, int(centre), int(sub_centre), directory))
    if not keys:
        raise SystemExit(f"no local tables for {sorted(CENTRES)} in eccodes {ECCODES_TAG}")
    return keys, directories


def parse_b(text: str) -> dict[int, ElementDef]:
    """A local `element.table`. Its rows have the eight BUFR columns and
    sometimes not the three CREX ones the master tables add, which eccodes
    doesn't read for BUFR; `parse_eccodes_b` takes the master's eleven."""
    rows = []
    for line in text.splitlines():
        if not line.strip() or line.startswith("#"):
            rows.append(line)
            continue
        cells = line.split("|")
        if len(cells) == 8:
            cells += ["", "", ""]
        rows.append("|".join(cells))
    return parse_eccodes_b("\n".join(rows))


def parse(texts: dict[str, str]) -> tuple[dict[int, ElementDef], dict[int, tuple[int, ...]]]:
    elements = parse_b(texts.get("element.table", ""))
    sequences = parse_eccodes_d(texts.get("sequence.def", ""))
    for descriptor, element in elements.items():
        if not (-128 <= element.scale <= 127 and -(2**31) <= element.reference < 2**31 and 0 < element.width < 2**16):
            raise SystemExit(f"local element {descriptor:06d} doesn't fit the Rust row: {element}")
    for sequence, items in sequences.items():
        if not items:
            raise SystemExit(f"local sequence {sequence:06d} has no members")
    return elements, sequences


def render(keys: list, tables: list[tuple[dict, dict]], index: dict[str, int]) -> str:
    out = [
        f"""//! Local BUFR Tables B and D of {", ".join(f"{n} (center {c})" for c, n in sorted(CENTRES.items()))},
//! generated from eccodes' definitions.
//!
//! Do not edit: regenerate with `python3 tools/gen_bufr_local_tables.py`.
//!
//! Source: eccodes {ECCODES_TAG} (Apache-2.0), `{LOCAL}`.
//! {len(tables)} distinct tables under {len(keys)} keys.

use super::ValueKind::*;
use super::{{Descriptor, Element, LocalTable, d, le, local}};
"""
    ]
    for i, (elements, sequences) in enumerate(tables):
        rows = [
            f"    le({code}, {KIND_RS[e.kind]}, {e.scale}, {e.reference}, {e.width}, {rs(e.name)}, {rs(e.unit)}),"
            for code, e in sorted(elements.items())
        ]
        seqs = [
            f"    ({code}, &[" + ", ".join(f"d({m})" for m in members_) + "]),"
            for code, members_ in sorted(sequences.items())
        ]
        out.append(
            f"""
#[rustfmt::skip]
const ELEMENTS_{i}: &[Element] = &[
{chr(10).join(rows)}
];

#[rustfmt::skip]
const SEQUENCES_{i}: &[(u32, &[Descriptor])] = &[
{chr(10).join(seqs)}
];
"""
        )
    out.append(
        """
/// Each distinct table, in the order the keys name them.
#[rustfmt::skip]
pub(super) static TABLES: &[LocalTable] = &[
"""
        + "\n".join(f"    local(ELEMENTS_{i}, SEQUENCES_{i})," for i in range(len(tables)))
        + """
];

/// Every key eccodes builds to one of the tables, as (master table version
/// 19 or `None` for every other version, local table version, center,
/// sub-center, index into `TABLES`), sorted.
#[rustfmt::skip]
pub(super) static KEYS: &[(Option<u8>, u8, u16, u16, usize)] = &[
"""
        + "\n".join(
            f"    ({'Some(19)' if m == 19 else 'None'}, {v}, {c}, {s}, {index[directory]}),"
            for m, v, c, s, directory in sorted(keys, key=lambda k: (k[0] is not None, k[0] or 0, k[1], k[2], k[3]))
        )
        + "\n];\n"
    )
    return "".join(out)


def oracle(keys: list, directories: dict[str, dict[str, str]]) -> str:
    value = {
        "eccodes": {"tag": ECCODES_TAG, "commit": ECCODES_COMMIT, "sha256": ECCODES_SHA256},
        "centres": sorted(CENTRES),
        "keys": [
            {"master": m, "local": v, "centre": c, "sub_centre": s, "directory": directory}
            for m, v, c, s, directory in sorted(keys, key=lambda k: (k[0] is not None, k[0] or 0, k[1], k[2], k[3]))
        ],
        "directories": {name: directories[name] for name in sorted(directories)},
    }
    return json.dumps(value, ensure_ascii=False, indent=1) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--cache", type=Path, help="keep the download in this directory")
    parser.add_argument("--check", action="store_true", help="write nothing; fail if a file would change")
    args = parser.parse_args()
    if args.cache:
        args.cache.mkdir(parents=True, exist_ok=True)

    keys, directories = load(args.cache)
    # One table per distinct content, numbered in key order.
    tables: list[tuple[dict, dict]] = []
    by_content: dict[str, int] = {}
    index: dict[str, int] = {}
    for *_, directory in sorted(keys, key=lambda k: (k[0] is not None, k[0] or 0, k[1], k[2], k[3])):
        if directory in index:
            continue
        parsed = parse(directories[directory])
        content = hashlib.sha256(repr((sorted(parsed[0].items()), sorted(parsed[1].items()))).encode()).hexdigest()
        if content not in by_content:
            by_content[content] = len(tables)
            tables.append(parsed)
        index[directory] = by_content[content]

    outputs = {TABLES_OUT: render(keys, tables, index), ORACLE_OUT: oracle(keys, directories)}
    stale = [path for path, text in outputs.items() if not path.is_file() or path.read_text(encoding="utf-8") != text]
    if args.check:
        if stale:
            raise SystemExit(f"out of date, regenerate: {', '.join(map(str, stale))}")
        print("up to date")
        return 0
    # Explicit UTF-8: the files must be byte for byte the same on any machine.
    for path, text in outputs.items():
        path.write_text(text, encoding="utf-8")
    print(f"{len(tables)} distinct local tables under {len(keys)} keys, centers {sorted(CENTRES)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
