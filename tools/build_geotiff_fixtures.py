#!/usr/bin/env python3
"""Build the GeoTIFF fixture matrix and its GDAL oracles (#1976, #1977, #1980).

Every fixture is the same real 64 x 48 crop of a CHIRPS v2.0 monthly
precipitation COG, rewritten by `gdal_translate` with a different layout:
classic TIFF and BigTIFF, little- and big-endian, strips and tiles, chunky and
planar, with overviews, with an internal mask, all ten sample types from 8 to
64 bits, five compressions, three predictors, and three imagery layouts (RGB
with JPEG tables, palette, RGBA with an extra sample). The multi-band data
fixtures go through a VRT that scales each band differently, so a reader that
mixes bands up can't match.

CHIRPS is in the public domain: "To the extent possible under the law, Pete
Peterson has waived all copyright and related or neighboring rights to CHIRPS.
CHIRPS data is in the public domain as registered with Creative Commons."
(https://www.chc.ucsb.edu/data/chirps). See the fixtures' NOTICE.md.

Three oracles, all GDAL 3.12.2 (see NOTICE.md for why two installs):

* `<name>.gdal.ref.json` is `gdalinfo -json <name>` verbatim, from the official
  GDAL Docker image `ghcr.io/osgeo/gdal:ubuntu-small-3.12.2`, by digest. The PyPI wheel
  ships no command-line tools, so `gdal_translate`, `gdaladdo` and `gdalinfo`
  run from the image.
* `<name>.blocks.ref.json` is where GDAL says each block of each band of the
  full image and of every overview starts and how long it is, read through
  the `TIFF` metadata domain (`BLOCK_OFFSET_x_y` / `BLOCK_SIZE_x_y`) with the
  pinned `rasterio==1.5.2` wheel, which bundles GDAL 3.12.2. Its GDAL version
  is asserted below, so a different wheel fails rather than writes. The same
  file holds each level's internal-mask blocks, read from `GetMaskBand()` with
  the image's own `osgeo.gdal`, since rasterio does not reach a mask band's
  metadata.
* `<name>.values.ref.json` is every sample GDAL reads from each band of the
  full image and of every overview, through the same rasterio wheel, for every
  fixture whose pixels the crate decodes (not the imagery). Floating-point
  samples are written as their IEEE 754 bits, so the comparison is exact.

For the array source (#1980) it writes three more fixtures (a fractional
and a NaN no-data, and three Int16 bands with their own scale, offset, units
and description in `GDAL_METADATA`) and two more oracles from the image:

* `<name>.locations.ref.json` is `gdallocationinfo -xml` at fixed pixels and
  at longitude/latitude points (`-wgs84`), on those three and three matrix
  fixtures.
* `cog_layout.ref.json` is what GDAL's COG validator
  (`osgeo_utils.samples.validate_cloud_optimized_geotiff`, full check)
  reports for every top-level fixture.

`--arrays` writes only those.

For masks (#1980) it writes three more, from the committed `strips_le_f32.tif`
(the crop as published, with no-data -9999), and one more oracle:

* `mask_internal_f32` is a 61 x 45 crop of it with an internal mask that
  hides the sea and no `GDAL_NODATA`, so only the mask can hide those cells.
  61 columns make a one-bit mask row end inside a byte.
* `mask_sparse_f32` is the same mask on the whole crop in 16 x 16 tiles,
  written with `SPARSE_OK`, so its all-sea mask tile is never written.
* `alpha_u8_gray` is a Byte gray band with an unassociated alpha band
  (`ALPHA=YES`), the alpha 0 on the sea and partly transparent on most of
  the land.
* `<name>.mask.ref.json` is, per band, `GetMaskFlags()` and every value of
  `GetMaskBand()`, from the image's own `osgeo.gdal`.

`--masks` writes only those, and `cog_layout.ref.json`, which covers them.

It also writes `tests/fixtures/hand/`: files built byte by byte here, for
what GDAL never writes but a reader must still read as GDAL does (a predictor
tag on uncompressed and PackBits blocks, and no-data values that a sample
type can't hold, on unwritten blocks and as written). Each has a
`<name>.values.ref.json` from the same rasterio wheel, one entry per IFD
(read as `GTIFF_DIR:n:`). `--hand` writes only those.

Run from the repository root, with Docker and the pinned rasterio installed in
the pre-commit Python environment:

    python3 -m pip install rasterio==1.5.2
    python3 tools/build_geotiff_fixtures.py

The test suite needs neither GDAL install, nor the network: the fixtures and
the oracles are committed.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
FIXTURES = REPO / "crates" / "fieldglass-geotiff" / "tests" / "fixtures"
CACHE = REPO / "target" / "geotiff-fixture-cache"

# A real CHIRPS v2.0 global monthly COG, January 2020 (final product).
SOURCE_URL = "https://data.chc.ucsb.edu/products/CHIRPS/v2.0/global_monthly/cogs/chirps-v2.0.2020.01.cog"
SOURCE_NAME = "chirps-v2.0.2020.01.cog"
SOURCE_SHA256 = "5f21b3f28eb8da71c1d56dc627ab28fbc34d6f7ddafec77444da98f5553eacf3"

# `ghcr.io/osgeo/gdal:ubuntu-small-3.12.2`, pinned by digest so a re-pushed tag
# can't change the oracle under the same name.
GDAL_IMAGE = (
    "ghcr.io/osgeo/gdal@sha256:885caba325a405ab08793feba1510170ef19d9758c41849f8554ac97e7221dd3"
)
GDAL_VERSION = "3.12.2"
RASTERIO_VERSION = "1.5.2"

# 64 x 48 pixels at 0.05 degrees: 47.6E to 50.8E, 16.0S to 18.4S, the east
# coast of Madagascar in January. Land and Indian Ocean both, so the -9999
# CHIRPS writes over the sea is in every fixture, and the top-right 16 x 16
# block is all sea (see `tiles_be_u32`).
SRCWIN = ["4552", "1320", "64", "48"]
# CHIRPS marks the sea with -9999 (its README and FAQ). The COG does not carry
# a GDAL_NODATA tag, so the crop states it, which puts tag 42113 in the matrix.
NODATA = ["-a_nodata", "-9999"]

# name -> extra gdal_translate arguments. Each row changes the axes the tests
# need covered; the comment says which.
VARIANTS: dict[str, list[str]] = {
    # Classic, II, strips with a short last strip (48 = 4 x 10 + 8), no codec.
    "strips_le_f32": [*NODATA, "-co", "TILED=NO", "-co", "BLOCKYSIZE=10", "-co", "COMPRESS=NONE"],
    # Classic, MM, 48 x 32 tiles: partial edge tiles on both axes.
    "tiles_be_f32_deflate_pred3": [
        *NODATA, "-co", "ENDIANNESS=BIG", "-co", "TILED=YES", "-co", "BLOCKXSIZE=48",
        "-co", "BLOCKYSIZE=32", "-co", "COMPRESS=DEFLATE", "-co", "PREDICTOR=3",
    ],
    # BigTIFF, II, tiles, Float64.
    "bigtiff_le_tiles_f64_zstd_pred3": [
        *NODATA, "-ot", "Float64", "-co", "BIGTIFF=YES", "-co", "TILED=YES",
        "-co", "BLOCKXSIZE=32", "-co", "BLOCKYSIZE=32", "-co", "COMPRESS=ZSTD", "-co", "PREDICTOR=3",
    ],
    # BigTIFF, MM, strips, Int16 with horizontal differencing.
    "bigtiff_be_strips_i16_lzw_pred2": [
        *NODATA, "-ot", "Int16", "-co", "BIGTIFF=YES", "-co", "ENDIANNESS=BIG",
        "-co", "BLOCKYSIZE=16", "-co", "COMPRESS=LZW", "-co", "PREDICTOR=2",
    ],
    # A COG: IFDs first, two overviews (32 x 24, 16 x 12), 16 x 16 tiles.
    "cog_f32_deflate_overviews": [
        *NODATA, "-of", "COG", "-co", "BLOCKSIZE=16", "-co", "COMPRESS=DEFLATE",
        "-co", "OVERVIEWS=AUTO",
    ],
    # An internal mask from the nodata pixels, then overviews by gdaladdo, so
    # the file has a mask IFD and reduced-resolution mask IFDs too.
    "tiles_le_f32_mask_overviews": [
        "-a_nodata", "none", "-mask", "mask,1", "-co", "TILED=YES", "-co", "BLOCKXSIZE=32",
        "-co", "BLOCKYSIZE=32", "-co", "COMPRESS=PACKBITS",
    ],
    # Two bands, planar configuration 2: a separate block grid per band.
    "planar_tiles_u16_2band": [
        "-ot", "UInt16", "-b", "1", "-b", "1", "-co", "INTERLEAVE=BAND", "-co", "TILED=YES",
        "-co", "BLOCKXSIZE=32", "-co", "BLOCKYSIZE=16", "-co", "COMPRESS=DEFLATE", "-co", "PREDICTOR=2",
    ],
    # Two bands, chunky (pixel-interleaved) strips.
    "chunky_strips_i32_2band": [
        *NODATA, "-ot", "Int32", "-b", "1", "-b", "1", "-co", "INTERLEAVE=PIXEL",
        "-co", "BLOCKYSIZE=12", "-co", "COMPRESS=ZSTD",
    ],
    # Signed 8-bit; -9999 does not fit, so the nodata is -128.
    "strips_le_i8_packbits": [
        "-a_nodata", "-128", "-ot", "Int8", "-co", "BLOCKYSIZE=24", "-co", "COMPRESS=PACKBITS",
    ],
    # Unsigned 32-bit, MM, 16 x 16 tiles, no codec. The sea's -9999 clamps to
    # 0, and SPARSE_OK leaves an all-zero block unwritten (offset and byte
    # count 0), the sparse-file case a reader must not read as a block at 0.
    "tiles_be_u32": [
        "-a_nodata", "none", "-ot", "UInt32", "-co", "ENDIANNESS=BIG", "-co", "TILED=YES",
        "-co", "BLOCKXSIZE=16", "-co", "BLOCKYSIZE=16", "-co", "SPARSE_OK=TRUE",
    ],
    # Imagery: three bands, JPEG in YCbCr, so JPEGTables (347) is present.
    "rgb_jpeg_ycbcr": [
        "-a_nodata", "none", "-ot", "Byte", "-scale", "0", "400", "0", "255",
        "-b", "1", "-b", "1", "-b", "1", "-co", "COMPRESS=JPEG", "-co", "PHOTOMETRIC=YCBCR",
        "-co", "TILED=YES", "-co", "BLOCKXSIZE=16", "-co", "BLOCKYSIZE=16",
    ],
    # Imagery: four bands, the fourth an unassociated alpha (ExtraSamples = 2).
    "rgba_u8_deflate": [
        "-a_nodata", "none", "-ot", "Byte", "-scale", "0", "400", "0", "255",
        "-b", "1", "-b", "1", "-b", "1", "-b", "1", "-co", "ALPHA=YES",
        "-co", "PHOTOMETRIC=RGB", "-co", "COMPRESS=DEFLATE",
    ],
    # --- Added for pixel decode (#1977): the sample types and predictor cases
    # the rows above leave out.
    # Byte data with horizontal differencing, odd strips (48 = 6 x 7 + 6).
    "strips_le_u8_deflate_pred2": [
        "-a_nodata", "none", "-ot", "Byte", "-co", "BLOCKYSIZE=7", "-co", "COMPRESS=DEFLATE",
        "-co", "PREDICTOR=2",
    ],
    # UInt64, MM, tiles, horizontal differencing on 64-bit words.
    "tiles_be_u64_zstd_pred2": [
        "-a_nodata", "none", "-ot", "UInt64", "-co", "ENDIANNESS=BIG", "-co", "TILED=YES",
        "-co", "BLOCKXSIZE=32", "-co", "BLOCKYSIZE=32", "-co", "COMPRESS=ZSTD",
        "-co", "PREDICTOR=2",
    ],
    # Int64, MM, strips, horizontal differencing; -9999 fits, so it's the no-data.
    "strips_be_i64_lzw_pred2": [
        *NODATA, "-ot", "Int64", "-co", "ENDIANNESS=BIG", "-co", "BLOCKYSIZE=20",
        "-co", "COMPRESS=LZW", "-co", "PREDICTOR=2",
    ],
    # Float32 with horizontal differencing, which libtiff applies to each
    # sample's bits as a 32-bit integer.
    "strips_le_f32_lzw_pred2": [
        *NODATA, "-co", "BLOCKYSIZE=16", "-co", "COMPRESS=LZW", "-co", "PREDICTOR=2",
    ],
    # SPARSE_OK with a no-data value: the all-sea block is left unwritten, and
    # GDAL reads it back as -9999, not 0.
    "tiles_le_f32_sparse_nodata": [
        *NODATA, "-co", "TILED=YES", "-co", "BLOCKXSIZE=16", "-co", "BLOCKYSIZE=16",
        "-co", "SPARSE_OK=TRUE", "-co", "COMPRESS=LZW",
    ],
    # A COG at ZSTD level 22. libtiff compresses each tile as a stream with no
    # pledged size, so every 1 KiB tile's frame states the level's window,
    # far past the tile; libzstd accepts up to 128 MiB, so must a reader.
    "cog_f32_zstd22": [
        *NODATA, "-of", "COG", "-co", "BLOCKSIZE=16", "-co", "COMPRESS=ZSTD",
        "-co", "LEVEL=22", "-co", "OVERVIEWS=NONE",
    ],
}

# Multi-band data fixtures (#1977), from `_bands.vrt` (`bands_vrt`), whose
# three bands are the crop scaled three different ways. PHOTOMETRIC=MINISBLACK
# keeps GDAL from calling three bands RGB: these are data, not imagery.
MULTIBAND: dict[str, list[str]] = {
    # Chunky Float32 tiles with the floating-point predictor across three
    # samples, so its byte differencing runs at a stride of 3.
    "chunky_tiles_f32_3band_lzw_pred3": [
        "-ot", "Float32", "-co", "PHOTOMETRIC=MINISBLACK", "-co", "INTERLEAVE=PIXEL",
        "-co", "TILED=YES", "-co", "BLOCKXSIZE=48", "-co", "BLOCKYSIZE=16",
        "-co", "COMPRESS=LZW", "-co", "PREDICTOR=3",
    ],
    # Planar Float64 strips, MM, with a short last strip (48 = 4 x 11 + 4) and
    # the floating-point predictor within each plane.
    "planar_strips_be_f64_3band_deflate_pred3": [
        "-ot", "Float64", "-co", "PHOTOMETRIC=MINISBLACK", "-co", "INTERLEAVE=BAND",
        "-co", "ENDIANNESS=BIG", "-co", "BLOCKYSIZE=11", "-co", "COMPRESS=DEFLATE",
        "-co", "PREDICTOR=3",
    ],
    # Chunky Int32 tiles, MM, horizontal differencing at a stride of 3.
    "chunky_tiles_be_i32_3band_deflate_pred2": [
        "-ot", "Int32", "-co", "PHOTOMETRIC=MINISBLACK", "-co", "INTERLEAVE=PIXEL",
        "-co", "ENDIANNESS=BIG", "-co", "TILED=YES", "-co", "BLOCKXSIZE=16",
        "-co", "BLOCKYSIZE=32", "-co", "COMPRESS=DEFLATE", "-co", "PREDICTOR=2",
    ],
}

# Array-source fixtures (#1980): no-data values a band's type can't hold as
# written, a NaN no-data, and per-band scale, offset, units and description.
# `gdalwarp` with no target grid keeps the crop's grid and rewrites its
# -9999 sea as the new no-data, cast to the band type as GDAL casts it.
WARPED: dict[str, list[str]] = {
    # Float32 with no-data -9999.9: the sea is stored as -9999.900390625.
    "nodata_frac_f32": ["-srcnodata", "-9999", "-dstnodata", "-9999.9", "-co", "COMPRESS=LZW"],
    # Float32 with no-data NaN: the sea is NaN.
    "nodata_nan_f32": ["-srcnodata", "-9999", "-dstnodata", "nan", "-co", "COMPRESS=DEFLATE"],
}

# Three Int16 bands, each the crop scaled into integers its own way, with
# GDAL_METADATA stating each band's scale, offset, units and description,
# so a reader that applies one band's rule to another can't match.
SCALED_NAME = "scaled_i16_3band"
SCALED_BANDS = [
    # (ScaleRatio, ScaleOffset) taking millimeters to the stored integer,
    # then the (scale, offset) GDAL_METADATA states to take it back, and
    # the units and description, the last with characters XML escapes.
    (10, 0, 0.1, 0.0, "mm", "precipitation"),
    (1, 50, 1.0, -50.0, "mm/month", "precipitation, offset"),
    (2, -100, 0.5, 50.0, "kg m-2", "rain & snow <crop>"),
]

# Fixtures whose `gdallocationinfo` values are recorded
# (`<name>.locations.ref.json`): the array-source fixtures, and the CHIRPS
# crop as published (Float32, no-data -9999), as a COG, and in three bands.
LOCATIONS = [
    "strips_le_f32", "cog_f32_deflate_overviews", "chunky_tiles_f32_3band_lzw_pred3",
    *WARPED, SCALED_NAME,
]
# Pixels (column, row), on land and on the sea, and points (longitude,
# latitude) that `-wgs84` looks up, inside the crop.
PIXELS = [(0, 0), (10, 5), (63, 47), (60, 2), (31, 24), (5, 40)]
POINTS = [(48.0, -16.5), (50.7, -16.05), (49.123, -17.777), (47.63, -18.37)]

# Fixtures whose pixels the crate refuses to decode (owner decision 1 on
# #1975), so no value oracle is written for them.
IMAGERY = {"rgb_jpeg_ycbcr", "rgba_u8_deflate", "palette_u8"}

# Imagery: a palette band, written from a VRT that carries a color table.
PALETTE_NAME = "palette_u8"

# Built after `gdal_translate`, by `gdaladdo` (internal overviews, and with
# them reduced-resolution mask IFDs).
ADDO = {"tiles_le_f32_mask_overviews": ["2", "4"]}


def fetch_source() -> Path:
    CACHE.mkdir(parents=True, exist_ok=True)
    path = CACHE / SOURCE_NAME
    if not path.exists():
        print(f"downloading {SOURCE_URL}")
        with urllib.request.urlopen(SOURCE_URL) as response:  # noqa: S310 (constant https URL)
            path.write_bytes(response.read())
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    if digest != SOURCE_SHA256:
        sys.exit(f"{path}: sha256 {digest}, expected {SOURCE_SHA256}")
    return path


def gdal(*args: str, config: bool = True) -> str:
    """Run one GDAL command-line tool in the pinned image, cwd = the fixtures."""
    # No `.aux.xml` sidecars: what GDAL reports must come from the TIFF alone,
    # since the sidecar is not committed and the reader never sees it. A GDAL
    # tool takes it as `--config`; anything else, from the environment.
    flags = ["--config", "GDAL_PAM_ENABLED", "NO"] if config else []
    cmd = [
        "docker", "run", "--rm", "--network", "none",
        "--user", f"{os.getuid()}:{os.getgid()}", "-e", "GDAL_PAM_ENABLED=NO",
        "-v", f"{CACHE}:/src:ro", "-v", f"{FIXTURES}:/out", "-w", "/out",
        GDAL_IMAGE, args[0], *flags, *args[1:],
    ]
    return subprocess.run(cmd, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def palette_vrt() -> str:
    """A one-band Byte VRT over the crop with a 256-entry gray-to-blue table."""
    entries = "\n".join(
        f'      <Entry c1="{255 - i}" c2="{255 - i}" c3="255" c4="255"/>' for i in range(256)
    )
    return f"""<VRTDataset rasterXSize="64" rasterYSize="48">
  <GeoTransform>47.6, 0.05000000074505806, 0.0, -16.0, 0.0, -0.05000000074505806</GeoTransform>
  <SRS>EPSG:4326</SRS>
  <VRTRasterBand dataType="Byte" band="1">
    <ColorInterp>Palette</ColorInterp>
    <ColorTable>
{entries}
    </ColorTable>
    <ComplexSource>
      <SourceFilename relativeToVRT="0">/out/_crop.tif</SourceFilename>
      <SourceBand>1</SourceBand>
      <ScaleOffset>0</ScaleOffset>
      <ScaleRatio>0.6</ScaleRatio>
    </ComplexSource>
  </VRTRasterBand>
</VRTDataset>
"""


def bands_vrt() -> str:
    """Three Float32 bands over the crop: as is, halved plus 3.25, and times -2 plus 1000."""
    bands = []
    for i, (ratio, offset) in enumerate([(1, 0), (0.5, 3.25), (-2, 1000)], start=1):
        bands.append(f"""  <VRTRasterBand dataType="Float32" band="{i}">
    <ComplexSource>
      <SourceFilename relativeToVRT="0">/out/_crop.tif</SourceFilename>
      <SourceBand>1</SourceBand>
      <ScaleOffset>{offset}</ScaleOffset>
      <ScaleRatio>{ratio}</ScaleRatio>
    </ComplexSource>
  </VRTRasterBand>""")
    body = "\n".join(bands)
    return f"""<VRTDataset rasterXSize="64" rasterYSize="48">
  <GeoTransform>47.6, 0.05000000074505806, 0.0, -16.0, 0.0, -0.05000000074505806</GeoTransform>
  <SRS>EPSG:4326</SRS>
{body}
</VRTDataset>
"""


def scaled_vrt() -> str:
    """Three Int16 bands with their own scale, offset, units and description."""
    bands = []
    for i, (ratio, offset, scale, add, units, description) in enumerate(SCALED_BANDS, start=1):
        desc = description.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
        bands.append(f"""  <VRTRasterBand dataType="Int16" band="{i}">
    <Description>{desc}</Description>
    <NoDataValue>-9999</NoDataValue>
    <UnitType>{units}</UnitType>
    <Offset>{add}</Offset>
    <Scale>{scale}</Scale>
    <ComplexSource>
      <SourceFilename relativeToVRT="0">/out/_crop.tif</SourceFilename>
      <SourceBand>1</SourceBand>
      <ScaleOffset>{offset}</ScaleOffset>
      <ScaleRatio>{ratio}</ScaleRatio>
      <NODATA>-9999</NODATA>
    </ComplexSource>
  </VRTRasterBand>""")
    body = "\n".join(bands)
    return f"""<VRTDataset rasterXSize="64" rasterYSize="48">
  <GeoTransform>47.6, 0.05000000074505806, 0.0, -16.0, 0.0, -0.05000000074505806</GeoTransform>
  <SRS>EPSG:4326</SRS>
{body}
</VRTDataset>
"""


def build_arrays(crop: str) -> list[str]:
    """The array-source fixtures (#1980), from the crop. Returns their names."""
    names = []
    for name, extra in WARPED.items():
        gdal("gdalwarp", "-q", "-overwrite", *extra, crop, f"{name}.tif")
        names.append(name)
    (FIXTURES / "_scaled.vrt").write_text(scaled_vrt(), encoding="utf-8")
    try:
        gdal(
            "gdal_translate", "-q", "-co", "PHOTOMETRIC=MINISBLACK", "-co", "INTERLEAVE=BAND",
            "-co", "TILED=YES", "-co", "BLOCKXSIZE=32", "-co", "BLOCKYSIZE=16",
            "-co", "COMPRESS=DEFLATE", "_scaled.vrt", f"{SCALED_NAME}.tif",
        )
    finally:
        (FIXTURES / "_scaled.vrt").unlink()
    names.append(SCALED_NAME)
    return names


def locations(name: str) -> dict:
    """What `gdallocationinfo -xml` reports at each pixel and point, per band."""
    # The report is a few flat elements, so it is read with patterns rather
    # than an XML parser: `<Report pixel=".." line="..">`, then one
    # `<BandReport band="..">` with its `<Value>` per band.
    def report(x: float, y: float, *options: str) -> dict:
        text = gdal(
            "gdallocationinfo", "-xml", *options, f"{name}.tif", str(x), str(y), config=False
        )
        head = re.search(r'<Report pixel="(\d+)" line="(\d+)"', text)
        bands = re.findall(r'<BandReport band="(\d+)">\s*<Value>([^<]*)</Value>', text)
        if head is None or not bands:
            raise SystemExit(f"unexpected gdallocationinfo report: {text}")
        return {
            "pixel": int(head.group(1)),
            "line": int(head.group(2)),
            "bands": [{"band": int(b), "value": v} for b, v in bands],
        }

    pixels = [{"query": [x, y], **report(x, y)} for x, y in PIXELS]
    points = [{"query": [lon, lat], **report(lon, lat, "-wgs84")} for lon, lat in POINTS]
    return {
        "oracle": f"gdallocationinfo -xml, {GDAL_IMAGE} (GDAL {GDAL_VERSION})",
        "encoding": "values as gdallocationinfo prints them (%.15g), raw: no scale or offset",
        "pixels": pixels,
        "points": points,
    }


COG_SCRIPT = """
import json, sys
from osgeo_utils.samples.validate_cloud_optimized_geotiff import validate
out = {}
for name in sys.argv[1:]:
    warnings, errors, details = validate(name, full_check=True)
    out[name[:-4]] = {"errors": errors, "warnings": warnings}
print(json.dumps(out))
"""


def cog_layouts() -> None:
    """GDAL's COG validator on every fixture, into `cog_layout.ref.json`."""
    names = sorted(p.name for p in FIXTURES.glob("*.tif"))
    report = json.loads(gdal("python3", "-c", COG_SCRIPT, *names, config=False))
    write_json(FIXTURES / "cog_layout.ref.json", {
        "oracle": f"{GDAL_IMAGE} osgeo_utils validate_cloud_optimized_geotiff.validate, full_check",
        "fixtures": report,
    })


def write_oracles(name: str) -> None:
    """`gdalinfo -json`, the block addresses and, for data, every value."""
    info = json.loads(gdal("gdalinfo", "-json", f"{name}.tif"))
    write_json(FIXTURES / f"{name}.gdal.ref.json", info)
    write_json(FIXTURES / f"{name}.blocks.ref.json", block_addresses(name))
    if name not in IMAGERY:
        # One line: indented, each band's 3,072 numbers would be as many lines.
        values = json.dumps(pixel_values(name), sort_keys=True, separators=(",", ":"))
        (FIXTURES / f"{name}.values.ref.json").write_text(values + "\n", encoding="utf-8")


def build_arrays_only() -> None:
    """`--arrays`: the #1980 fixtures, their oracles, and the oracles that
    read every fixture, leaving the rest of the matrix as committed."""
    crop = "_crop.tif"
    gdal("gdal_translate", "-q", "-srcwin", *SRCWIN, f"/src/{SOURCE_NAME}", crop)
    try:
        names = build_arrays(crop)
    finally:
        (FIXTURES / crop).unlink()
    for name in names:
        write_oracles(name)
        print(f"{name}.tif  {(FIXTURES / f'{name}.tif').stat().st_size} bytes")
    for name in LOCATIONS:
        write_json(FIXTURES / f"{name}.locations.ref.json", locations(name))
    cog_layouts()


# Mask fixtures (#1980): name -> (gdal_translate arguments, the mask flags
# GDAL must report for band 1). Built from `strips_le_f32.tif`.
MASKS: dict[str, tuple[list[str], int]] = {
    # GMF_PER_DATASET (2): a mask IFD, one bit, deflated with the image.
    "mask_internal_f32": (
        ["-srcwin", "0", "0", "61", "45", "-a_nodata", "none", "-mask", "mask,1",
         "-co", "TILED=NO", "-co", "BLOCKYSIZE=10", "-co", "COMPRESS=DEFLATE"],
        2,
    ),
    # The same mask in 16 x 16 tiles with `SPARSE_OK`: the bottom-right mask
    # tile is all sea, so GDAL leaves it unwritten, and reads it as 0.
    "mask_sparse_f32": (
        ["-a_nodata", "none", "-mask", "mask,1", "-co", "TILED=YES", "-co", "BLOCKXSIZE=16",
         "-co", "BLOCKYSIZE=16", "-co", "SPARSE_OK=TRUE", "-co", "COMPRESS=DEFLATE"],
        2,
    ),
    # GMF_ALPHA | GMF_PER_DATASET (6): band 2 is the alpha.
    "alpha_u8_gray": (
        ["-co", "PHOTOMETRIC=MINISBLACK", "-co", "ALPHA=YES", "-co", "COMPRESS=LZW"],
        6,
    ),
}


def alpha_vrt() -> str:
    """Gray at a quarter of the rain, alpha at half of it: both clamp to 0
    on the sea (-9999), and the alpha is partly transparent under 510 mm."""
    def band(n: int, interp: str, ratio: str) -> str:
        return f"""  <VRTRasterBand dataType="Byte" band="{n}">
    <ColorInterp>{interp}</ColorInterp>
    <ComplexSource>
      <SourceFilename relativeToVRT="0">/out/strips_le_f32.tif</SourceFilename>
      <SourceBand>1</SourceBand>
      <ScaleOffset>0</ScaleOffset>
      <ScaleRatio>{ratio}</ScaleRatio>
    </ComplexSource>
  </VRTRasterBand>"""
    return f"""<VRTDataset rasterXSize="64" rasterYSize="48">
  <GeoTransform>47.6, 0.05000000074505806, 0.0, -16.0, 0.0, -0.05000000074505806</GeoTransform>
  <SRS>EPSG:4326</SRS>
{band(1, "Gray", "0.25")}
{band(2, "Alpha", "0.5")}
</VRTDataset>
"""


MASK_VALUES_SCRIPT = """
import json, sys
from osgeo import gdal
gdal.UseExceptions()
ds = gdal.Open(sys.argv[1])
bands = []
for i in range(1, ds.RasterCount + 1):
    b = ds.GetRasterBand(i)
    m = b.GetMaskBand().ReadAsArray()
    bands.append({"flags": b.GetMaskFlags(), "mask": [int(v) for v in m.ravel()]})
print(json.dumps(bands))
"""


def build_masks() -> list[str]:
    """The mask fixtures (#1980) and their mask oracle. Returns their names."""
    names = []
    for name, (extra, flags) in MASKS.items():
        source = "strips_le_f32.tif"
        if name == "alpha_u8_gray":
            (FIXTURES / "_alpha.vrt").write_text(alpha_vrt(), encoding="utf-8")
            source = "_alpha.vrt"
        try:
            gdal("gdal_translate", "-q", *extra, source, f"{name}.tif")
        finally:
            (FIXTURES / "_alpha.vrt").unlink(missing_ok=True)
        bands = json.loads(gdal("python3", "-c", MASK_VALUES_SCRIPT, f"{name}.tif", config=False))
        if bands[0]["flags"] != flags:
            sys.exit(f"{name}: GDAL reports mask flags {bands[0]['flags']}, expected {flags}")
        # One line, as the values are: indented, each band would be 3,000 lines.
        oracle = {
            "oracle": f"{GDAL_IMAGE} osgeo.gdal, GetMaskFlags() and GetMaskBand().ReadAsArray()",
            "encoding": "per band, row by row: 0 is masked",
            "bands": bands,
        }
        text = json.dumps(oracle, sort_keys=True, separators=(",", ":"))
        (FIXTURES / f"{name}.mask.ref.json").write_text(text + "\n", encoding="utf-8")
        names.append(name)
    return names


def build_masks_only() -> None:
    """`--masks`: the mask fixtures, their oracles, and the COG report."""
    for name in build_masks():
        write_oracles(name)
        print(f"{name}.tif  {(FIXTURES / f'{name}.tif').stat().st_size} bytes")
    cog_layouts()


def write_json(path: Path, value: object) -> None:
    path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def block_addresses(name: str) -> dict:
    """GDAL's own block offsets and sizes, per band, for the image and each overview."""
    import rasterio  # noqa: PLC0415 (only the oracle half needs it)

    # A raster dataset, not text: named apart from `open` so the
    # generator-encoding hook doesn't take it for text I/O.
    open_raster = rasterio.open

    if rasterio.__version__ != RASTERIO_VERSION or rasterio.__gdal_version__ != GDAL_VERSION:
        sys.exit(
            f"rasterio {rasterio.__version__} with GDAL {rasterio.__gdal_version__}; "
            f"the pin is rasterio {RASTERIO_VERSION} with GDAL {GDAL_VERSION}"
        )
    levels = []
    path = FIXTURES / f"{name}.tif"
    with open_raster(path) as src:
        overview_count = len(src.overviews(1))
    for level in [None, *range(overview_count)]:
        # Opening at `overview_level` makes the overview the dataset, so its own
        # block shape and its own blocks are what GDAL reports.
        kwargs = {} if level is None else {"overview_level": level}
        with open_raster(path, **kwargs) as src:
            bands = []
            for bidx in src.indexes:
                bh, bw = src.block_shapes[bidx - 1]
                cols, rows = -(-src.width // bw), -(-src.height // bh)
                blocks = []
                for y in range(rows):
                    for x in range(cols):
                        off = src.get_tag_item(f"BLOCK_OFFSET_{x}_{y}", "TIFF", bidx=bidx)
                        size = src.get_tag_item(f"BLOCK_SIZE_{x}_{y}", "TIFF", bidx=bidx)
                        blocks.append([None if off is None else int(off), None if size is None else int(size)])
                bands.append({"block": [bw, bh], "blocks": blocks})
            levels.append({"overview": level, "size": [src.width, src.height], "bands": bands})
    for level, masks in zip(levels, mask_addresses(name), strict=True):
        level["mask"] = masks
    return {
        "oracle": f"rasterio {RASTERIO_VERSION}, GDAL {GDAL_VERSION}, TIFF metadata domain",
        "mask_oracle": f"{GDAL_IMAGE} osgeo.gdal, GetMaskBand(), TIFF metadata domain",
        "levels": levels,
    }


# rasterio does not reach a mask band's metadata, so the internal mask's block
# addresses come from the image's own GDAL Python bindings. Only a mask GDAL
# reads from a mask IFD (flags exactly GMF_PER_DATASET) has addresses: a
# no-data or all-valid mask is computed, and an alpha mask is a band already
# in `bands`.
MASK_SCRIPT = """
import json, sys
from osgeo import gdal
gdal.UseExceptions()
ds = gdal.Open(sys.argv[1])
band = ds.GetRasterBand(1)
levels = []
for b in [band] + [band.GetOverview(i) for i in range(band.GetOverviewCount())]:
    if band.GetMaskFlags() != gdal.GMF_PER_DATASET:
        levels.append(None)
        continue
    m = b.GetMaskBand()
    bw, bh = m.GetBlockSize()
    blocks = []
    for y in range(-(-m.YSize // bh)):
        for x in range(-(-m.XSize // bw)):
            off = m.GetMetadataItem(f"BLOCK_OFFSET_{x}_{y}", "TIFF")
            size = m.GetMetadataItem(f"BLOCK_SIZE_{x}_{y}", "TIFF")
            blocks.append([None if off is None else int(off), None if size is None else int(size)])
    levels.append({"block": [bw, bh], "blocks": blocks})
print(json.dumps(levels))
"""


def pixel_values(name: str) -> dict:
    """Every sample GDAL reads, per band, for the image and each overview.

    Floating-point samples are their IEEE 754 bits as unsigned integers, so
    the JSON round trip is exact; integers are themselves.
    """
    import numpy as np  # noqa: PLC0415 (only the oracle half needs it)
    import rasterio  # noqa: PLC0415

    open_raster = rasterio.open
    path = FIXTURES / f"{name}.tif"
    with open_raster(path) as src:
        overview_count = len(src.overviews(1))
    levels = []
    for level in [None, *range(overview_count)]:
        kwargs = {} if level is None else {"overview_level": level}
        with rasterio.Env(GDAL_PAM_ENABLED="NO"), open_raster(path, **kwargs) as src:
            bands = []
            for bidx in src.indexes:
                data = src.read(bidx)
                if data.dtype == np.float32:
                    data = data.view(np.uint32)
                elif data.dtype == np.float64:
                    data = data.view(np.uint64)
                bands.append([int(v) for v in data.ravel()])
            levels.append({
                "overview": level,
                "size": [src.width, src.height],
                "type": src.dtypes[0],
                "bands": bands,
            })
    return {
        "oracle": f"rasterio {RASTERIO_VERSION}, GDAL {GDAL_VERSION}, DatasetReader.read",
        "encoding": "row by row; float32 and float64 as their IEEE 754 bits",
        "levels": levels,
    }


HAND = FIXTURES / "hand"


def hand_tiff(ifds: list[list[tuple[int, int, list]]], blobs: list[bytes]) -> bytes:
    """A little-endian classic TIFF: the blobs after the header, then the IFDs
    in a chain. An entry is (tag, type, values); type 2 (ASCII) takes one
    `bytes`, 3 and 4 integers, and an integer value ("blob", i) is blob i's
    offset."""
    out = bytearray(b"II*\0\0\0\0\0")
    at = []
    for blob in blobs:
        at.append(len(out))
        out += blob
        if len(out) % 2:
            out += b"\0"
    link = 4
    for entries in ifds:
        here = len(out)
        out[link:link + 4] = here.to_bytes(4, "little")
        entries = sorted(entries, key=lambda e: e[0])
        extra_at = here + 2 + 12 * len(entries) + 4
        extra = bytearray()
        packed = []
        for tag, kind, values in entries:
            if kind == 2:
                payload, count = values[0], len(values[0])
            else:
                size = {3: 2, 4: 4}[kind]
                values = [at[v[1]] if isinstance(v, tuple) else v for v in values]
                payload = b"".join(v.to_bytes(size, "little") for v in values)
                count = len(values)
            if len(payload) <= 4:
                field = payload.ljust(4, b"\0")
            else:
                field = (extra_at + len(extra)).to_bytes(4, "little")
                extra += payload
                if len(extra) % 2:
                    extra += b"\0"
            packed.append(tag.to_bytes(2, "little") + kind.to_bytes(2, "little")
                          + count.to_bytes(4, "little") + field)
        out += len(entries).to_bytes(2, "little") + b"".join(packed)
        link = len(out)
        out += b"\0\0\0\0" + extra
    return bytes(out)


def hand_image(width: int, bits: int, fmt: int, compression: int, predictor: int,
               blob: int, count: int, *, bands: int = 1) -> list[tuple[int, int, list]]:
    """One row in one strip, stored as blob `blob` of `count` bytes."""
    return [
        (256, 4, [width]), (257, 4, [1]), (258, 3, [bits] * bands), (259, 3, [compression]),
        (262, 3, [1]), (273, 4, [("blob", blob)]), (277, 3, [bands]), (278, 4, [1]),
        (279, 4, [count]), (284, 3, [1]), (317, 3, [predictor]), (339, 3, [fmt] * bands),
    ]


def predictor_ignored() -> bytes:
    """A predictor where libtiff applies none: GDAL reads the samples as stored.

    One IFD each: Float64 with horizontal differencing, two UInt16 bands with
    differencing at a stride of two, the floating-point predictor on Int16
    and on Byte, all uncompressed; and Byte with differencing under PackBits.
    """
    f64 = b"".join(x.to_bytes(8, "little") for x in [0x3FF0000000000000, 0, 0])  # 1.0, 0, 0
    u16 = b"".join(x.to_bytes(2, "little") for x in [1, 1000, 1, 1000, 65533, 63539])
    i16 = b"".join(x.to_bytes(2, "little", signed=True) for x in [-5, 7, 100])
    u8 = bytes([9, 3, 250])
    packbits = bytes([3, 1, 2, 3, 4])  # a literal run of four bytes
    blobs = [f64, u16, i16, u8, packbits]
    ifds = [
        hand_image(3, 64, 3, 1, 2, 0, len(f64)),
        hand_image(3, 16, 1, 1, 2, 1, len(u16), bands=2),
        hand_image(3, 16, 2, 1, 3, 2, len(i16)),
        hand_image(3, 8, 1, 1, 3, 3, len(u8)),
        hand_image(4, 8, 1, 32773, 2, 4, len(packbits)),
    ]
    return hand_tiff(ifds, blobs)


# (bits, SampleFormat, GDAL_NODATA text) for each IFD of `nodata_casts`:
# values a sample type can't hold as written, which GDAL casts when it fills
# an unwritten block.
NODATA_CASTS = [
    (8, 1, "2.5"), (8, 1, "-2.5"), (8, 1, "300"), (8, 1, "nan"), (8, 1, "1e3x"),
    (8, 2, "-2.5"), (8, 2, "127.5"), (8, 2, "-200"),
    (16, 1, "65535.5"), (16, 1, "-1"), (16, 2, "-32768.5"), (16, 2, "nan"),
    (32, 1, "4294967296"), (32, 1, "0.5"), (32, 2, "2147483648"), (32, 2, "-2.5"),
    (64, 1, "18446744073709551615"), (64, 1, "-1"), (64, 1, "1.9"),
    (64, 2, "9223372036854775807"), (64, 2, "-9223372036854775809"), (64, 2, "1e3"),
    (64, 2, " -42"),
    (32, 3, "1e40"), (32, 3, "-1e40"), (32, 3, "3.4028235e38"), (32, 3, "nan"),
    (32, 3, "0.1"), (32, 3, "1e-50"),
    (64, 3, "1e308"), (64, 3, "-inf"), (64, 3, "0.1"),
]


def nodata_casts() -> bytes:
    """A 2 x 2 image per case, in two strips that were never written."""
    ifds = []
    for bits, fmt, text in NODATA_CASTS:
        ifds.append([
            (256, 4, [2]), (257, 4, [2]), (258, 3, [bits]), (262, 3, [1]),
            (273, 4, [0, 0]), (278, 4, [1]), (279, 4, [0, 0]), (339, 3, [fmt]),
            (42113, 2, [text.encode() + b"\0"]),
        ])
    return hand_tiff(ifds, [])


def nodata_fractional() -> bytes:
    """Two one-row images whose GDAL_NODATA their type can't hold as written.

    An Int16 row with -9999.5, and a Float32 row with -9999.9. GDAL never
    writes either: it refuses a fractional no-data on an integer band ("it
    cannot be represented on its data type") and writes a Float32 band's
    as the float it holds ("-9999.900390625"). But other writers do, and
    GDAL reads both, filling an unwritten block with the cast value: -10000,
    and -9999.900390625. Each row holds that cast value, a near miss, and
    data.
    """
    i16 = b"".join(x.to_bytes(2, "little", signed=True) for x in [-10000, 5, -9999, 7])
    f32 = struct.pack("<4f", -9999.9, 1.5, -9999.0, 7.25)
    blobs = [i16, f32]
    ifds = []
    for blob, (bits, fmt, text) in enumerate([(16, 2, b"-9999.5"), (32, 3, b"-9999.9")]):
        ifds.append([
            (256, 4, [4]), (257, 4, [1]), (258, 3, [bits]), (262, 3, [1]),
            (273, 4, [("blob", blob)]), (278, 4, [1]), (279, 4, [len(blobs[blob])]),
            (339, 3, [fmt]), (42113, 2, [text + b"\0"]),
        ])
    return hand_tiff(ifds, blobs)


HAND_FILES = {
    "predictor_ignored": predictor_ignored,
    "nodata_casts": nodata_casts,
    "nodata_fractional": nodata_fractional,
}


def ifd_values(path: Path) -> dict:
    """Every sample GDAL reads from each IFD of a hand-built file."""
    import numpy as np  # noqa: PLC0415
    import rasterio  # noqa: PLC0415

    open_raster = rasterio.open
    ifds = []
    index = 1
    while True:
        try:
            with rasterio.Env(GDAL_PAM_ENABLED="NO"), open_raster(f"GTIFF_DIR:{index}:{path}") as src:
                bands = []
                for bidx in src.indexes:
                    data = src.read(bidx)
                    if data.dtype == np.float32:
                        data = data.view(np.uint32)
                    elif data.dtype == np.float64:
                        data = data.view(np.uint64)
                    bands.append([int(v) for v in data.ravel()])
                ifds.append({"size": [src.width, src.height], "type": src.dtypes[0], "bands": bands})
        except rasterio.errors.RasterioIOError:
            break
        index += 1
    return {
        "oracle": f"rasterio {RASTERIO_VERSION}, GDAL {GDAL_VERSION}, DatasetReader.read of GTIFF_DIR:n:",
        "encoding": "row by row; float32 and float64 as their IEEE 754 bits",
        "ifds": ifds,
    }


def build_hand() -> None:
    HAND.mkdir(exist_ok=True)
    for name, make in HAND_FILES.items():
        path = HAND / f"{name}.tif"
        path.write_bytes(make())
        values = json.dumps(ifd_values(path), sort_keys=True, separators=(",", ":"))
        (HAND / f"{name}.values.ref.json").write_text(values + "\n", encoding="utf-8")
        print(f"hand/{name}.tif  {path.stat().st_size} bytes")


def mask_addresses(name: str) -> list:
    """Per level, the internal mask's block grid and addresses, or None."""
    return json.loads(gdal("python3", "-c", MASK_SCRIPT, f"{name}.tif", config=False))


def main() -> None:
    if sys.argv[1:] == ["--hand"]:
        build_hand()
        return
    if shutil.which("docker") is None:
        sys.exit("docker is required: the GDAL command-line tools come from the pinned image")
    fetch_source()
    FIXTURES.mkdir(parents=True, exist_ok=True)
    version = subprocess.run(
        ["docker", "run", "--rm", GDAL_IMAGE, "gdalinfo", "--version"],
        check=True, capture_output=True, text=True, encoding="utf-8",
    ).stdout
    if not version.startswith(f"GDAL {GDAL_VERSION} "):
        sys.exit(f"{GDAL_IMAGE} reports {version!r}")
    if sys.argv[1:] == ["--arrays"]:
        build_arrays_only()
        return
    if sys.argv[1:] == ["--masks"]:
        build_masks_only()
        return

    crop = "_crop.tif"
    gdal("gdal_translate", "-q", "-srcwin", *SRCWIN, f"/src/{SOURCE_NAME}", crop)
    try:
        names = []
        for name, extra in VARIANTS.items():
            out = f"{name}.tif"
            gdal("gdal_translate", "-q", *extra, crop, out)
            if name in ADDO:
                gdal("gdaladdo", "-q", "-r", "nearest", out, *ADDO[name])
            names.append(name)
        (FIXTURES / "_palette.vrt").write_text(palette_vrt(), encoding="utf-8")
        try:
            gdal("gdal_translate", "-q", "-co", "COMPRESS=LZW", "_palette.vrt", f"{PALETTE_NAME}.tif")
        finally:
            (FIXTURES / "_palette.vrt").unlink()
        names.append(PALETTE_NAME)
        (FIXTURES / "_bands.vrt").write_text(bands_vrt(), encoding="utf-8")
        try:
            for name, extra in MULTIBAND.items():
                gdal("gdal_translate", "-q", "-a_nodata", "none", *extra, "_bands.vrt", f"{name}.tif")
                names.append(name)
        finally:
            (FIXTURES / "_bands.vrt").unlink()
        names += build_arrays(crop)
    finally:
        (FIXTURES / crop).unlink()
    # After the matrix: built from its `strips_le_f32.tif`.
    names += build_masks()

    for name in names:
        write_oracles(name)
        size = (FIXTURES / f"{name}.tif").stat().st_size
        print(f"{name}.tif  {size} bytes")
    for name in LOCATIONS:
        write_json(FIXTURES / f"{name}.locations.ref.json", locations(name))
    cog_layouts()
    build_hand()
    # gdalinfo never writes a sidecar without -stats, but fail loudly if one appears.
    stray = sorted(p.name for p in FIXTURES.rglob("*.aux.xml"))
    if stray:
        sys.exit(f"unexpected sidecars: {stray}")


if __name__ == "__main__":
    main()
