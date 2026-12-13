//! A consumer of `fieldglass-grib2` alone can place an error (#2034): the
//! crate re-exports `FieldglassErrorLocation` next to `FieldglassError`, so
//! `FieldglassError::at` needs no `fieldglass-core` line of its own.

use fieldglass_grib2::{FieldglassError, FieldglassErrorLocation};

#[test]
fn the_reader_error_location_is_nameable_from_this_crate() {
    let e = FieldglassError::Parse("bad".into()).at(FieldglassErrorLocation::message(1));
    assert_eq!(e.location(), Some(&FieldglassErrorLocation::message(1)));
}
