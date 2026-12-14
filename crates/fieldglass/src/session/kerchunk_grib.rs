//! The GRIB decode behind kerchunk's `grib` codec (#2065).
//!
//! A kerchunk reference made by `scan_grib` describes each GRIB message as a
//! Zarr array whose one chunk is the message. `fieldglass-zarr` parses the
//! codec but reads no GRIB, since no format crate depends on another
//! (ADR-0010 decision 6), so it is handed this: the decode `Session` itself
//! uses for a GRIB message, over the bytes of the one chunk.
//!
//! What a chunk decodes to is the `(Nj, Ni)` array kerchunk declares, which
//! is the message's own raster (`Grib2Reader::decode_message_raster` and
//! its GRIB1 twin): rows and points in the order the message scans them, and
//! a message that stores columns read back into rows. kerchunk reshapes
//! eccodes' `values`, which leaves such a message's columns in rows, so there
//! the two differ, and this follows the array's declared shape. The
//! coordinates kerchunk asks for with `var` `"latitude"` and `"longitude"`
//! come from the grid's geometry at each of those points.
//!
//! The grid the message states is checked against the one the array
//! declares before anything is decoded: a chunk of a few hundred bytes can
//! state a grid of millions of points, which is what a decode would
//! allocate for.

use fieldglass_core::{FieldglassError, Format, GridGeometry, detect_from_bytes};
use fieldglass_zarr::{GribDecode, GribDecoded, GribOutput, GribRequest};

/// [`GribDecode`] over this build's GRIB readers. Holds nothing, so every
/// store a session opens can share one.
#[derive(Debug)]
pub(super) struct KerchunkGrib;

impl GribDecode for KerchunkGrib {
    fn decode(&self, request: GribRequest<'_>) -> Result<GribDecoded, FieldglassError> {
        match detect_from_bytes(request.message()) {
            #[cfg(feature = "grib1")]
            Format::Grib1 => grib1(request),
            #[cfg(feature = "grib2")]
            Format::Grib2 => grib2(request),
            #[cfg(not(feature = "grib1"))]
            Format::Grib1 => Err(no_reader("GRIB1")),
            #[cfg(not(feature = "grib2"))]
            Format::Grib2 => Err(no_reader("GRIB2")),
            _ => Err(FieldglassError::Parse(
                "this chunk of kerchunk's `grib` codec does not begin with a GRIB \
                 message, so the reference points at the wrong bytes"
                    .to_string(),
            )),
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

/// The grid a message states, as `(Ni, Nj)`, checked against the one the
/// array declares before anything is decoded. `points` is the count the
/// message states besides, where its edition states one.
fn requested_grid(
    request: &GribRequest<'_>,
    reduced: bool,
    dimensions: Option<(u32, u32)>,
    points: Option<u64>,
) -> Result<(u32, u32), FieldglassError> {
    // A reduced grid's rows differ in length, so its stored points are no
    // rectangle. kerchunk declares `(Ny, Nx)`, which such a grid does not
    // state.
    if reduced {
        return Err(FieldglassError::UnsupportedSection(
            "this chunk of kerchunk's `grib` codec is a reduced grid, whose rows differ \
             in length, so it is not the rectangle the array declares"
                .to_string(),
        ));
    }
    let (ni, nj) = dimensions.ok_or_else(|| {
        FieldglassError::UnsupportedSection(
            "this chunk of kerchunk's `grib` codec is a message whose grid states no rows \
             and columns, so it is not the rectangle the array declares"
                .to_string(),
        )
    })?;
    let (rows, columns) = request.shape();
    if (nj as usize, ni as usize) != (rows, columns) {
        return Err(FieldglassError::Parse(format!(
            "this chunk of kerchunk's `grib` codec is a message whose grid is {nj} rows by \
             {ni} columns, and the array declares {rows} by {columns}"
        )));
    }
    if let Some(points) = points
        && points != u64::from(ni) * u64::from(nj)
    {
        return Err(FieldglassError::Parse(format!(
            "this chunk of kerchunk's `grib` codec is a message that states {points} \
             points on a grid of {nj} rows by {ni} columns"
        )));
    }
    Ok((ni, nj))
}

/// The latitude or longitude of every point of an `ni` by `nj` raster, row by
/// row.
fn coordinates(
    geometry: Option<GridGeometry>,
    output: GribOutput,
    (ni, nj): (u32, u32),
) -> Result<Vec<Option<f64>>, FieldglassError> {
    let placed = geometry.filter(|geometry| geometry.dims() == Some((ni, nj)));
    let geometry = placed.ok_or_else(|| {
        FieldglassError::UnsupportedSection(
            "kerchunk's `grib` codec asks for this message's coordinates, and its grid is \
             not one this build can place"
                .to_string(),
        )
    })?;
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

/// What a message decodes to, once its grid is the requested one: its
/// raster, or a coordinate of it.
fn decoded(
    output: GribOutput,
    (ni, nj): (u32, u32),
    raster: impl FnOnce() -> Result<Vec<Option<f64>>, FieldglassError>,
    geometry: impl FnOnce() -> Option<GridGeometry>,
) -> Result<GribDecoded, FieldglassError> {
    let values = match output {
        GribOutput::Values => raster()?,
        GribOutput::Latitudes | GribOutput::Longitudes => {
            coordinates(geometry(), output, (ni, nj))?
        }
        // `GribOutput` is this workspace's own and grows only with a decode
        // here to match.
        _ => {
            return Err(FieldglassError::UnsupportedSection(format!(
                "kerchunk's `grib` codec asks for {output:?}, which is not decoded"
            )));
        }
    };
    Ok(GribDecoded::new(values, nj as usize, ni as usize))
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
    // kerchunk reads the first field of such a message and drops the rest;
    // which one is meant is not stated, so it is refused here (#2065).
    if fields != 1 {
        return Err(FieldglassError::UnsupportedSection(format!(
            "this chunk of kerchunk's `grib` codec is a GRIB2 message of {fields} fields, \
             and the codec names none of them"
        )));
    }
    Ok(())
}

#[cfg(feature = "grib2")]
fn grib2(request: GribRequest<'_>) -> Result<GribDecoded, FieldglassError> {
    let message = request.message();
    let reader = fieldglass_grib2::Grib2Reader::from_message_at(message.to_vec(), 0)?;
    let first = reader
        .message(0)
        .ok_or_else(|| FieldglassError::Parse("the GRIB2 message holds no field".to_string()))?;
    one_message(message, first.is().total_length, reader.message_count())?;
    let gds = first.gds();
    let grid = requested_grid(
        &request,
        gds.points_per_row().is_some(),
        gds.dimensions(),
        Some(u64::from(gds.num_data_points)),
    )?;
    decoded(
        request.output(),
        grid,
        || reader.decode_message_raster(0),
        || Some(GridGeometry::from(gds)),
    )
}

#[cfg(feature = "grib1")]
fn grib1(request: GribRequest<'_>) -> Result<GribDecoded, FieldglassError> {
    let message = request.message();
    let reader = fieldglass_grib1::Grib1Reader::from_message_at(message.to_vec(), 0)?;
    let first = reader
        .messages()
        .first()
        .ok_or_else(|| FieldglassError::Parse("the GRIB1 message holds nothing".to_string()))?;
    one_message(message, u64::from(first.is().total_length), 1)?;
    let gds = first.gds();
    // GRIB1 states no point count in its grid section; the decode counts
    // from the grid itself, checked here.
    let grid = requested_grid(
        &request,
        gds.is_some_and(|gds| gds.points_per_row().is_some()),
        gds.and_then(|gds| gds.dimensions()),
        None,
    )?;
    decoded(
        request.output(),
        grid,
        || reader.decode_message_raster(0),
        || gds.map(GridGeometry::from),
    )
}
