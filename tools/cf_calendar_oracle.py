#!/usr/bin/env python3
"""Write the cftime oracle for CF time on each calendar (#1033).

`fieldglass_core::cf::time` counts a CF time (`<unit> since <reference>`) on
the calendar its `calendar` attribute names (CF 1.12 sections 4.4.1 and
4.4.2), and the extension's panel counts it the same way. This writes what
cftime makes of a set of cases to
`crates/fieldglass-core/tests/fixtures/cf_calendar_oracle.json`, which the
Rust tests (`cf/time.rs`) and the extension's tests (`cf-calendar.test.ts`)
both read. The file records the cftime version and the random seed.

The cases are hand-picked edges (the 1582 switch of the mixed calendar, year
0 and negative years, each calendar's leap rule, 360_day's 30-day February,
every zone form CF allows, the end of a day, fields out of range) and a few
hundred random cases over every counted calendar: references with and
without a time, a fraction of a second and a zone, and values before and
after them, in whole, fractional and large amounts of each unit.

Each case's `date` is what CF says, written as `YYYY-MM-DDTHH:MM:SS`, with
`.mmm` when off a whole second and a `-` before a negative year, or `null`
for no date. cftime gives it where it agrees with CF. Where it does not, the
case also has `cftime`, what cftime writes (or `refused`), and `why`, and the
tests follow CF. They are the known divergences:

- On `standard` and `julian`, negative years are invalid (CF 1.12 section
  4.4.2) and year 0 marks a climatology, a use CF deprecates, so it is not
  dated. cftime writes a time before year 1 with a negative year, and reads a
  negative reference year on `standard`.
- CF's zone offsets come in four forms, each optionally signed: `-6`, `5:30`,
  `0530` and `530` (CF 1.12 section 4.4.1). cftime ignores `-6`, `+5:30` and
  `530`, and reads `+530` as 530 hours. Such a case's `date` is cftime's for
  the same offset written `+05:30`.
- A zone whose minute is 60 or more is refused, and so are unsigned digits
  after a date with no time, which CF gives no reading; cftime ignores both.
- A zone offset past 14:00 is refused, as UDUNITS-2's `check_tz_range`
  refuses it, where cftime reads it as given (`+99` as 99 hours) or, with no
  sign, ignores it.

Where CF is silent, UDUNITS-2 decides, and cftime agrees on the hour: an
hour is 0 to 23 (`ut_check_clock`), so `24:00:00` is refused by both.

Calendars not counted (`none`, `utc`, `tai`, a file's own) have no dates.

Run from the repo root (needs `cftime`; the pre-commit venv has it):

    python3 tools/cf_calendar_oracle.py
"""

from __future__ import annotations

import json
import random
import re
import warnings
from pathlib import Path

import cftime  # type: ignore

OUT = Path("crates/fieldglass-core/tests/fixtures/cf_calendar_oracle.json")
SEED = 1033
PER_CALENDAR = 40

COUNTED = ["standard", "gregorian", "proleptic_gregorian", "julian", "noleap",
           "365_day", "all_leap", "366_day", "360_day"]
NO_YEAR_ZERO = {"standard", "gregorian", "julian"}

WHY_YEAR = ("negative years are invalid on standard and julian, and year 0 "
            "marks a deprecated climatology, so it is not dated (CF 1.12 4.4.2)")
WHY_ZONE = "cftime misreads this form of a CF zone offset (CF 1.12 4.4.1)"
WHY_TZ = ("a zone offset past 14:00 is refused, as UDUNITS-2's check_tz_range "
          "refuses it; cftime reads it as given or ignores it")
WHY_MINUTE = "a zone's minute of 60 is out of range, and is refused; cftime ignores the zone"
WHY_NO_TIME = ("CF writes a zone offset after a time; with neither a time nor a sign "
               "these digits are no zone, and are refused; cftime ignores them")
WHY_RANGE = ("past year 9999 there is no four-digit year: Fieldglass dates only "
             "-9999 to 9999, an implementation limit, not a CF rule")
WHY_COUNTED = "a calendar Fieldglass does not count"

# (calendar, units, value, cftime-readable units for CF's reading or None,
# why it differs). The fourth field names the same reference in a spelling
# cftime reads as CF does, where the units' own spelling is one it misreads,
# or is "refused" where CF gives the units no reading and cftime does.
HAND = [
    # The mixed calendar's switch: 1582-10-04 is followed by 10-15.
    ("standard", "days since 1582-10-04", 0, None, None),
    ("standard", "days since 1582-10-04", 1, None, None),
    ("standard", "days since 1582-10-15", -1, None, None),
    ("gregorian", "days since 1582-10-04 12:00", 0.5, None, None),
    # NCEP/NCAR's long-term means: time 0 means 0001-01-01 (#1574).
    ("standard", "hours since 1800-01-01", -15769752, None, None),
    ("standard", "hours since 1-1-1 00:00:0.0", 17067072, None, None),
    # Julian leap years before the switch, Gregorian after it.
    ("standard", "days since 1500-02-28", 1, None, None),
    ("standard", "days since 1900-02-28", 1, None, None),
    ("standard", "days since 2000-02-28", 1, None, None),
    ("standard", "days since 1500-02-29", 0, None, None),
    ("standard", "days since 1700-02-29", 0, None, None),
    ("standard", "days since 2000-01-01", 360, None, None),
    # Before year 1 on the calendars with no year 0.
    ("standard", "days since 0001-01-01", -1, None, WHY_YEAR),
    ("julian", "days since 0001-01-01", -1, None, WHY_YEAR),
    ("standard", "days since 0000-01-01", 0, None, None),
    ("julian", "days since 0000-01-01", 0, None, None),
    ("standard", "days since -100-01-01", 0, None, WHY_YEAR),
    ("julian", "days since -100-01-01", 0, None, WHY_YEAR),
    ("standard", "days since 1582-10-10", 0, None, None),
    # Year 0 and negative years where the calendar has them.
    ("proleptic_gregorian", "days since 0001-01-01", -1, None, None),
    ("proleptic_gregorian", "days since 0001-01-01", -367, None, None),
    ("proleptic_gregorian", "days since 0000-01-01", 59, None, None),
    ("proleptic_gregorian", "days since -100-01-01", 400, None, None),
    ("proleptic_gregorian", "days since -0001-03-01", -1, None, None),
    ("proleptic_gregorian", "days since 1500-02-28", 1, None, None),
    ("proleptic_gregorian", "days since 1582-10-10", 0, None, None),
    ("noleap", "days since 0000-01-01", -1, None, None),
    ("noleap", "days since -1-12-31", 1, None, None),
    ("all_leap", "days since 0000-01-01", -1, None, None),
    ("360_day", "days since 0000-01-01", -1, None, None),
    ("360_day", "days since -0001-01-01", 360, None, None),
    # Each calendar's leap rule.
    ("julian", "days since 1900-02-28", 1, None, None),
    ("julian", "days since 2100-02-28", 1, None, None),
    ("julian", "days since 2000-01-01", 360, None, None),
    ("julian", "days since 1582-10-10", 0, None, None),
    ("noleap", "days since 2000-01-01", 59, None, None),
    ("noleap", "days since 2000-01-01", 365, None, None),
    ("noleap", "days since 2000-01-01", 1460, None, None),
    ("365_day", "days since 2000-02-28", 1, None, None),
    ("noleap", "days since 2001-02-29", 0, None, None),
    ("all_leap", "days since 2001-01-01", 59, None, None),
    ("366_day", "days since 2001-01-01", 366, None, None),
    ("all_leap", "days since 1900-02-28", 1, None, None),
    # The acceptance case of #1033, and 360_day's February.
    ("360_day", "days since 2000-01-01", 360, None, None),
    ("360_day", "days since 2000-01-01", 58, None, None),
    ("360_day", "days since 2000-01-01", 59, None, None),
    ("360_day", "days since 2000-01-01", 60, None, None),
    ("360_day", "days since 2000-02-30", 0, None, None),
    ("360_day", "days since 2000-02-31", 0, None, None),
    # ERSST v5's units, at its December 1870.
    ("360_day", "minutes since 1870-01-01 00:00", 481140, None, None),
    ("360_day", "hours since 2000-01-30 18:00", 7.5, None, None),
    ("NoLeap", "days since 2000-01-01", 59, None, None),
    # Every zone form, CF 1.12 4.4.1's own example first.
    ("standard", "seconds since 1992-10-8 15:15:42.5 -6:00", 0,
     "seconds since 1992-10-8 15:15:42.5 -06:00", WHY_ZONE),
    ("standard", "hours since 2000-01-01 00:00 -6", 0, "hours since 2000-01-01 00:00 -06:00", WHY_ZONE),
    ("standard", "hours since 2000-01-01 00:00 -06", 0, None, None),
    ("standard", "hours since 2000-01-01 00:00 +5:30", 0, "hours since 2000-01-01 00:00 +05:30", WHY_ZONE),
    ("standard", "hours since 2000-01-01 00:00 5:30", 0, "hours since 2000-01-01 00:00 +05:30", WHY_ZONE),
    ("standard", "hours since 2000-01-01 00:00 530", 0, "hours since 2000-01-01 00:00 +05:30", WHY_ZONE),
    ("standard", "hours since 2000-01-01 00:00 +530", 0, "hours since 2000-01-01 00:00 +05:30", WHY_ZONE),
    ("standard", "hours since 2000-01-01 00:00 -0530", 0, None, None),
    ("standard", "hours since 2000-01-01 00:00 +05:30", 0, None, None),
    ("noleap", "hours since 2000-03-01 00:00 +11", 0, None, None),
    ("360_day", "hours since 2000-03-01 00:00 -9:45", 0, "hours since 2000-03-01 00:00 -09:45", WHY_ZONE),
    ("standard", "hours since 2000-01-01T00:00:00Z", 1, None, None),
    ("standard", "hours since 2000-01-01 00:00:00 UTC", 1, None, None),
    # An offset is at most 14:00 either way (UDUNITS-2's check_tz_range).
    ("standard", "hours since 2000-01-01 +15", 0, "refused", WHY_TZ),
    ("standard", "hours since 2000-01-01 00:00 +99", 0, "refused", WHY_TZ),
    ("standard", "hours since 2000-01-01 00:00 +14:00", 0, None, None),
    ("standard", "hours since 2000-01-01 00:00 -14:00", 0, None, None),
    ("standard", "hours since 2000-01-01 00:00 +14:01", 0, "refused", WHY_TZ),
    ("standard", "hours since 2000-01-01 00:00 45", 0, "refused", WHY_TZ),
    ("standard", "hours since 2000-01-01 -0530", 0, None, None),
    ("standard", "hours since 2000-01-01 0530", 0, "refused", WHY_NO_TIME),
    ("standard", "hours since 2000-01-01 5", 0, "refused", WHY_NO_TIME),
    ("standard", "hours since 2000-01-01 00:00 +5:60", 0, "refused", WHY_MINUTE),
    # The end of a day, and fields out of range, which do not roll over.
    # An hour is 0 to 23 (UDUNITS-2's ut_check_clock); cftime refuses 24 too.
    ("standard", "hours since 2000-01-01 24:00:00", 0, None, None),
    ("360_day", "hours since 2000-02-30 24:00", 1, None, None),
    ("standard", "hours since 2000-01-01 24:30", 0, None, None),
    ("standard", "hours since 2000-01-01 23:59:60", 0, None, None),
    ("standard", "hours since 2000-01-01 23:60", 0, None, None),
    ("standard", "days since 2000-13-01", 0, None, None),
    ("standard", "days since 9999-12-31", 1, None, WHY_RANGE),
    # Calendars not counted.
    ("none", "days since 2000-01-01", 360, None, WHY_COUNTED),
    ("utc", "days since 2000-01-01", 360, None, WHY_COUNTED),
]

UNITS = {"seconds": 1, "minutes": 60, "hours": 3600, "days": 86400}


def fmt(d) -> str | None:
    """A cftime date as Fieldglass writes one, `None` on a millisecond
    rounding to a whole second, which the two may round apart."""
    ms = int(round(d.microsecond / 1000.0))
    if ms == 1000:
        return None
    sign = "-" if d.year < 0 else ""
    s = "%s%04d-%02d-%02dT%02d:%02d:%02d" % (
        sign, abs(d.year), d.month, d.day, d.hour, d.minute, d.second)
    return s + (".%03d" % ms if ms else "")


def cftime_date(calendar: str, units: str, value: float):
    """cftime's date, `"refused"`, or `None` on a rounding to skip."""
    try:
        d = cftime.num2date(value, units, calendar=calendar.lower(),
                            only_use_cftime_datetimes=True)
    except Exception:  # noqa: BLE001 - any refusal is a refusal
        return "refused"
    out = fmt(d)
    if out is None:
        return None
    return out


def year_of(date: str) -> int:
    """The year of a date as `fmt` writes it."""
    return int(re.match(r"-?\d+", date).group(0))


def case(calendar, units, value, readable=None, why=None):
    """One case: CF's date, and cftime's where it differs. `readable` is the
    same units in a spelling cftime reads as CF does, and `why` the reason
    the units' own spelling needs it; the other reasons are found here."""
    counted = calendar.lower() in COUNTED
    raw = cftime_date(calendar, units, value)
    if readable == "refused" or not counted:
        cf = "refused"
    else:
        cf = cftime_date(calendar, readable or units, value)
    if raw is None or cf is None:
        return None
    if not counted:
        why = WHY_COUNTED
    reference = re.search(r"since\s+([+-]?\d+)-", units)
    no_zero = calendar.lower() in NO_YEAR_ZERO
    if cf != "refused" and no_zero and (year_of(cf) < 1 or (reference and int(reference.group(1)) < 1)):
        cf, why = "refused", WHY_YEAR
    if cf != "refused" and not -9999 <= year_of(cf) <= 9999:
        cf, why = "refused", WHY_RANGE
    row = {"calendar": calendar, "units": units, "value": value,
           "date": None if cf == "refused" else cf}
    if raw != cf:
        assert why, f"cftime differs with no reason: {row} {raw}"
        row["cftime"], row["why"] = raw, why
    return row


def random_cases(rng: random.Random):
    out = []
    for calendar in COUNTED:
        n = 0
        while n < PER_CALENDAR:
            if calendar in NO_YEAR_ZERO:
                year = rng.choice([rng.randint(1, 2100), rng.randint(1500, 1700), rng.randint(1, 50)])
            else:
                year = rng.choice([rng.randint(1, 2100), rng.randint(-2000, 0), rng.randint(-50, 50)])
            month = rng.randint(1, 12)
            day = rng.randint(1, 30 if calendar == "360_day" else 28)
            if rng.random() < 0.3:
                date = "%d-%d-%d" % (year, month, day)
            else:
                date = "%s%04d-%02d-%02d" % ("-" if year < 0 else "", abs(year), month, day)
            hh, mm, ss = rng.randint(0, 23), rng.randint(0, 59), rng.randint(0, 59)
            readable, why = None, None
            k = rng.randrange(6)
            if k == 0:
                ref = date
            elif k == 1:
                ref = "%s %02d:%02d" % (date, hh, mm)
            elif k == 2:
                ref = "%sT%02d:%02d:%02d" % (date, hh, mm, ss)
            elif k == 3:
                ref = "%s %02d:%02d:%02d.5" % (date, hh, mm, ss)
            else:
                # A zone, written as cftime reads it, and as one of CF's
                # spellings of the same offset.
                sign = rng.choice("+-")
                zh, zm = rng.randint(0, 12), rng.choice([0, 0, 30, 45])
                base = "%s %02d:%02d:%02d" % (date, hh, mm, ss)
                spellings = ["%s%02d%02d" % (sign, zh, zm), "%s%d:%02d" % (sign, zh, zm),
                             "%s%02d:%02d" % (sign, zh, zm)]
                if zh < 10:
                    spellings.append("%s%d%02d" % (sign, zh, zm))
                if zm == 0:
                    spellings += ["%s%d" % (sign, zh), "%s%02d" % (sign, zh)]
                if sign == "+":
                    spellings += [z[1:] for z in spellings]
                ref = "%s %s" % (base, rng.choice(spellings))
                readable = "%s %s%02d:%02d" % (base, sign, zh, zm)
                why = WHY_ZONE
            unit = rng.choice(list(UNITS))
            span = rng.choice([10, 400, 40000, 1500000])
            v = rng.uniform(-span, span) * 86400 / UNITS[unit]
            v = rng.choice([float(round(v)), round(v, 3), round(v * 8) / 8])
            row = case(calendar, "%s since %s" % (unit, ref), v,
                       readable and "%s since %s" % (unit, readable), why)
            if row is None or (row["date"] is None and "cftime" not in row):
                continue  # a rounding to skip, or a refusal both agree on
            out.append(row)
            n += 1
    return out


def main() -> None:
    warnings.simplefilter("ignore")
    rows = [r for r in (case(*h) for h in HAND) if r]
    rows += random_cases(random.Random(SEED))
    doc = {
        "generator": "tools/cf_calendar_oracle.py",
        "cftime": cftime.__version__,
        "seed": SEED,
        "cases": rows,
    }
    OUT.write_text(json.dumps(doc, indent=1) + "\n", encoding="utf-8")
    diverging = sum(1 for r in rows if "why" in r)
    print(f"cftime {cftime.__version__}: {len(rows)} cases, {diverging} where CF differs, to {OUT}")


if __name__ == "__main__":
    main()
