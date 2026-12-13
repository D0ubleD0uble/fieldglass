#!/usr/bin/env python3
"""Fetch the real ICON-D2 fixtures on GRIB2 grid template 3.101 (#1985).

ICON runs on a mesh of triangles, and a 3.101 message ("general unstructured
grid") carries no coordinates: it names its mesh by a 16-byte UUID, a grid
number and a reference number. DWD publishes the cell centers as two more
3.101 messages on the same grid, CLAT (0/191/1, geographical latitude) and
CLON (0/191/2, geographical longitude). This script fetches one D2 field and
its CLAT and CLON, unchanged, from DWD's open-data server:

    https://opendata.dwd.de/weather/nwp/v1/m/icon-d2/p/{T_2M,CLAT,CLON}/
        r/2026-12-12T00:00/s/PT000H00M.grib2

The bytes are DWD's, CC BY 4.0, "Source: Deutscher Wetterdienst" (owner
decision 4 on #419; provenance in
``crates/fieldglass-grib2/tests/fixtures/NOTICE.md``). Nothing is built or
trimmed: the point of the fixture is the producer's own encoding (CCSDS at
16 bits on a 542,040-cell grid).

**The URLs do not last.** DWD keeps about a day of runs on the server, so
these three stop answering around 2026-12-13. The pinned SHA-256 below is the
durable record: a re-run after that date fails with an HTTP 404 and the
committed files stay as they are. To move the fixture to a newer run, change
the run in the three URLs and the three digests together, then regenerate the eccodes snapshots
(``tools/regenerate-eccodes-snapshots.py --edition 2``).

Run from the repo root::

    python3 tools/build_grib2_icon_d2_fixtures.py
"""

from __future__ import annotations

import hashlib
import sys
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
FIXTURES = HERE / "crates" / "fieldglass-grib2" / "tests" / "fixtures"

# Each URL is written out in full, from literals only, so a static analyzer can
# see it is a fixed https:// address. Read with single-argument `urlopen` and
# written with `write_bytes`, which is what lets semgrep fold the constant.
T_2M_URL = (
    "https://opendata.dwd.de/weather/nwp/v1/m/icon-d2/p/T_2M/r/"
    "2026-12-12T00%3A00/s/PT000H00M.grib2"
)
CLAT_URL = (
    "https://opendata.dwd.de/weather/nwp/v1/m/icon-d2/p/CLAT/r/"
    "2026-12-12T00%3A00/s/PT000H00M.grib2"
)
CLON_URL = (
    "https://opendata.dwd.de/weather/nwp/v1/m/icon-d2/p/CLON/r/"
    "2026-12-12T00%3A00/s/PT000H00M.grib2"
)

#: (fixture name, SHA-256 of the bytes DWD served on 2026-12-12).
T_2M = ("icon_d2_t_2m.grib2", "ac07838cd389d19e0cbc518ea614cffa8444c719491ff818ed8fcbcb886362bf")
CLAT = ("icon_d2_clat.grib2", "a7e17bc1f8ca17b4900711ee1113e6a18acc36cf6e4e912d305731c3c7b5207c")
CLON = ("icon_d2_clon.grib2", "2768ea5003690f5105497a392ee4366b808ed8c5d7a0cb74c980cc995c79a86c")


def fetch_t_2m() -> bytes:
    with urllib.request.urlopen(T_2M_URL) as resp:
        return resp.read()


def fetch_clat() -> bytes:
    with urllib.request.urlopen(CLAT_URL) as resp:
        return resp.read()


def fetch_clon() -> bytes:
    with urllib.request.urlopen(CLON_URL) as resp:
        return resp.read()


def write_checked(name: str, digest: str, body: bytes) -> None:
    got = hashlib.sha256(body).hexdigest()
    if got != digest:
        raise SystemExit(f"{name}: SHA-256 {got} is not the pinned {digest}")
    (FIXTURES / name).write_bytes(body)
    print(f"wrote {name} ({len(body)} bytes, sha256 {got})")


def main() -> int:
    if not FIXTURES.is_dir():
        raise SystemExit("run from the repo root")
    write_checked(*T_2M, fetch_t_2m())
    write_checked(*CLAT, fetch_clat())
    write_checked(*CLON, fetch_clon())
    return 0


if __name__ == "__main__":
    sys.exit(main())
