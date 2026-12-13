# 0021 — A GeoTIFF cell is masked by every mask the file states

**Status:** Accepted (owner, 2026-12-13), all four decisions. #1980. Written
2026-12-12; the two departures from GDAL below were first the
orchestrator's calls on the review of the GeoTIFF session PR.

## Context

`fieldglass-geotiff` presents each GeoTIFF image as an array, and its
physical read masks cells that hold no data. A TIFF can say a cell holds no
data three ways:

- the no-data value, GDAL's `GDAL_NODATA` tag (42113);
- an internal mask: a mask IFD (`NewSubfileType` 4,
  `PhotometricInterpretation` 4) of the image's size, one sample per pixel
  or one per band, 0 where the cell is invalid;
- an alpha sample, one whose `ExtraSamples` (338) entry is 1 (associated)
  or 2 (unassociated), 0 where the cell is transparent.

GDAL is the reference reader. Its mask band (`GetMaskBand`) follows only one
of these, in the order internal mask, no-data, alpha, and it takes an alpha
band only as the last band of a 2- or 4-band image (`GetMaskFlags` in
`gcore/gdalrasterband.cpp`). The reader matches GDAL everywhere else: a cell
is invalid where the mask sample is 0, partial alpha keeps its value, an
unwritten mask block reads as 0, mask samples of up to 8 bits are read as
libtiff packs them, and `FillOrder` 2 is reversed before decompression as
libtiff reverses it. Two cases differ.

The evidence, all with GDAL 3.12.2 in the pinned Docker image, committed in
`crates/fieldglass-geotiff/tests/fixtures/masks/` with each file's oracle:

- **`union_f32.tif`**, written by GDAL: Float32 -9999, 1, 2, 3, no-data
  -9999, internal mask 255, 255, 0, 255. `GetMaskBand()` gives 255, 255, 0,
  255 (flags 2): the -9999 cell is valid. `ComputeStatistics(False)` gives
  min 1, max 3, mean 2, standard deviation 1, the statistics of cells 1 and
  3 alone: GDAL's own statistics leave out both the no-data cell and the
  masked one.
- **`alpha_three_band.tif`**, written by GDAL with `PHOTOMETRIC=MINISBLACK`
  and `ALPHA=YES`: three Byte bands, `ExtraSamples` 2, 0. GDAL's color
  interpretation for band 2 is Alpha, yet every band's mask flags are 1
  (all valid), and the cells whose alpha is 0 are not masked.

## Decision

1. **A cell is masked when any of the three hides it.** A file that states
   a no-data value says those cells hold none, whatever a mask also says;
   GDAL's statistics agree. A file GDAL writes states one source, or two
   that agree, so the two readings differ only on a file another writer
   made, or one written with both on purpose.
2. **Alpha is what `ExtraSamples` names, on any number of bands.** TIFF 6.0
   defines entries 1 and 2 as alpha; GDAL's 2-or-4-band rule is a heuristic
   in its mask band, and GDAL itself calls band 2 of the three-band file
   Alpha. The first alpha sample masks.
3. **Every alpha sample is off the `band` axis.** The axis holds the data
   bands only, in file order. On a file with alpha before the last band, a
   band index here is not GDAL's band number less one: in
   `alpha_three_band.tif`, band 1 is GDAL's band 3. A raw read leaves alpha
   out too.
4. **A mask the build can't read makes the image undecodable.** An image
   whose internal mask is in a compression this crate does not decode
   (CCITT Group 4, say, or Deflate without the `codecs` feature), or whose
   predictor or sample size it does not read, is listed by `undecodable`
   with the mask's refusal, which every physical read gives (#1061). Its
   raw samples still read.

## Consequences

- Each departure is a known divergence in the fixtures' `NOTICE.md`, with a
  test that reads GDAL's oracle and the reader's answer side by side
  (`tests/mask_cases.rs`:
  `no_data_and_an_internal_mask_both_mask_where_gdals_mask_band_follows_one`
  and `alpha_named_by_extra_samples_masks_whatever_the_band_count`).
- A host that compares band numbers with GDAL's must map them on a file
  with alpha. `GeoTiffArrays`'s documentation says so.
- Following GDAL's mask band exactly later would change which cells a read
  masks, and the band axis of alpha files: a behavior change for the next
  minor, not a patch.

## Note: a `Float16` band's no-data (#2064)

Decision 1 also covers a no-data value a `Float16` band can't hold. GDAL
3.12's mask band works on a `Float16` band in single precision
(`GetWorkDataType` in `gcore/gdalnodatamaskband.cpp`, v3.12.2 lines
120-124, maps `GDT_Float16` to `GDT_Float32`) and compares each sample with
the no-data as a float. With CHIRPS's -9999, which no half equals, it hides
none of the 1068 sea cells of `tiles_be_f16_deflate_pred3.tif`, which GDAL
stored as -10000, the nearest half. `ComputeStatistics` leaves them out
(minimum 225.5). The reader masks the no-data rounded to a half as IEEE 754
rounds it, -10000 here, and lists that repair on tag 42113. The counts, for
GDAL 3.12.2 and 3.12.3, are in
`crates/fieldglass-geotiff/tests/fixtures/divergence/f16_gdal_overflow.gdal_evidence.ref.json`
(`mask_band`), read by `gdal_writes_an_infinity_where_ieee_rounds_to_the_largest_half`
in `tests/arrays.rs`.

One no-data range differs in what GDAL stores, not only in what it masks:
GDAL writes a double strictly between 65504 and 65520, of either sign, as
an infinity, in data and in an unwritten block's fill, where IEEE 754
rounds it to ±65504. With no-data 65519 the reader masks 65504, and the
infinities GDAL wrote stay unmasked. The same evidence file records it.
