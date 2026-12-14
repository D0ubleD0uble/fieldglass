# Architecture — Level 3: composition (per format)

Each GRIB reader parses a file into messages, each holding its sections. Where
a section's layout depends on a type code, the message carries a template enum
and the variant in hand is the one the code selected. Sections that are large or
optional stay as byte ranges and are decoded only when their values are asked
for, which keeps scanning a file cheap. The NetCDF reader and the N-API
boundary follow the two GRIB messages. A Zarr store's composition isn't drawn.

## GRIB2 message

One `Grib2Message` holds every [WMO section](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/). The grid, product, and
data-representation sections each carry a template enum.

```mermaid
classDiagram
    direction LR
    class Grib2Message {
        +usize message_index
        +u64 byte_offset
        +Option~ByteRange~ lus_range
        +ByteRange bms_range
        +ByteRange ds_range
    }
    class GridDefinitionSection { +GridTemplate template }
    class ProductDefinitionSection { +ProductTemplate template }
    class DataRepresentationSection { +DataRepresentationTemplate template }

    Grib2Message *-- IndicatorSection
    Grib2Message *-- IdentificationSection
    Grib2Message *-- GridDefinitionSection
    Grib2Message *-- ProductDefinitionSection
    Grib2Message *-- DataRepresentationSection
```

Each enum resolves to one concrete template. `GridTemplate` to a projection:

```mermaid
classDiagram
    direction LR
    GridTemplate --> LatLonTemplate
    GridTemplate --> RotatedLatLonTemplate
    GridTemplate --> MercatorTemplate
    GridTemplate --> TransverseMercatorTemplate
    GridTemplate --> PolarStereographicTemplate
    GridTemplate --> LambertTemplate
    GridTemplate --> LambertAzimuthalTemplate
    GridTemplate --> GaussianTemplate
    GridTemplate --> SpaceViewTemplate
    GridTemplate --> SphericalHarmonicTemplate
    GridTemplate --> BiFourierTemplate
```

`ProductTemplate` and `DataRepresentationTemplate` to a product and a packing
(the README "GRIB2 packing modes" table says which of these decode):

```mermaid
classDiagram
    direction LR
    ProductTemplate --> Template40
    ProductTemplate --> Template48
    ProductTemplate --> Template411

    DataRepresentationTemplate --> SimplePackingTemplate
    DataRepresentationTemplate --> MatrixSimplePackingTemplate
    DataRepresentationTemplate --> ComplexPackingTemplate
    DataRepresentationTemplate --> ComplexSpatialDiffTemplate
    DataRepresentationTemplate --> IeeePackingTemplate
    DataRepresentationTemplate --> PngPackingTemplate
    DataRepresentationTemplate --> CcsdsPackingTemplate
    DataRepresentationTemplate --> Jpeg2000PackingTemplate
    DataRepresentationTemplate --> RunLengthPackingTemplate
    DataRepresentationTemplate --> LogPreprocessingPackingTemplate
    DataRepresentationTemplate --> SpectralSimplePackingTemplate
    DataRepresentationTemplate --> SpectralComplexPackingTemplate
    DataRepresentationTemplate --> BiFourierPackingTemplate
    DataRepresentationTemplate --> SecondOrderPackingTemplate
```

## GRIB1 message

Flatter than GRIB2: the [grid description](https://www.nco.ncep.noaa.gov/pmb/docs/on388/section2.html) is optional, and the bitmap and data
sections stay as byte ranges that `Grib1Reader` decodes on request.

```mermaid
classDiagram
    class Grib1Message {
        +usize message_index
        +u64 byte_offset
        +Option~GridDescription~ gds
        +Option~ByteRange~ bms_range
        +ByteRange bds_range
    }
    Grib1Message *-- IndicatorSection
    Grib1Message *-- ProductDefinition
    Grib1Message o-- GridDescription

    GridDescription --> LatLonGrid
    GridDescription --> RotatedLatLonGrid
    GridDescription --> ReducedLatLonGrid
    GridDescription --> GaussianGrid
    GridDescription --> ReducedGaussianGrid
    GridDescription --> PolarStereoGrid
    GridDescription --> LambertGrid
    GridDescription --> SphericalHarmonicGrid
```

## NetCDF reader

One reader over two on-disk layouts. [Classic CDF](https://docs.unidata.ucar.edu/netcdf-c/current/file_format_specifications.html#classic_format_spec) is parsed fully up front. HDF5
([NetCDF-4](https://docs.unidata.ucar.edu/netcdf-c/current/file_format_specifications.html#netcdf_4_spec)) is parsed by a deep walk of the object model (object header →
messages → dataset shape), resolving groups, datasets, dataspaces, datatypes,
the [dimension-scale convention](https://docs.unidata.ucar.edu/netcdf-c/current/file_format_specifications.html#dims_spec), and attributes — including dense attributes held
in a [fractal heap](https://support.hdfgroup.org/documentation/hdf5/latest/_f_m_t3.html#subsec_fmt3_infra_fractalheap) indexed by a [B-tree](https://support.hdfgroup.org/documentation/hdf5/latest/_f_m_t3.html#subsubsec_fmt3_infra_btrees_v2).

```mermaid
classDiagram
    class NetcdfReader { +backing() NetcdfBacking }
    NetcdfReader *-- NetcdfBacking
    NetcdfBacking --> ClassicHeader : Classic
    NetcdfBacking --> Hdf5Probe : Hdf5

    ClassicHeader *-- "many" ClassicDimension
    ClassicHeader *-- "many" ClassicAttribute : global
    ClassicHeader *-- "many" ClassicVariable
    ClassicVariable *-- "many" ClassicAttribute

    NetcdfReader ..> Hdf5Metadata : hdf5_metadata
    Hdf5Metadata *-- "many" Hdf5Dimension
    Hdf5Metadata *-- "many" Hdf5Variable
    Hdf5Metadata *-- "many" Hdf5Attribute : global
    Hdf5Variable *-- "many" Hdf5Attribute
```

## N-API boundary

The addon exports one `Handle`, as the browser module does (#1073). `open(bytes)`
detects the format and `openStore(path)` opens a Zarr directory; either way the
handle holds one container-specific type (a `GribFile`, which is `Grib1File`
or `Grib2File`; a `NetcdfFile`; or the addon's own `ZarrStore`, not
`fieldglass-zarr`'s), and every method dispatches to it. The two GRIB editions
are one type, `GribFile<B>`, whose `bytes` are what an edition keeps beside the
session: GRIB1 its file, for the `setP1` edit, and GRIB2 nothing (#1933). A
GRIB file is a `fieldglass::Session` plus the
value memo the extension's repaint loop needs (ADR-0011), bounded as the Zarr
memo is (#1803); a Zarr store is a `Session` plus a slice memo (#1273); and a
NetCDF file is a Zarr store's handle over its own `Session`, plus the header
reader its `metadata()` page reads (#1807). The session and the reader share
one copy of the bytes. Each also keeps a
`fieldglass::WarpMemo`, the last warp's pixel-to-cell map, so a repaint that
changes only the colors, or the field on the same grid, does not warp again
(#1233), and a probe reads the cell from it (#1313). A probe that map does not
serve keeps the target it was answered on, so the next probe
under the same options does not build it again (#1370). Overlays, contours
and wind arrows read the same plan or kept target rather than building their
own on every call (#1382). Which
messages carry no raster of their own and have to be put on one first
(spectral coefficients, HEALPix pixels) is the `Session`'s answer, not the
handle's.

The map pipeline (`renderGrid`, `probePixel`, `projectContours`, …) takes a
target — a message index, a slice of a variable, or two of either combined — so
one set of calls draws every container.

```mermaid
classDiagram
    class Handle {
        +open(bytes) Handle
        +openStore(path) Handle
        +close()
    }
    class GribFile {
        -B bytes
    }
    class NetcdfFile {
        -NetcdfReader reader
    }
    class ZarrStore {
        -Mutex~SliceMemo~ slices
    }
    Handle *-- GribFile
    Handle *-- NetcdfFile
    Handle *-- ZarrStore
    GribFile *-- Session
    ZarrStore *-- Session
    NetcdfFile *-- ZarrStore
    NetcdfFile *-- NetcdfReader
    Handle ..> DecodedGrid : decode, decodeSlice
    Handle ..> RenderedGrid : renderGrid
    Handle ..> DisplayGrid : decodeDisplay
    Handle ..> VariableInfo : variables
    NetcdfReader ..> DatasetMeta : produces
```

> Note: `IndicatorSection` appears in both the GRIB1 and GRIB2 sections above
> but they are **distinct types**, one per crate (`fieldglass-grib1` and
> `fieldglass-grib2`). The drift guard matches by base name and emits a warning
> about this so it isn't mistaken for a single shared type.
