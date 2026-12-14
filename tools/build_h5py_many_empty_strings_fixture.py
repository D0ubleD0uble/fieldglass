#!/usr/bin/env python3
"""Build ``h5py_many_empty_strings.h5``: a list of 100,000 empty strings (#1733).

A fixed-length string array of empty strings costs one byte an element in the
file, so a small file can state a list far longer than any page can show:
100,000 here, in about 100 KB. The metadata page shows a bounded number of a
list's strings and counts the rest, and the Node addon sends it only those.
This holds both to a real file.

The array is the root group's attribute ``empties`` (``S1``, so each element
is one zero byte), written with ``libver="latest"`` so HDF5 stores an
attribute this large in dense storage. ``pair`` is a two-element list beside
it, which the page shows whole.

Run from the repo root (needs ``h5py``), under a memory limit as every HDF5
fixture builder is:

    ( ulimit -v 8000000; python3 tools/build_h5py_many_empty_strings_fixture.py )
"""

from __future__ import annotations

from pathlib import Path

import h5py
import numpy as np

FIXTURE = Path("crates/fieldglass-netcdf/tests/fixtures/h5py_many_empty_strings.h5")
COUNT = 100_000


def main() -> None:
    with h5py.File(FIXTURE, "w", libver="latest") as f:
        f.attrs.create("empties", np.array([b""] * COUNT, dtype="S1"))
        f.attrs.create("pair", np.array([b"a", b"b"], dtype="S1"))
    with h5py.File(FIXTURE, "r") as f:
        empties = f.attrs["empties"]
        assert len(empties) == COUNT and all(e == b"" for e in empties)
        assert list(f.attrs["pair"]) == [b"a", b"b"]
    print(f"wrote {FIXTURE} ({FIXTURE.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
