#!/usr/bin/env python3
"""Snapshot the WMO GRIB2 *code* tables as a JSON oracle for the table tests.

`tables_wmo.rs` is generated from WMO Code Tables 4.2, 4.4 and 4.5. The rest of
the GRIB2 code tables — discipline, production status, grid template, earth
shape, statistical process and friends — are hand-written in `tables.rs`,
because they are short and carry deliberately abbreviated labels. Hand-written
means unverified, and the parameter cross-check in #415 showed what unverified
costs: three entries naming the wrong quantity. Sweeping the code tables the
same way found six more, in Tables 1.3 and 4.10.

This snapshots those tables from the same pinned release the generator uses, so
`tests/wmo_code_tables.rs` can check every curated arm against them. Committed,
so the test suite needs no network.

Every row of every table lands somewhere. A row whose `CodeFlag` is one number
goes in `tables`; a row whose `CodeFlag` is a span (`192-254`, `18-191`) goes in
`ranges`, keyed by the span as WMO writes it; anything else is a hard error.
That is not tidiness. This script used to drop the span rows with a bare
`continue`, so the test could not tell "WMO reserves 18-191" from "WMO assigns
something across 18-191 that we never looked at" — the same structural
blindness #653 fixed one level down, moved up into the generator (#655). The
test asserts every span is unassigned, so the day WMO gives one a meaning it
fails here rather than being silently invisible.

A second block, `refused`, holds the ten tables whose reserved values the
decoder refuses (#1061, #2156): Code Tables 3.8, 3.11, 3.12, 3.25, 5.4, 5.5,
5.6, 5.7 and 5.25, and Flag Table 3.13. None has a lookup in `tables.rs`. The
decoder reads them, and calls a value one reserves damage in a message that
follows the edition this build knows (`Tables::KNOWN_VERSION` in
`code_table.rs`, the same edition as `WMO_TAG`).
`crates/fieldglass/tests/damaged_is_decode.rs` reads every value of each table
through the decoder and holds the class it gets to the one this block gives
it, so a reserved range WMO changes fails there. A flag table's rows name a
bit once per setting, so its entry for a bit joins the two meanings.

Regenerate:

    python3 tools/gen_wmo_code_table_snapshot.py
"""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

# Run from the repo root like the other generators, so the output path resolves;
# that puts this file's own directory outside the import path.
sys.path.insert(0, str(Path(__file__).resolve().parent))

# Reuse the generator's pinned tag and download so the two cannot drift apart.
from gen_wmo_grib2_tables import WMO_TAG, clean, fetch_csvs, rows  # noqa: E402

OUT = Path("crates/fieldglass-grib2/tests/fixtures/wmo_code_tables.ref.json")

# WMO table number -> the `tables.rs` function that carries it. The comment is
# what the test reports, so keep it the human name of the table.
TABLES = {
    "0.0": "lookup_discipline",
    "1.2": "lookup_reference_time_significance",
    "1.3": "lookup_production_status",
    "1.4": "lookup_data_type",
    "3.1": "lookup_grid_template",
    "3.2": "lookup_earth_shape",
    "4.3": "lookup_generating_process_type",
    "4.4": "lookup_time_range_unit",
    "4.5": "lookup_fixed_surface",
    "4.6": "lookup_ensemble_type",
    "4.7": "lookup_derived_forecast",
    "4.10": "lookup_statistical_process",
}

# The code and flag tables whose reserved values the decoder refuses, by the
# CSV each comes from. Kept apart from `TABLES`, which the lookup tests hold
# equal to their own list.
REFUSED = {
    "3.8": "GRIB2_CodeFlag_3_8_CodeTable_en.csv",
    "3.11": "GRIB2_CodeFlag_3_11_CodeTable_en.csv",
    "3.12": "GRIB2_CodeFlag_3_12_CodeTable_en.csv",
    "3.13": "GRIB2_CodeFlag_3_13_FlagTable_en.csv",
    "3.25": "GRIB2_CodeFlag_3_25_CodeTable_en.csv",
    "5.4": "GRIB2_CodeFlag_5_4_CodeTable_en.csv",
    "5.5": "GRIB2_CodeFlag_5_5_CodeTable_en.csv",
    "5.6": "GRIB2_CodeFlag_5_6_CodeTable_en.csv",
    "5.7": "GRIB2_CodeFlag_5_7_CodeTable_en.csv",
    "5.25": "GRIB2_CodeFlag_5_25_CodeTable_en.csv",
}


SPAN = re.compile(r"^\d+-\d+$")


def split_table(table: str, text: str, flag: bool) -> tuple[dict[str, str], dict[str, str]]:
    """One table's rows as (entries, spans), each keyed as WMO writes the code.

    A flag table names each bit once per setting (`Value` 0 and 1), so a bit's
    entry joins the two meanings as `0: ...; 1: ...`.
    """
    entries: dict[str, str] = {}
    ranges: dict[str, str] = {}
    for row in rows(text):
        code = clean(row.get("CodeFlag", ""))
        name = clean(row.get("MeaningParameterDescription_en", ""))
        # A row with no meaning would be dropped by whichever branch took
        # it, so refuse it here instead: an empty description is upstream
        # changing shape, not a row to skip.
        if not name:
            raise SystemExit(f"table {table}: row {code!r} has no description")
        if code.isdigit():
            if flag:
                value = clean(row.get("Value", ""))
                if value not in ("0", "1"):
                    raise SystemExit(f"flag table {table}: bit {code} has value {value!r}")
                setting = f"{value}: {name}"
                entries[code] = f"{entries[code]}; {setting}" if code in entries else setting
            else:
                entries[code] = name
        elif SPAN.match(code):
            ranges[code] = name
        else:
            raise SystemExit(
                f"table {table}: {code!r} is neither one code nor a span — "
                "teach this script the new shape rather than dropping the row"
            )
    return (
        dict(sorted(entries.items(), key=lambda kv: int(kv[0]))),
        dict(sorted(ranges.items(), key=lambda kv: int(kv[0].split("-")[0]))),
    )


def main() -> int:
    csvs = fetch_csvs()
    out: dict[str, dict[str, str]] = {}
    spans: dict[str, dict[str, str]] = {}
    for table, _fn in TABLES.items():
        major, minor = table.split(".")
        filename = f"GRIB2_CodeFlag_{major}_{minor}_CodeTable_en.csv"
        if filename not in csvs:
            raise SystemExit(f"{filename} not in the {WMO_TAG} release")
        out[table], spans[table] = split_table(table, csvs[filename], flag=False)

    refused: dict[str, dict[str, object]] = {}
    for table, filename in REFUSED.items():
        if filename not in csvs:
            raise SystemExit(f"{filename} not in the {WMO_TAG} release")
        flag = "_FlagTable_" in filename
        entries, ranges = split_table(table, csvs[filename], flag=flag)
        refused[table] = {
            "kind": "flag" if flag else "code",
            "entries": entries,
            "ranges": ranges,
        }

    snapshot = {
        "source": f"wmo-im/GRIB2 release {WMO_TAG}",
        "note": "WMO GRIB2 code tables, the oracle for the hand-written lookups "
        "in tables.rs (#415), and under `refused` for the tables whose reserved "
        "values the decoder refuses (#2156). Regenerate with "
        "tools/gen_wmo_code_table_snapshot.py.",
        "tables": out,
        "ranges": spans,
        "refused": refused,
    }
    OUT.write_text(json.dumps(snapshot, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    total = sum(len(v) for v in out.values())
    spanned = sum(len(v) for v in spans.values())
    print(f"wrote {OUT} — {total} entries and {spanned} span rows across "
          f"{len(out)} code tables from {WMO_TAG}", file=sys.stderr)
    for table in TABLES:
        print(f"  {table:>4}: {len(out[table])} code(s), {len(spans[table])} span(s)",
              file=sys.stderr)
    for table, block in refused.items():
        print(f"  {table:>4}: {len(block['entries'])} {block['kind']} entries, "
              f"{len(block['ranges'])} span(s), refused by the decoder", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
