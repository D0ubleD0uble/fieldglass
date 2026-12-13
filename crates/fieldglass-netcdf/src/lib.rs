//! Reads NetCDF files in pure Rust, both the classic format and NetCDF-4
//! (HDF5): dimensions, variables, attributes and values.
//!
//! It covers the classic layout in all three versions (CDF-1, CDF-2, CDF-5)
//! and the NetCDF-4 / HDF5 layout end to end, and decodes each variable's
//! values into `Vec<Option<f64>>`. The per-module docs have the detail for
//! each layout.
//!
//! Decoding happens in two stages, and you can stop after either.
//! [`NetcdfReader::decode_variable_raw`] returns the numbers as stored, with
//! only the fill and missing values masked. The CF `scale_factor`,
//! `add_offset` and `valid_range` are then applied on top, from the variable's
//! own attributes. You'll nearly always want real units, since GOES, MERRA-2
//! and ERA5 all store packed `int16`, so take
//! [`NetcdfReader::decode_variable_physical`], or
//! [`NetcdfReader::decode_plane`] to pick one 2-D plane out of a variable with
//! more dimensions in the same call. [`NetcdfReader::view`] builds the
//! [`DatasetView`] those need, so you never have to name which layout you
//! opened.
//!
//! The error type every `Result` here returns ([`FieldglassError`]) and the
//! two halves of the byte-access seam ([`ByteRange`], [`ByteSource`]) are
//! re-exported from `fieldglass-core`, so this crate can be the only
//! Fieldglass dependency in your manifest.

#![forbid(unsafe_code)]
pub mod array_source;
pub mod classic;
pub mod geometry;
pub mod hdf5;
pub mod placement;
pub mod projection;
pub mod reader;
mod region;

pub use classic::{Attribute, ClassicHeader, ClassicVersion, Dimension, NcType, Variable};
// The geometry every host and the umbrella consume, so a consumer of this
// crate's `slice_geometry` needs no `fieldglass-core` line of its own (#537).
/// The shared allocation cap this crate's own cap is built from (#707), so a
/// consumer of this crate alone can name the bar every reader is held to
/// without a `fieldglass-core` line of its own.
pub use fieldglass_core::MAX_VARIABLE_ELEMENTS;
/// What a variable lost of its attributes, by name (#1687), as
/// `AttributesNotRead::names` holds it, so a consumer of this crate alone can
/// read it without a `fieldglass-core` line of its own.
pub use fieldglass_core::UnreadAttributeNames;
pub use fieldglass_core::{GridGeometry, Scan};
/// The shape a container states an array it left out in (#709), and the code
/// it gives for why (#1129), so a consumer of this crate alone can read
/// `ArraySource::left_out` without a `fieldglass-core` line of its own.
pub use fieldglass_core::{LeftOut, LeftOutCause};
// The `fieldglass_core` types this crate's own signatures name (#537), so a
// consumer needs no direct dependency on `fieldglass-core` — and cannot
// accidentally take one without `default-features = false`, which would
// re-enable `render` and `fs` across the whole dependency graph.
// `ByteRange` and `ByteSource` are here because `classic::variable_plan` hands
// ranges out and `classic::decode_variable_raw_from` takes a source back:
// the seam is unusable from outside if its two types cannot be named.
pub use fieldglass_core::{ByteRange, ByteSource, FieldglassError, FieldglassErrorLocation};
// What `hdf5::Addressed`'s `ByteSource::identity` returns (#936).
pub use fieldglass_core::SourceIdentity;
pub use geometry::{
    AxisKind, CurvilinearCoords, DatasetView, RenderableVariable, SliceGeometry, VarView,
    corner_and_regularity, detect_axis, extract_plane, synthesize_geometry,
};

/// `fieldglass-core`'s array model, which a [`DatasetView`] is made of (#684).
///
/// Re-exported as a module rather than name by name at the crate root, because
/// two of its names are taken there: [`Attribute`] and [`Dimension`] are the
/// classic header's own records. Under `array::` they read as they do in
/// `fieldglass-core`, and a consumer of this crate alone can still name every
/// type a view hands back.
pub mod array {
    pub use fieldglass_core::array::{
        ArrayDescription, ArraySource, Attribute, AttributeValue, Dimension, ElementType, Group,
    };
}
pub use array_source::{NetcdfArrays, presented_name};
pub use hdf5::attribute::{
    Hdf5Attribute, RawAttribute, UnreadAttributes, list_attributes, list_attributes_with_unread,
    raw_attribute,
};
pub use hdf5::dataset::{DatasetShape, describe as describe_dataset};
pub use hdf5::dataspace::Dataspace;
pub use hdf5::datatype::{ByteOrder, Datatype, DatatypeClass};
pub use hdf5::dimensions::{
    AttributesNotRead, DimensionInfo, Hdf5Metadata, UnsupportedVariable, VariableInfo,
    resolve as resolve_hdf5_metadata,
};
pub use hdf5::group::{ChildKind, GroupChild, list_all_children, list_root_children};
pub use hdf5::object_header::{HeaderMessage, ObjectHeader};
pub use hdf5::{Hdf5Probe, root_group_address};
pub use projection::{
    GeostationaryGrid, WRF_EARTH_RADIUS_M, WrfLambertGrid, WrfLatLonGrid, WrfMapProj,
    WrfMercatorGrid, WrfPolarStereoGrid, apply_scale_offset, cf_scale_offset,
    resolve_cf_geostationary, resolve_wrf_lambert, resolve_wrf_latlon, resolve_wrf_mercator,
    resolve_wrf_polar_stereo, unpack_cf_data, wrf_map_proj,
};
pub use reader::{NetcdfBacking, NetcdfReader};

/// Compiles and runs the README's usage snippet as a doc test, so the crate's
/// crates.io front page cannot drift from the API it describes (#539).
///
/// `#[cfg(doctest)]` is what keeps this out of every other build: rustdoc sets
/// it when it collects doc tests and nothing else does, so the type itself is
/// never compiled into the library.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeSnippet;
