#!/usr/bin/env python3
"""Build the NetCDF-4 group, storage-layout and fetch-plan fixture and its
oracle (#2059).

`fieldglass-netcdf` lists a file's groups with their own attributes, says how
each variable is stored (maximum shape, layout, chunk shape, filters), and
plans the byte ranges a read fetches. This writes one small file that has
every case those answers distinguish, with the Unidata ``netCDF4`` library,
and one dataset netCDF-C cannot write with ``h5py``:

  * attributes on the root and on three nested groups, ``/forecast``,
    ``/forecast/surface`` and an ``/empty`` group that holds no variable;
  * ``field``: chunked 1 x 3 x 4 over an unlimited ``time`` axis, deflate
    level 4 behind shuffle, with the second time step written only in its
    first row of chunks, so some chunks are never stored;
  * ``contig``: contiguous;
  * ``/forecast/t2m``: chunked 3 x 8 with fletcher32 and deflate;
  * ``/forecast/surface/elevation``: contiguous ``int16``;
  * ``compact_flags``: a compact dataset, added with h5py afterwards.

The oracle is read back with both libraries: the groups' paths and attributes
with ``netCDF4`` (``Group.path``, ``ncattrs``), and each dataset's maximum
shape, layout, chunk shape, filters and stored chunks (address and size, from
``H5Dget_chunk_info``) with ``h5py``. A record of the classic files the tests
also use is added from ``netCDF4``: the root group's attribute names and each
variable's shape and unlimited axes.

Run from the repo root (needs ``netCDF4``, ``h5py`` and ``numpy``):

    python3 tools/build_netcdf4_group_layouts_fixture.py
"""
from __future__ import annotations

import json
from pathlib import Path

import h5py
import netCDF4
import numpy as np

FIXTURES_DIR = Path("crates/fieldglass-netcdf/tests/fixtures")
NAME = "netcdf4_group_layouts.nc"
CLASSIC = ["ersst_v5_187001_cdf1.nc", "record_mixed_cdf1.nc"]
# The versions NOTICE.md records. Another version may lay the file out
# differently, which moves the chunk addresses the oracle pins.
NETCDF4_VERSION = "1.7.4"
H5PY_VERSION = "3.16.0"

LAYOUT_NAME = {
    h5py.h5d.COMPACT: "compact",
    h5py.h5d.CONTIGUOUS: "contiguous",
    h5py.h5d.CHUNKED: "chunked",
}


def build(path: Path) -> None:
    with netCDF4.Dataset(path, "w", format="NETCDF4") as f:
        f.title = "fieldglass NetCDF-4 group and storage-layout fixture"
        f.history = "built by tools/build_netcdf4_group_layouts_fixture.py"
        f.createDimension("time", None)
        f.createDimension("y", 6)
        f.createDimension("x", 8)

        time = f.createVariable("time", "f8", ("time",))
        time.units = "hours since 2020-01-01 00:00:00"
        field = f.createVariable(
            "field", "f4", ("time", "y", "x"),
            zlib=True, complevel=4, shuffle=True, chunksizes=(1, 3, 4),
            fill_value=np.float32(-999.0),
        )
        field.units = "K"
        contig = f.createVariable("contig", "f8", ("y", "x"), contiguous=True)
        contig.units = "1"

        time[:] = [0.0, 6.0]
        field[0, :, :] = np.arange(6 * 8, dtype="f4").reshape(6, 8)
        # Only the first row of chunks of the second step, so the chunks
        # below it are never stored and read as the fill value.
        field[1, 0:3, :] = np.arange(3 * 8, dtype="f4").reshape(3, 8) + 100.0
        contig[:] = np.arange(6 * 8, dtype="f8").reshape(6, 8) / 4.0

        forecast = f.createGroup("forecast")
        forecast.institution = "fieldglass"
        forecast.version = np.int32(3)
        forecast.levels = np.array([1000.0, 850.0, 500.0], dtype="f8")
        t2m = forecast.createVariable(
            "t2m", "f4", ("y", "x"),
            zlib=True, complevel=1, fletcher32=True, chunksizes=(3, 8),
        )
        t2m.units = "K"
        t2m[:] = np.arange(6 * 8, dtype="f4").reshape(6, 8) + 273.0

        surface = forecast.createGroup("surface")
        surface.kind = "surface"
        elevation = surface.createVariable("elevation", "i2", ("y", "x"), contiguous=True)
        elevation.units = "m"
        elevation[:] = np.arange(6 * 8, dtype="i2").reshape(6, 8) * 10

        empty = f.createGroup("empty")
        empty.note = "a group with attributes and nothing else"

    # netCDF-C writes no compact dataset, so one is added with h5py.
    with h5py.File(path, "r+") as h:
        space = h5py.h5s.create_simple((4,))
        dcpl = h5py.h5p.create(h5py.h5p.DATASET_CREATE)
        dcpl.set_layout(h5py.h5d.COMPACT)
        # No modification time, so a rebuild writes the same bytes.
        dcpl.set_obj_track_times(False)
        dset = h5py.h5d.create(h.id, b"compact_flags", h5py.h5t.STD_I8LE, space, dcpl=dcpl)
        dset.write(h5py.h5s.ALL, h5py.h5s.ALL, np.array([1, 0, 1, 1], dtype="i1"))


def attribute_value(value):
    if isinstance(value, str):
        return value
    array = np.atleast_1d(value)
    return [float(v) for v in array]


def walk_groups(grp: netCDF4.Group):
    yield grp
    for child in grp.groups.values():
        yield from walk_groups(child)


def groups_oracle(path: Path) -> list:
    with netCDF4.Dataset(path, "r") as f:
        return [
            {
                "path": grp.path,
                "name": grp.name,
                "attributes": {k: attribute_value(grp.getncattr(k)) for k in grp.ncattrs()},
            }
            for grp in walk_groups(f)
        ]


def datasets_oracle(path: Path) -> dict:
    out = {}
    with h5py.File(path, "r") as h:
        def visit(name, obj):
            if not isinstance(obj, h5py.Dataset):
                return
            dcpl = obj.id.get_create_plist()
            layout = LAYOUT_NAME[dcpl.get_layout()]
            filters = []
            for i in range(dcpl.get_nfilters()):
                code, _flags, values, fname = dcpl.get_filter(i)
                filters.append({
                    "id": int(code),
                    "name": fname.decode(),
                    "client_data": [int(v) for v in values],
                })
            entry = {
                "shape": list(obj.shape),
                "max_shape": [None if m is None else int(m) for m in obj.maxshape],
                "layout": layout,
                "chunk_shape": list(obj.chunks) if obj.chunks else None,
                "filters": filters,
            }
            if layout == "chunked":
                chunks = []
                for i in range(obj.id.get_num_chunks()):
                    info = obj.id.get_chunk_info(i)
                    chunks.append({
                        "offset": [int(o) for o in info.chunk_offset],
                        "address": int(info.byte_offset),
                        "size": int(info.size),
                    })
                entry["chunks"] = chunks
            elif layout == "contiguous":
                # `None` for storage nothing was written to.
                offset = obj.id.get_offset()
                entry["address"] = None if offset is None else int(offset)
                entry["size"] = int(obj.id.get_storage_size())
            out[name] = entry
        h.visititems(visit)
    return out


def classic_oracle(path: Path) -> dict:
    with netCDF4.Dataset(path, "r") as f:
        return {
            "data_model": f.data_model,
            "global_attributes": list(f.ncattrs()),
            "variables": {
                name: {
                    "shape": list(var.shape),
                    "unlimited": [d.isunlimited() for d in var.get_dims()],
                }
                for name, var in f.variables.items()
            },
        }


def main() -> int:
    if not FIXTURES_DIR.is_dir():
        raise SystemExit("run from the repo root")
    if netCDF4.__version__ != NETCDF4_VERSION or h5py.__version__ != H5PY_VERSION:
        raise SystemExit(
            f"netCDF4 {netCDF4.__version__} and h5py {h5py.__version__}; "
            f"the pin is netCDF4 {NETCDF4_VERSION} and h5py {H5PY_VERSION}"
        )
    path = FIXTURES_DIR / NAME
    build(path)
    data = {
        "source": (
            f"netCDF4 {netCDF4.__version__} (libnetcdf {netCDF4.__netcdf4libversion__}, "
            f"HDF5 {netCDF4.__hdf5libversion__}); h5py {h5py.__version__} "
            f"(HDF5 {h5py.version.hdf5_version})"
        ),
        "note": "groups, storage layouts and fetch plans (#2059)",
        "groups": groups_oracle(path),
        "datasets": datasets_oracle(path),
        "classic": {name: classic_oracle(FIXTURES_DIR / name) for name in CLASSIC},
    }
    (FIXTURES_DIR / f"{NAME}.oracle.json").write_text(
        json.dumps(data, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {path} ({path.stat().st_size} B) + oracle [{data['source']}]")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
