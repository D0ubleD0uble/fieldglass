//! A host that depends on `fieldglass` alone can place a reader's error (#2034).
//!
//! `FieldglassError::at` takes the reader's location type, so the umbrella has
//! to re-export it next to `FieldglassError`. The umbrella's own wire type
//! keeps the name `ErrorLocation`; this one is `FieldglassErrorLocation`.
//! This file names nothing from `fieldglass-core`.

use fieldglass::{FieldglassError, FieldglassErrorLocation};

#[test]
fn a_source_author_places_an_error_with_the_umbrella_alone() {
    let e =
        FieldglassError::Parse("bad".into()).at(fieldglass::FieldglassErrorLocation::message(1));
    let at: &FieldglassErrorLocation = e.location().expect("the error was placed");
    assert_eq!(at, &FieldglassErrorLocation::message(1));
}

/// The placed error converts to the wire error with its place intact.
#[test]
fn the_placed_error_reaches_the_wire_location() {
    let e =
        FieldglassError::Parse("bad".into()).at(FieldglassErrorLocation::message(1).at_offset(40));
    let wire = fieldglass::Error::from(e);
    let loc = wire.location().expect("a location");
    assert_eq!(loc.message_index, Some(1));
    assert_eq!(loc.byte_offset, Some(40));
}
