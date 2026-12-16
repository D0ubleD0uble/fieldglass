# Sample file provenance

## `ersst_v5_2023_sst.nc`

The file the Get Started walkthrough opens (Fieldglass: Open Sample File). It
is sea surface temperature for four months of 2023 (January, April, July and
October) on a 2° global grid: NOAA's Extended Reconstructed Sea Surface
Temperature, version 5 (ERSST v5).

- Source: the monthly files `ersst.v5.202301.nc`, `ersst.v5.202304.nc`,
  `ersst.v5.202307.nc` and `ersst.v5.202310.nc` from
  <https://www.ncei.noaa.gov/pub/data/cmb/ersst/v5/netcdf/>, fetched on
  2026-12-16.
- DOI: <https://doi.org/10.7289/V5T72FNM>
- Reference: Huang, B., et al. (2017), *Extended Reconstructed Sea Surface
  Temperature, Version 5 (ERSSTv5): Upgrades, Validations, and
  Intercomparisons*, J. Climate, 30, 8179–8205.
- License: a work of the U.S. Government, in the public domain. Each source
  file's `license` attribute reads "No constraints on data access or use".
  Attribution: NOAA/NCEI.

Built by `tools/build_extension_sample.py`, which joins the four months' `sst`
fields along `time` into one NetCDF-4 file. The values are unchanged. The
source's singleton `lev` axis (0.2 m) and the identity `scale_factor` and
`add_offset` are dropped, and the anomaly field `ssta` is left out. Running the
script again gives the same bytes.

Size: 146,344 bytes, SHA-256
`e18e1177408fa17050162074038130200b73192619d63b4097ac9c297d2b23f8`.

The same product's January 1870 file is a test fixture,
`crates/fieldglass-netcdf/tests/fixtures/ersst_v5_187001_cdf1.nc`.
