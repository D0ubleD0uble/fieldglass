#!/usr/bin/env python3
"""Print the cftime oracle for CF time on each calendar (#1033).

`fieldglass_core::cf::time` counts a CF time (`<unit> since <reference>`) on
the calendar its `calendar` attribute names (CF 1.12 section 4.4.2), and the
extension's panel counts it the same way. This prints what cftime makes of a
table of awkward cases: the 1582 switch of the mixed calendar, year 0 and
negative years, the leap rule of each calendar, and 360_day's 30-day February.
The rows go into `crates/fieldglass-core/src/cf/time.rs` (`CFTIME_ORACLE`) and
`extension/src/test/suite/cf-calendars.test.ts`, which record the cftime
version printed on the first line.

cftime follows CF where the two agree. Where they do not, the tests follow CF
and say so: CF 1.12 section 4.4.2 allows no date before year 1 on `standard`
or `julian`, so a time that lands there is not dated, where cftime (with
`has_year_zero=False`) writes year -1. cftime refuses `none` and `utc`, and
Fieldglass shows those times as numbers too.

Run from the repo root (needs `cftime`):

    python3 tools/cf_calendar_oracle.py
"""

from __future__ import annotations

import warnings

import cftime  # type: ignore

CASES = [
    ("standard", "days since 1582-10-04", 0),
    ("standard", "days since 1582-10-04", 1),
    ("standard", "days since 1582-10-15", -1),
    ("standard", "hours since 1800-01-01", -15769752),
    ("standard", "days since 1500-02-28", 1),
    ("standard", "days since 1900-02-28", 1),
    ("standard", "days since 2000-02-28", 1),
    ("standard", "days since 1500-02-29", 0),
    ("standard", "days since 1700-02-29", 0),
    ("standard", "days since 2000-01-01", 360),
    ("standard", "days since 0001-01-01", -1),
    ("standard", "days since 0000-01-01", 0),
    ("standard", "days since 1582-10-10", 0),
    ("gregorian", "days since 1582-10-04 12:00", 0.5),
    ("proleptic_gregorian", "days since 0001-01-01", -1),
    ("proleptic_gregorian", "days since 0001-01-01", -367),
    ("proleptic_gregorian", "days since 1500-02-28", 1),
    ("proleptic_gregorian", "days since 1582-10-10", 0),
    ("proleptic_gregorian", "days since 0000-01-01", 59),
    ("julian", "days since 1900-02-28", 1),
    ("julian", "days since 2100-02-28", 1),
    ("julian", "days since 2000-01-01", 360),
    ("julian", "days since 1582-10-10", 0),
    ("julian", "days since 0001-01-01", -1),
    ("noleap", "days since 2000-01-01", 59),
    ("noleap", "days since 2000-01-01", 365),
    ("noleap", "days since 2000-01-01", 1460),
    ("365_day", "days since 2000-02-28", 1),
    ("noleap", "days since 0000-01-01", -1),
    ("noleap", "days since 2001-02-29", 0),
    ("all_leap", "days since 2001-01-01", 59),
    ("366_day", "days since 2001-01-01", 366),
    ("all_leap", "days since 1900-02-28", 1),
    ("all_leap", "days since 0000-01-01", -1),
    ("360_day", "days since 2000-01-01", 360),
    ("360_day", "days since 2000-01-01", 58),
    ("360_day", "days since 2000-01-01", 59),
    ("360_day", "days since 2000-01-01", 60),
    ("360_day", "days since 2000-02-30", 0),
    ("360_day", "days since 2000-02-31", 0),
    ("360_day", "days since 0000-01-01", -1),
    ("360_day", "minutes since 1870-01-01 00:00", 481140),
    ("360_day", "hours since 2000-01-30 18:00", 7.5),
    ("NoLeap", "days since 2000-01-01", 59),
    ("none", "days since 2000-01-01", 360),
    ("utc", "days since 2000-01-01", 360),
]


def main() -> None:
    warnings.simplefilter("ignore")
    print(f"cftime {cftime.__version__}")
    for calendar, units, value in CASES:
        try:
            # cftime reads calendar names in any case, as CF does.
            date = cftime.num2date(value, units, calendar=calendar.lower())
            out = date.isoformat()
        except ValueError as e:
            out = f"refused: {str(e)[:60]}"
        print(f'("{calendar}", "{units}", {value!r}) -> {out}')


if __name__ == "__main__":
    main()
