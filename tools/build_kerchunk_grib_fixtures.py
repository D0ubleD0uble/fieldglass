#!/usr/bin/env python3
"""Build kerchunk reference documents over committed GRIB fixtures (#2065).

kerchunk's `scan_grib` maps each GRIB message onto a Zarr v2 group: the
message's field is an array of shape `(Ny, Nx)` whose one chunk is the whole
message, `[url, offset, length]`, decoded by kerchunk's `grib` codec
(`kerchunk.codecs.GRIBCodec`, numcodecs id `grib`, options `var` and
`dtype`). This runs kerchunk itself over messages the repository already
holds, so the documents are kerchunk's own output, not a reconstruction.

For each document it also writes the values kerchunk decodes from it: the
reference opened through zarr-python with kerchunk's codec registered, which
is eccodes underneath. The Rust test reads both and checks that Fieldglass
decodes the same numbers through the same reference.

Each document's template `u` is the fixture's file name, so a test names the
object it inserts by that name.

**GRIB1.** `scan_grib` is documented as GRIB2 only, and its message splitter
reads the length from octets 13 to 16, where GRIB2 keeps the low half of its
8-byte length. A GRIB1 message keeps its 3-byte length in octets 5 to 7, so
kerchunk 0.2.10 writes a length that has nothing to do with the message
(1442774912 for `ecmwf_lfpw_msg0.grib1`). The codec itself decodes either
edition. The GRIB1 document here is kerchunk's output with that one length set
to the message's own, and the builder says so on stdout and in `NOTICE.md`.

Usage:  python3 tools/build_kerchunk_grib_fixtures.py
Needs:  kerchunk 0.2.10, cfgrib, eccodes (PyPI wheel), zarr 3, fsspec, in the
        pre-commit venv (`python3 -m pip install kerchunk cfgrib eccodes`).
"""

from __future__ import annotations

import json
import os
import pathlib
import sys

import fsspec
import kerchunk
import numpy as np
import zarr
from kerchunk.grib2 import scan_grib

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "crates/fieldglass/tests/fixtures/kerchunk_grib"

# (source fixture, edition). Each holds one message.
SOURCES = [
    # A plain regular lat/lon field: the coordinates are written inline.
    ("crates/fieldglass-grib2/tests/fixtures/regular_latlon_surface.grib2", 2),
    # A §6 bitmap that masks points: kerchunk's codec writes NaN there.
    ("crates/fieldglass-grib2/tests/fixtures/spd2_bitmap_leading_masked.grib2", 2),
    # A Lambert grid: its 2-D latitude and longitude are written as references
    # into the same message, decoded with `var` "latitude" and "longitude".
    ("crates/fieldglass-grib2/tests/fixtures/alternate_row_lambert.grib2", 2),
    # A field stored column by column (§3 Flag Table 3.4 bit 3).
    ("crates/fieldglass-grib2/tests/fixtures/j_consecutive_latlon.grib2", 2),
    # GRIB1 (ECMWF second-order packing), with kerchunk's length repaired (see
    # the module docstring).
    ("crates/fieldglass-grib1/tests/fixtures/ecmwf_lfpw_msg0.grib1", 1),
]

EXPECTED_KERCHUNK = "0.2.10"

# The most values a field records in full.
SAMPLE_ALL = 1000


def grib1_length(data: bytes) -> int:
    return int.from_bytes(data[4:7], "big")


def decode_through_kerchunk(refs: dict) -> dict:
    """Every array the reference decodes through the `grib` codec, as kerchunk
    reads it: zarr-python over fsspec's reference filesystem. The template is
    a bare file name, read from the current folder."""
    fs = fsspec.filesystem("reference", fo=refs, remote_protocol="file")
    store = zarr.storage.FsspecStore(fs, read_only=True, path="")
    group = zarr.open_group(store, mode="r", zarr_format=2)
    out = {}
    for name, array in group.arrays():
        filters = array.metadata.filters or ()
        if not any(getattr(f, "codec_id", None) == "grib" for f in filters):
            continue
        values = np.asarray(array[...], dtype=np.float64).ravel()
        # Every value of a small field; a stride through a large one, so the
        # committed oracle stays small. NaN, the codec's missing, is null.
        step = 1 if values.size <= SAMPLE_ALL else values.size // SAMPLE_ALL + 1
        out[name] = {
            "count": int(values.size),
            "missing": int(np.isnan(values).sum()),
            "step": step,
            "values": [None if np.isnan(v) else float(v) for v in values[::step]],
        }
    return out


def main() -> int:
    if kerchunk.__version__ != EXPECTED_KERCHUNK:
        print(
            f"kerchunk {kerchunk.__version__} is not the {EXPECTED_KERCHUNK} the "
            "committed documents were built with; NOTICE.md names the version",
            file=sys.stderr,
        )
        return 1
    OUT.mkdir(parents=True, exist_ok=True)
    for source, edition in SOURCES:
        path = ROOT / source
        data = path.read_bytes()
        # The template is the file name, so scan from the fixture's folder.
        os.chdir(path.parent)
        found = scan_grib(path.name)
        if len(found) != 1:
            print(f"{path.name}: scan_grib found {len(found)} messages, not 1", file=sys.stderr)
            return 1
        refs = found[0]
        if edition == 1:
            length = grib1_length(data)
            for key, value in refs["refs"].items():
                if isinstance(value, list) and len(value) == 3:
                    if value[2] != length:
                        print(
                            f"{path.name}: {key}: kerchunk wrote length {value[2]}; "
                            f"the GRIB1 message is {length} bytes, written instead"
                        )
                    value[2] = length
        # Every ranged reference is the one whole message.
        for key, value in refs["refs"].items():
            if isinstance(value, list):
                assert value == ["{{u}}", 0, len(data)], (key, value)
        decoded = decode_through_kerchunk(refs)
        if not decoded:
            print(f"{path.name}: no array decodes through the grib codec", file=sys.stderr)
            return 1
        stem = path.name
        (OUT / f"{stem}.kerchunk.json").write_text(
            json.dumps(refs, indent=1, sort_keys=True) + "\n", encoding="utf-8"
        )
        (OUT / f"{stem}.kerchunk.values.json").write_text(
            json.dumps(
                {
                    "kerchunk": kerchunk.__version__,
                    "zarr": zarr.__version__,
                    "arrays": decoded,
                },
                indent=1,
                sort_keys=True,
            )
            + "\n",
            encoding="utf-8",
        )
        print(f"{stem}: {', '.join(f'{k} ({v["count"]})' for k, v in decoded.items())}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
