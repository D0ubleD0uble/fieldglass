//! The GRIB decode behind kerchunk's `grib` codec (#2065).
//!
//! A kerchunk reference made by `scan_grib` describes each GRIB message as a
//! Zarr array whose one chunk is the message. `fieldglass-zarr` parses the
//! codec but reads no GRIB, since no format crate depends on another
//! (ADR-0010 decision 6), so it is handed this: the decode `Session` itself
//! uses for a GRIB message, over the bytes of the one chunk.
//!
//! What a chunk decodes to is the `(Nj, Ni)` array kerchunk declares, which
//! is the message's own raster ([`Grib2Reader::decode_message_raster`] and
//! its GRIB1 twin): rows and points in the order the message scans them, and
//! a message that stores columns read back into rows. kerchunk reshapes
//! eccodes' `values`, which leaves such a message's columns in rows, so there
//! the two differ, and this follows the array's declared shape. The
//! coordinates kerchunk asks for with `var` `"latitude"` and `"longitude"`
//! come from the grid's geometry at each of those points.
//!
//! [`Grib2Reader::decode_message_raster`]: fieldglass_grib2::Grib2Reader::decode_message_raster

use fieldglass_core::{FieldglassError, Format, GridGeometry, detect_from_bytes};
use fieldglass_zarr::{GribDecode, GribOutput};

/// The one decoder every store a session opens is given.
pub(super) static KERCHUNK_GRIB: KerchunkGrib = KerchunkGrib;

/// [`GribDecode`] over this build's GRIB readers.
#[derive(Debug)]
pub(super) struct KerchunkGrib;

/// A decoded raster and the grid it lies on.
struct Decoded {
    values: Vec<Option<f64>>,
    geometry: Option<GridGeometry>,
    reduced: bool,
}

impl GribDecode for KerchunkGrib {
    fn decode(
        &self,
        message: &[u8],
        output: GribOutput,
    ) -> Result<Vec<Option<f64>>, FieldglassError> {
        let decoded = match detect_from_bytes(message) {
            #[cfg(feature = "grib1")]
            Format::Grib1 => grib1(message, output)?,
            #[cfg(feature = "grib2")]
            Format::Grib2 => grib2(message, output)?,
            #[cfg(not(feature = "grib1"))]
            Format::Grib1 => return Err(no_reader("GRIB1")),
            #[cfg(not(feature = "grib2"))]
            Format::Grib2 => return Err(no_reader("GRIB2")),
            _ => {
                return Err(FieldglassError::Parse(
                    "this chunk of kerchunk's `grib` codec does not begin with a GRIB \
                     message, so the reference points at the wrong bytes"
                        .to_string(),
                ));
            }
        };
        // A reduced grid's rows differ in length, so its stored points are
        // no rectangle, and the raster above widened them. kerchunk declares
        // `(Ny, Nx)`, which such a grid does not state; the widened raster
        // is not what the chunk holds.
        if decoded.reduced {
            return Err(FieldglassError::UnsupportedSection(
                "this chunk of kerchunk's `grib` codec is a reduced grid, whose rows \
                 differ in length, so it is not the rectangle the array declares"
                    .to_string(),
            ));
        }
        match output {
            GribOutput::Values => Ok(decoded.values),
            GribOutput::Latitudes | GribOutput::Longitudes => {
                coordinates(decoded.geometry.as_ref(), output)
            }
            // `GribOutput` is this workspace's own and grows only with a
            // decode here to match.
            _ => Err(FieldglassError::UnsupportedSection(format!(
                "kerchunk's `grib` codec asks for {output:?}, which is not decoded"
            ))),
        }
    }
}

/// A message of an edition this build has no reader for.
#[cfg(not(all(feature = "grib1", feature = "grib2")))]
fn no_reader(edition: &str) -> FieldglassError {
    FieldglassError::UnsupportedSection(format!(
        "this chunk of kerchunk's `grib` codec is a {edition} message, and this build of \
         fieldglass has no reader for that edition"
    ))
}

/// The latitude or longitude of every point of the raster, row by row.
fn coordinates(
    geometry: Option<&GridGeometry>,
    output: GribOutput,
) -> Result<Vec<Option<f64>>, FieldglassError> {
    let unplaced = || {
        FieldglassError::UnsupportedSection(
            "kerchunk's `grib` codec asks for this message's coordinates, and its grid is \
             not one this build can place"
                .to_string(),
        )
    };
    let geometry = geometry.ok_or_else(unplaced)?;
    let (ni, nj) = geometry.dims().ok_or_else(unplaced)?;
    let forward = geometry.forward_at();
    let latitude = matches!(output, GribOutput::Latitudes);
    let mut out = Vec::with_capacity(fieldglass_core::array::field_element_count(&[
        u64::from(ni),
        u64::from(nj),
    ])?);
    for j in 0..nj {
        for i in 0..ni {
            out.push(forward(i, j).map(|(lat, lon)| if latitude { lat } else { lon }));
        }
    }
    Ok(out)
}

/// Refuse anything but one whole message of one field: the chunk is the
/// message, as kerchunk splits a file into them.
fn one_message(message: &[u8], total_length: u64, fields: usize) -> Result<(), FieldglassError> {
    if total_length != message.len() as u64 {
        return Err(FieldglassError::Parse(format!(
            "this chunk of kerchunk's `grib` codec is {} bytes, and the GRIB message it \
             begins with states {total_length}, so the reference's range is not the message",
            message.len()
        )));
    }
    if fields != 1 {
        return Err(FieldglassError::UnsupportedSection(format!(
            "this chunk of kerchunk's `grib` codec is a GRIB2 message of {fields} fields, \
             and the codec names none of them"
        )));
    }
    Ok(())
}

#[cfg(feature = "grib2")]
fn grib2(message: &[u8], output: GribOutput) -> Result<Decoded, FieldglassError> {
    let reader = fieldglass_grib2::Grib2Reader::from_message_at(message.to_vec(), 0)?;
    let first = reader
        .message(0)
        .ok_or_else(|| FieldglassError::Parse("the GRIB2 message holds no field".to_string()))?;
    one_message(message, first.is().total_length, reader.message_count())?;
    let gds = first.gds();
    let geometry = GridGeometry::from(gds);
    let reduced = gds.points_per_row().is_some();
    // Coordinates need the grid, not the values: a field whose packing this
    // build does not decode still has a grid to place.
    let values = match output {
        GribOutput::Values if !reduced => reader.decode_message_raster(0)?,
        _ => Vec::new(),
    };
    Ok(Decoded {
        values,
        geometry: Some(geometry),
        reduced,
    })
}

#[cfg(feature = "grib1")]
fn grib1(message: &[u8], output: GribOutput) -> Result<Decoded, FieldglassError> {
    let reader = fieldglass_grib1::Grib1Reader::from_message_at(message.to_vec(), 0)?;
    let first = reader
        .messages()
        .first()
        .ok_or_else(|| FieldglassError::Parse("the GRIB1 message holds nothing".to_string()))?;
    one_message(message, u64::from(first.is().total_length), 1)?;
    let gds = first.gds();
    let reduced = gds.is_some_and(|gds| gds.points_per_row().is_some());
    let values = match output {
        GribOutput::Values if !reduced => reader.decode_message_raster(0)?,
        _ => Vec::new(),
    };
    Ok(Decoded {
        values,
        geometry: gds.map(GridGeometry::from),
        reduced,
    })
}
