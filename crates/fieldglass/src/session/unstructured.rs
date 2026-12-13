//! Coordinates for a grid that keeps them outside its messages: GRIB2
//! template 3.101, the general unstructured grid DWD publishes ICON on
//! (ADR-0019, #420).
//!
//! A §3.101 message names its grid by four numbers and states no position.
//! DWD publishes each grid's cell centers as two more messages on the same
//! grid, CLAT and CLON (parameters 0/191/1 and 0/191/2). This module finds
//! them, in the order ADR-0019 D2 gives:
//!
//! 1. CLAT and CLON messages in the session's own file;
//! 2. CLAT and CLON a host hands to [`Session::attach_grid`].
//!
//! A field and its coordinates match when all four numbers agree (D3):
//! `uuidOfHGrid`, `numberOfGridUsed`, `numberOfGridInReference` and the point
//! count. DWD's edge midpoints (`ELAT`) share the first two with the cell
//! centers and differ in the other two, so a key on fewer would place a field
//! on the wrong points without an error. Coordinates are read only from DWD
//! (center 78) in this release: ECMWF names the same parameters on its ocean
//! grids, with a numbering of its own.
//!
//! Once a grid has both halves, its cell centers become a
//! [`SpatialIndex`](fieldglass_core::SpatialIndex), and the placement over it
//! is built once per grid and kept for the session (D5): every field on the
//! grid shares it, and the index is shared rather than copied by everything
//! that places one of them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use fieldglass_core::{GridGeometry, Scan, SpatialIndex, UnstructuredGrid};
use fieldglass_grib2::UnstructuredAxis;
use fieldglass_grib2::{GridDefinitionSection, GridTemplate};

use super::{Bytes, Reader, Session};
use crate::api::{
    Georef, Placement, UnstructuredGridInfo, describe_unstructured as describe,
    unstructured_differences as differences,
};
use crate::error::Error;

/// DWD's center number, the one center whose 0/191/1 and 0/191/2 are read as
/// coordinates in this release (ADR-0019 D3).
const CENTRE_DWD: u16 = 78;

/// How far past a pole a latitude may read and still be taken as the pole's
/// side of it: more than the packing error of a 16-bit CLAT (under a
/// thousandth of a degree over the whole sphere) and far less than any real
/// cell. Past it the value is no latitude, and the coordinates are refused.
const POLE_SLACK_DEG: f64 = 0.01;

/// The coordinates a session has for its unstructured grids: what hosts
/// attached, and the placement built for each grid once it was asked for.
#[derive(Default)]
pub(super) struct UnstructuredGrids {
    /// Halves handed to [`Session::attach_grid`], by the grid they place.
    attached: HashMap<UnstructuredGrid, Halves>,
    /// The placement of each grid asked about, `None` where it has no
    /// coordinates or they place nothing. Cleared for a grid when more of its
    /// coordinates are attached.
    placed: RefCell<HashMap<UnstructuredGrid, Option<Arc<Georef>>>>,
}

/// Not the coordinates: they are a number a cell, and a session's `Debug`
/// would print half a million of them.
impl std::fmt::Debug for UnstructuredGrids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnstructuredGrids")
            .field("attached", &self.attached.len())
            .field("placed", &self.placed.borrow().len())
            .finish()
    }
}

/// One grid's attached latitudes and longitudes, in degrees, one per point; a
/// point the message masks is `NaN`, which the index leaves out.
#[derive(Default)]
struct Halves {
    lat: Option<Arc<Coordinate>>,
    lon: Option<Arc<Coordinate>>,
}

impl Halves {
    fn get(&self, axis: UnstructuredAxis) -> Option<&Arc<Coordinate>> {
        match axis {
            UnstructuredAxis::Latitude => self.lat.as_ref(),
            // `UnstructuredAxis` is `#[non_exhaustive]`; only the two above
            // are ever collected (see `coordinate_of`).
            _ => self.lon.as_ref(),
        }
    }

    fn set(&mut self, axis: UnstructuredAxis, values: Arc<Coordinate>) {
        match axis {
            UnstructuredAxis::Latitude => self.lat = Some(values),
            _ => self.lon = Some(values),
        }
    }
}

/// The identity a §3.101 section states, and `None` for any other template.
pub(super) fn identity(gds: &GridDefinitionSection) -> Option<UnstructuredGrid> {
    match gds.template {
        GridTemplate::Unstructured(t) => Some(UnstructuredGrid::new(
            t.uuid_of_h_grid,
            t.number_of_grid_used,
            t.number_of_grid_in_reference,
            t.number_of_points,
        )),
        _ => None,
    }
}

/// What [`MessageInfo::unstructured_grid`](crate::api::MessageInfo::unstructured_grid)
/// reports for a message from `centre` on `gds`: `Some` for §3.101 only.
pub(super) fn info(centre: u16, gds: &GridDefinitionSection) -> Option<UnstructuredGridInfo> {
    let grid = identity(gds)?;
    Some(UnstructuredGridInfo {
        uuid: grid.uuid_text(),
        number_of_grid_used: grid.number_of_grid_used(),
        number_of_grid_in_reference: grid.number_of_grid_in_reference(),
        points: grid.points(),
        model: model(centre, grid.number_of_grid_used()).map(str::to_string),
    })
}

/// The model DWD runs on its grid `number`, from the grid numbers the
/// scoping of #419 read off DWD's open data (ADR-0019 D2). For display only:
/// DWD regridded ICON-EU in 2026, so a number can be reused, and nothing is
/// matched on this.
fn model(centre: u16, number: u32) -> Option<&'static str> {
    match (centre, number) {
        (CENTRE_DWD, 47) => Some("ICON-D2"),
        (CENTRE_DWD, 62) => Some("ICON-EU"),
        (CENTRE_DWD, 26) => Some("ICON"),
        _ => None,
    }
}

/// The coordinate message `msg` is, when it is one this release reads: a
/// §3.101 CLAT or CLON from DWD.
fn coordinate_of(
    msg: &fieldglass_grib2::Grib2Message,
) -> Option<(UnstructuredAxis, UnstructuredGrid)> {
    let c = msg.unstructured_coordinate()?;
    if msg.ids().centre != CENTRE_DWD {
        return None;
    }
    let axis = match c.axis {
        UnstructuredAxis::Latitude => UnstructuredAxis::Latitude,
        UnstructuredAxis::Longitude => UnstructuredAxis::Longitude,
        _ => return None,
    };
    Some((axis, identity(msg.gds())?))
}

/// Message `j`'s values as one coordinate of `grid`'s points, in degrees, or
/// why they are not.
///
/// A point the message masks has no value, so the index leaves it out and the
/// field's value there is never drawn; the other points keep their places.
/// The decode is the reader's own, held to the same cap on §3's point count
/// as any other (`MAX_FIELD_POINTS`); what is kept after it is sized by the
/// points with a value.
///
/// Before anything is decoded, the message must give a position to at least
/// one point, and its data section must hold at least one bit for each point
/// its bitmap marks present. The cells of a grid are in different places, so
/// a coordinate that packs to less is no list of positions, and the point
/// count in §3 would otherwise size the decode, the index and its tree from a
/// header alone: a 507-byte file of constant CLAT, CLON and field declaring
/// 64 Mi cells took 4.5 GB to list, and a 4 MB one whose bitmap marked 16 Mi
/// cells present took 735 MB. For the same reason a packing that stores no
/// bits a value (a constant field) is refused for more than one point.
fn coordinate_values(
    reader: &fieldglass_grib2::Grib2Reader<Bytes>,
    j: usize,
    axis: UnstructuredAxis,
    grid: &UnstructuredGrid,
) -> Result<Arc<Coordinate>, Error> {
    let msg = &reader.messages()[j];
    let present = present_points(reader, msg, grid.points())?;
    if present == 0 {
        return Err(Error::decode(format!(
            "the {} message's bitmap marks none of its {} points present, so it gives no \
             position",
            axis_name(axis),
            grid.points()
        )));
    }
    if present > 1 && constant_packing(&msg.drs().template) {
        return Err(Error::decode(format!(
            "the {} message packs its {present} points at zero bits a value, one constant for \
             all of them, so it does not list a position for each cell",
            axis_name(axis)
        )));
    }
    // The bytes after §7's own five-byte header.
    let stored_bits = msg.ds_range().len.saturating_sub(5).saturating_mul(8);
    if stored_bits < present {
        return Err(Error::decode(format!(
            "the {} message stores {stored_bits} bits for {present} points, less than one a \
             point, so it does not list a position for each cell",
            axis_name(axis)
        )));
    }
    let raw = reader.decode_message_values(j)?;
    if raw.len() != grid.points() as usize {
        return Err(Error::decode(format!(
            "the {} message decodes {} values for a grid of {} points",
            axis_name(axis),
            raw.len(),
            grid.points()
        )));
    }
    let coordinate = Coordinate::of(raw, packed_bits(&msg.drs().template));
    if axis == UnstructuredAxis::Latitude
        && let Some((k, lat)) = coordinate.find(|v| v.abs() > 90.0 + POLE_SLACK_DEG)
    {
        return Err(Error::decode(format!(
            "the CLAT message gives point {k} a latitude of {lat}, which is past a pole"
        )));
    }
    if axis == UnstructuredAxis::Longitude
        && let Some((k, lon)) = coordinate.find(|v| v.abs() > LONGITUDE_LIMIT_DEG)
    {
        return Err(Error::decode(format!(
            "the CLON message gives point {k} a longitude of {lon}, more than a full turn from \
             the prime meridian"
        )));
    }
    if let Some((k, _)) = coordinate.find(|v| !v.is_finite()) {
        return Err(Error::decode(format!(
            "the {} message gives point {k} no finite position",
            axis_name(axis)
        )));
    }
    Ok(Arc::new(coordinate))
}

/// One coordinate of a grid's points, held for the points it gives a value
/// to and no others, so a mostly-masked message costs what it holds.
pub(super) struct Coordinate {
    /// The points the values are for, strictly ascending; `None` when the
    /// message gives every point one.
    cells: Option<Box<[u32]>>,
    /// The values, in degrees, one for each of those points.
    values: Box<[f64]>,
    /// How many different values there are at most, which bounds how many
    /// different places this coordinate can tell apart.
    distinct: usize,
}

impl Coordinate {
    /// The decoded values of one message, the masked ones dropped. A `NaN`
    /// is no value, as a masked point is.
    ///
    /// `bits` is the width the packing stores each value in, where it says:
    /// then there are at most `2^bits` different values, and when that is
    /// fewer than the values themselves it is the count kept, so a real
    /// grid's 16-bit coordinates are never sorted to count them. Otherwise
    /// the values are counted from a sorted copy.
    fn of(mut raw: Vec<Option<f64>>, bits: Option<u8>) -> Self {
        for v in &mut raw {
            if v.is_some_and(f64::is_nan) {
                *v = None;
            }
        }
        let present = raw.iter().filter(|v| v.is_some()).count();
        let cells = (present < raw.len()).then(|| {
            raw.iter()
                .enumerate()
                // Under §3's point count, a `u32`.
                .filter_map(|(k, v)| v.map(|_| k as u32))
                .collect()
        });
        // From a borrow, and `raw` let go before the sorted copy is made, so
        // at most the decode and half of it again are live at once.
        let values: Box<[f64]> = raw.iter().flatten().copied().collect();
        drop(raw);
        let distinct = match bits.and_then(|b| 1usize.checked_shl(u32::from(b))) {
            Some(most) if most < values.len() => most,
            _ => {
                let mut sorted = values.to_vec();
                sorted.sort_unstable_by(f64::total_cmp);
                sorted.dedup_by(|a, b| a.total_cmp(b).is_eq());
                sorted.len()
            }
        };
        Self {
            cells,
            distinct,
            values,
        }
    }

    /// The first point whose value `bad` holds for: the point and the value.
    fn find(&self, bad: impl Fn(f64) -> bool) -> Option<(usize, f64)> {
        let k = self.values.iter().position(|&v| bad(v))?;
        let point = self.cells.as_ref().map_or(k, |c| c[k] as usize);
        Some((point, self.values[k]))
    }

    /// How many points have a value.
    fn len(&self) -> usize {
        self.values.len()
    }
}

/// Longitudes past this many degrees either way are no position on the
/// sphere a grid file would state; ICON's run from -180 to 180.
const LONGITUDE_LIMIT_DEG: f64 = 360.0;

/// How many of `points` the message's bitmap marks present: all of them
/// when no bitmap applies, or when the decode is left to refuse the bitmap.
///
/// Reads only §6, which a bitmap that applies holds one bit a point of.
fn present_points(
    reader: &fieldglass_grib2::Grib2Reader<Bytes>,
    msg: &fieldglass_grib2::Grib2Message,
    points: u32,
) -> Result<u64, Error> {
    use fieldglass_core::ByteSource as _;
    // §6's header is five bytes, then the indicator; a bitmap follows it.
    const INDICATOR: usize = 5;
    let bms = reader.source().read(msg.bms_range())?;
    if bms.get(INDICATOR) != Some(&0) {
        // 255 is no bitmap, so every point is present; 254 is resolved to
        // the bitmap it means when the file is read, so it reads 0 here.
        return Ok(u64::from(points));
    }
    let bits = &bms[INDICATOR + 1..];
    let whole = (points / 8) as usize;
    let mut present: u64 = bits
        .iter()
        .take(whole)
        .map(|b| u64::from(b.count_ones()))
        .sum();
    let rest = points % 8;
    if rest > 0
        && let Some(last) = bits.get(whole)
    {
        present += u64::from((last >> (8 - rest)).count_ones());
    }
    Ok(present)
}

/// Why the CLAT in message `j_lat` and the CLON in `j_lon` cannot place each
/// of `grid`'s points, read from §5 and §6 alone, before either is decoded.
///
/// When both packings store each value in a known width, the pair can give
/// at most `2^bits_lat × 2^bits_lon` places, and the points both bitmaps mark
/// present each need one. Fewer is the refusal [`build_index`] gives after
/// decoding, in its words, so asking first spares two decodes of a crafted
/// pair (a 1-bit pair over 16 Mi points cost 545 MB). `None` when the
/// widths do not settle it; the decode then decides.
fn crowded_before_decoding(
    reader: &fieldglass_grib2::Grib2Reader<Bytes>,
    j_lat: usize,
    j_lon: usize,
    grid: &UnstructuredGrid,
) -> Option<String> {
    let lat = &reader.messages()[j_lat];
    let lon = &reader.messages()[j_lon];
    let places = |bits: u8| 1u64.checked_shl(u32::from(bits)).unwrap_or(u64::MAX);
    let (a, b) = (
        places(packed_bits(&lat.drs().template)?),
        places(packed_bits(&lon.drs().template)?),
    );
    let both = both_present(reader, lat, lon, grid.points()).ok()?;
    (both > 1 && a.saturating_mul(b) < both).then(|| crowded_reason(grid, both, a, b))
}

/// How many of `points` the bitmaps of both `a` and `b` mark present: a
/// message with no bitmap marks every point.
fn both_present(
    reader: &fieldglass_grib2::Grib2Reader<Bytes>,
    a: &fieldglass_grib2::Grib2Message,
    b: &fieldglass_grib2::Grib2Message,
    points: u32,
) -> Result<u64, Error> {
    use fieldglass_core::ByteSource as _;
    // §6's header is five bytes, then the indicator; a bitmap follows it.
    const INDICATOR: usize = 5;
    let a = reader.source().read(a.bms_range())?;
    let b = reader.source().read(b.bms_range())?;
    // The bitmap after the indicator, or `None` when every point is present.
    fn bitmap(bms: &[u8]) -> Option<&[u8]> {
        (bms.get(INDICATOR) == Some(&0)).then(|| &bms[INDICATOR + 1..])
    }
    let (a, b) = (bitmap(&a), bitmap(&b));
    let byte = |m: Option<&[u8]>, k: usize| m.map_or(0xff, |m| m.get(k).copied().unwrap_or(0));
    let bytes = points.div_ceil(8) as usize;
    let rest = points % 8;
    Ok((0..bytes)
        .map(|k| {
            let mut v = byte(a, k) & byte(b, k);
            if k + 1 == bytes && rest > 0 {
                v &= 0xffu8 << (8 - rest);
            }
            u64::from(v.count_ones())
        })
        .sum())
}

/// The refusal for a pair whose different values, `lat` latitudes and `lon`
/// longitudes, give `both` points fewer places than points.
fn crowded_reason(grid: &UnstructuredGrid, both: u64, lat: u64, lon: u64) -> String {
    format!(
        "the CLAT and CLON of {} give {both} points at most {lat} latitudes and {lon} \
         longitudes, fewer than one place a point, so they do not place each cell",
        describe(grid)
    )
}

/// Whether the packing stores no bits a value, which the GRIB2 packings that
/// scale an integer read as one constant for every point.
fn constant_packing(template: &fieldglass_grib2::DataRepresentationTemplate) -> bool {
    packed_bits(template) == Some(0)
}

/// The width each value is stored in, for the GRIB2 packings that map one
/// integer of that width to each value, so hold at most `2^bits` different
/// ones. `None` for the others. Complex packing is one of those: its
/// reference values' width says nothing of the per-group widths.
fn packed_bits(template: &fieldglass_grib2::DataRepresentationTemplate) -> Option<u8> {
    use fieldglass_grib2::DataRepresentationTemplate as T;
    match template {
        T::Simple(t) => Some(t.bits_per_value),
        T::Png(t) => Some(t.bits_per_value),
        T::Ccsds(t) => Some(t.bits_per_value),
        T::Jpeg2000(t) => Some(t.bits_per_value),
        T::LogPreprocessing(t) => Some(t.bits_per_value),
        _ => None,
    }
}

/// Why `lat` and `lon` place none of `grid`'s points, or the index they
/// build over the points that have both.
///
/// At least one point must have both. The cells of a grid are each in a
/// place of their own, so the points must have at least as many different
/// positions as there are points, which the two coordinates' counts of
/// different values bound: one constant, or a 1-bit packing that gives a
/// million points four places, places nothing. That is asked before the
/// index is built, so it costs no more than the values already held, and
/// the index costs what the points with both values do, not `grid.points()`.
fn build_index(
    grid: &UnstructuredGrid,
    lat: &Coordinate,
    lon: &Coordinate,
) -> Result<SpatialIndex, String> {
    let nothing = || {
        format!(
            "no point of {} has both a latitude and a longitude, so the CLAT and CLON place \
             nothing",
            describe(grid)
        )
    };
    let crowded = |both: usize| {
        let places = (lat.distinct as u64).saturating_mul(lon.distinct as u64);
        (both > 1 && places < both as u64)
            .then(|| crowded_reason(grid, both as u64, lat.distinct as u64, lon.distinct as u64))
    };
    // One row of N cells, as the values decode: never a 2-D shape factored
    // from N, which would offer contours over cells in list order (#1986).
    let index = match (&lat.cells, &lon.cells) {
        (None, None) => {
            if let Some(refusal) = crowded(lat.len()) {
                return Err(refusal);
            }
            SpatialIndex::new(grid.points(), 1, &lat.values, &lon.values)
        }
        _ => {
            let (cells, lats, lons) = both_values(lat, lon);
            if let Some(refusal) = crowded(cells.len()) {
                return Err(refusal);
            }
            SpatialIndex::from_cells(grid.points(), 1, &cells, &lats, &lons)
        }
    }
    .ok_or_else(nothing)?;
    if index.max_chord() == 0.0 {
        return Err(format!(
            "most points of {} share their position with another, so the CLAT and CLON measure \
             no spacing between cells and place nothing",
            describe(grid)
        ));
    }
    Ok(index)
}

/// The points both coordinates give a value to, in order, with their
/// latitudes and longitudes: a walk of the two in step, so it costs what
/// they hold.
fn both_values(lat: &Coordinate, lon: &Coordinate) -> (Vec<u32>, Vec<f64>, Vec<f64>) {
    // Each coordinate's points, `0..n` for one that gives every point a value.
    fn points(c: &Coordinate) -> Box<dyn Iterator<Item = (u32, f64)> + '_> {
        match &c.cells {
            Some(cells) => Box::new(cells.iter().copied().zip(c.values.iter().copied())),
            // Under §3's point count, a `u32`.
            None => Box::new((0u32..).zip(c.values.iter().copied())),
        }
    }
    let (mut a, mut b) = (points(lat).peekable(), points(lon).peekable());
    let (mut cells, mut lats, mut lons) = (Vec::new(), Vec::new(), Vec::new());
    while let (Some(&(i, la)), Some(&(j, lo))) = (a.peek(), b.peek()) {
        match i.cmp(&j) {
            std::cmp::Ordering::Less => {
                a.next();
            }
            std::cmp::Ordering::Greater => {
                b.next();
            }
            std::cmp::Ordering::Equal => {
                cells.push(i);
                lats.push(la);
                lons.push(lo);
                a.next();
                b.next();
            }
        }
    }
    (cells, lats, lons)
}

fn axis_name(axis: UnstructuredAxis) -> &'static str {
    match axis {
        UnstructuredAxis::Latitude => "CLAT",
        _ => "CLON",
    }
}

/// The refusal for coordinates of `grid` that no field in a session on
/// `fields` matches: the field nearest it, and what differs.
fn no_field_matches(grid: &UnstructuredGrid, fields: &[(usize, UnstructuredGrid)]) -> Error {
    let nearest = fields
        .iter()
        .map(|(i, f)| (i, f, differences(grid, f)))
        .min_by_key(|(_, _, d)| d.len());
    let detail = match nearest {
        None => format!(
            "the coordinates are for {}, and no message in this session is on a §3.101 \
             unstructured grid",
            describe(grid)
        ),
        Some((i, field, differ)) => format!(
            "the coordinates are for {}, and no message in this session is on that grid: the \
             nearest, message {i}, is on {} and differs in {}",
            describe(grid),
            describe(field),
            differ.join(", ")
        ),
    };
    Error::InvalidOption {
        detail,
        range_refusal: None,
    }
}

impl Session {
    /// Attach the cell coordinates of an unstructured grid from another file,
    /// so the session's fields on that grid can be drawn (ADR-0019 D2 step 2).
    ///
    /// `bytes` are a GRIB2 file holding DWD's CLAT or CLON messages, or both:
    /// the latitude (0/191/1) and longitude (0/191/2) of the points of a
    /// §3.101 grid, from center 78. DWD publishes each as its own file, so a
    /// host attaches them one call at a time, in either order. A grid with one
    /// half stays [`Placement::GridUnresolved`] until the other arrives, from
    /// a later call or from the session's own file. Its other messages are not
    /// coordinates, and nothing is read from them.
    ///
    /// Every coordinate message must match a field already in this session on
    /// all four numbers of the grid key: `uuidOfHGrid`, `numberOfGridUsed`,
    /// `numberOfGridInReference` and the point count (D3). Once both halves
    /// of a grid are here, every message on it is placed: list it again, and
    /// its placement reads `placed`. A call that is refused keeps nothing it
    /// was given.
    ///
    /// A session keeps the first coordinates it has for a grid: CLAT and CLON
    /// in its own file come before any attached, and a half already attached
    /// is not replaced. A half in its own file that gives no positions, alone
    /// or with any other half the session has or is given, is passed over,
    /// and one attached is taken in its place. So are two messages in its
    /// own file for one half, as two in `bytes` are refused: which to keep
    /// would be a guess.
    ///
    /// # Errors
    ///
    /// [`Error::WrongAddressing`] for a session over a container of
    /// variables, asked before the bytes are read.
    /// [`Error::UnsupportedFormat`] for bytes that are no GRIB2 file, and what
    /// opening them refuses with otherwise. [`Error::InvalidOption`] when they
    /// hold no CLAT or CLON message; when one matches no message in this
    /// session, naming the nearest and the parts of the key that differ;
    /// when they hold one half of a grid twice; and when this session already
    /// has that half of that grid.
    /// [`Error::Unsupported`] when the only coordinates in them are from a
    /// center other than DWD's. [`Error::Decode`] when a coordinate message
    /// marks no point present, stores less than one bit a present point or
    /// one constant for many, does not decode to one finite position a point,
    /// or gives a latitude past a pole or a longitude more than a full turn
    /// from the prime meridian; and when the grid's two halves, once these
    /// bytes complete it, place nothing: no point has both, or the points all
    /// share their places.
    pub fn attach_grid(&mut self, bytes: Vec<u8>) -> Result<(), Error> {
        // Asked first, as `message` asks it: a container of variables has no
        // message for coordinates to place, whatever the bytes hold.
        #[cfg(any(feature = "netcdf", feature = "zarr", feature = "geotiff"))]
        if matches!(self.reader, Reader::Arrays(_)) {
            return Err(Error::WrongAddressing {
                expected: "variables".to_string(),
                detail: "`attach_grid` places messages on a §3.101 grid, and a container of \
                         variables holds none"
                    .to_string(),
            });
        }
        let other = Session::open(bytes)?;
        let theirs = match &other.reader {
            Reader::Grib2(theirs) => theirs,
            // A build with GRIB2 alone opens nothing else.
            #[allow(unreachable_patterns)]
            _ => {
                return Err(Error::UnsupportedFormat {
                    detail: "grid coordinates are GRIB2 CLAT and CLON messages, and these bytes \
                             are no GRIB2 file"
                        .to_string(),
                });
            }
        };
        let mut found = Vec::new();
        let mut foreign = false;
        for (j, msg) in theirs.messages().iter().enumerate() {
            match coordinate_of(msg) {
                Some((axis, grid)) => found.push((j, axis, grid)),
                None => foreign |= msg.unstructured_coordinate().is_some(),
            }
        }
        if found.is_empty() {
            return Err(if foreign {
                Error::unsupported(
                    "these bytes hold the coordinates of an unstructured grid from a center \
                     other than DWD (78), whose CLAT and CLON are the only ones this build reads",
                )
            } else {
                Error::InvalidOption {
                    detail: "these bytes hold no CLAT or CLON message: no latitude (0/191/1) or \
                             longitude (0/191/2) on a §3.101 unstructured grid"
                        .to_string(),
                    range_refusal: None,
                }
            });
        }
        let fields = self.unstructured_fields();
        for (k, (_, axis, grid)) in found.iter().enumerate() {
            if !fields.iter().any(|(_, f)| f == grid) {
                return Err(no_field_matches(grid, &fields));
            }
            if found[..k].iter().any(|(_, a, g)| g == grid && a == axis) {
                return Err(twice("these bytes hold", *axis, grid));
            }
        }
        let mine = match &self.reader {
            Reader::Grib2(r) => Some(r),
            #[allow(unreachable_patterns)]
            _ => None,
        };
        // A pair in these bytes that would be its grid's only one: when §5
        // and §6 already say it places nothing, refuse it as the decode
        // would, without decoding.
        for (j_lat, _, grid) in found
            .iter()
            .filter(|(_, a, _)| *a == UnstructuredAxis::Latitude)
        {
            let in_mine = mine.is_some_and(|r| {
                r.messages()
                    .iter()
                    .any(|m| coordinate_of(m).is_some_and(|(_, g)| g == *grid))
            });
            if in_mine || self.grids.attached.contains_key(grid) {
                continue;
            }
            if let Some((j_lon, _, _)) = found
                .iter()
                .find(|(_, a, g)| *a == UnstructuredAxis::Longitude && g == grid)
                && let Some(reason) = crowded_before_decoding(theirs, *j_lat, *j_lon, grid)
            {
                return Err(Error::decode(reason));
            }
        }
        let mut staged: Vec<(UnstructuredGrid, UnstructuredAxis, Arc<Coordinate>)> = Vec::new();
        for (j, axis, grid) in found {
            let values = coordinate_values(theirs, j, axis, &grid)?;
            staged.push((grid, axis, values));
        }
        for (grid, axis, _) in &staged {
            let other = other_axis(*axis);
            let attached = self.grids.attached.get(grid);
            // A half this session holds is kept: one already attached, or
            // one in its own file that gives positions with some other half
            // it has or is given here. A half in the file that places
            // nothing with any of them is passed over, and this one taken.
            let held = attached.and_then(|h| h.get(*axis)).is_some()
                || mine
                    .and_then(|r| in_file_half(r, grid, *axis))
                    .is_some_and(|in_file| {
                        let others: Vec<Arc<Coordinate>> = mine
                            .and_then(|r| in_file_half(r, grid, other))
                            .into_iter()
                            .chain(attached.and_then(|h| h.get(other)).cloned())
                            .chain(
                                staged
                                    .iter()
                                    .filter(|(g, a, _)| g == grid && *a == other)
                                    .map(|(_, _, v)| v.clone()),
                            )
                            .collect();
                        others.is_empty()
                            || others.iter().any(|o| {
                                let (lat, lon) = in_order(*axis, &in_file, o);
                                build_index(grid, lat, lon).is_ok()
                            })
                    });
            if held {
                return Err(Error::InvalidOption {
                    detail: format!(
                        "this session already has the {} of {}, and keeps the first it was given",
                        axis_name(*axis),
                        describe(grid)
                    ),
                    range_refusal: None,
                });
            }
        }
        // Each grid these bytes complete must then be placed by what the
        // session would have: say why not, rather than keep halves that
        // leave it unresolved with no reason given.
        for (grid, _, _) in &staged {
            let half = |axis| -> Vec<Arc<Coordinate>> {
                mine.and_then(|r| in_file_half(r, grid, axis))
                    .into_iter()
                    .chain(
                        self.grids
                            .attached
                            .get(grid)
                            .and_then(|h| h.get(axis))
                            .cloned(),
                    )
                    .chain(
                        staged
                            .iter()
                            .filter(|(g, a, _)| g == grid && *a == axis)
                            .map(|(_, _, v)| v.clone()),
                    )
                    .collect()
            };
            if let Some(Err(reason)) = first_placing(
                grid,
                &half(UnstructuredAxis::Latitude),
                &half(UnstructuredAxis::Longitude),
            ) {
                return Err(Error::decode(reason));
            }
        }
        for (grid, axis, values) in staged {
            self.grids
                .attached
                .entry(grid)
                .or_default()
                .set(axis, values);
            self.grids.placed.get_mut().remove(&grid);
        }
        Ok(())
    }

    /// Every message of this session on a §3.101 grid, with its grid.
    fn unstructured_fields(&self) -> Vec<(usize, UnstructuredGrid)> {
        match &self.reader {
            Reader::Grib2(r) => r
                .messages()
                .iter()
                .enumerate()
                .filter_map(|(i, m)| identity(m.gds()).map(|g| (i, g)))
                .collect(),
            // Only GRIB2 has the template.
            #[allow(unreachable_patterns)]
            _ => Vec::new(),
        }
    }

    /// The placement of message `i`'s §3.101 grid, when this session has
    /// coordinates for it that place something: built the first time a grid
    /// is asked about and kept (ADR-0019 D5). `None` for any other template.
    pub(super) fn unstructured_placement(
        &self,
        reader: &fieldglass_grib2::Grib2Reader<Bytes>,
        i: usize,
    ) -> Option<Arc<Georef>> {
        let grid = identity(reader.messages()[i].gds())?;
        if let Some(kept) = self.grids.placed.borrow().get(&grid) {
            return kept.clone();
        }
        let built = self.place_unstructured(reader, &grid).map(Arc::new);
        self.grids.placed.borrow_mut().insert(grid, built.clone());
        built
    }

    /// `grid`'s placement from the first coordinates this session has for it
    /// that place something, in the order of ADR-0019 D2: its own file's,
    /// then attached ones.
    ///
    /// The halves are tried in pairs, the file's before attached ones, and
    /// the first pair that gives positions wins: at least one point with
    /// both a latitude and a longitude, and points that do not all share a
    /// place. So a half in the file that does not decode, or that places
    /// nothing with the other, is passed over for one attached, which
    /// [`Session::attach_grid`] accepts in its place. Two messages in the
    /// file for one half are a guess, and neither is used.
    ///
    /// `None` when no pair places the grid: it stays `grid_unresolved`.
    fn place_unstructured(
        &self,
        reader: &fieldglass_grib2::Grib2Reader<Bytes>,
        grid: &UnstructuredGrid,
    ) -> Option<Georef> {
        // With nothing attached, the file's own pair is the only one, so
        // when §5 and §6 already say it places nothing, nothing is decoded.
        if !self.grids.attached.contains_key(grid)
            && let (Some(j_lat), Some(j_lon)) = (
                in_file_message(reader, grid, UnstructuredAxis::Latitude),
                in_file_message(reader, grid, UnstructuredAxis::Longitude),
            )
            && crowded_before_decoding(reader, j_lat, j_lon, grid).is_some()
        {
            return None;
        }
        let half = |axis| -> Vec<Arc<Coordinate>> {
            in_file_half(reader, grid, axis)
                .into_iter()
                .chain(
                    self.grids
                        .attached
                        .get(grid)
                        .and_then(|h| h.get(axis))
                        .cloned(),
                )
                .collect()
        };
        let index = first_placing(
            grid,
            &half(UnstructuredAxis::Latitude),
            &half(UnstructuredAxis::Longitude),
        )?
        .ok()?;
        let geometry = GridGeometry::Lookup(index);
        let georef = Georef::from_container(
            &geometry,
            // §3.101 states no scanning mode: the points are in the order of
            // the grid's own list, which is the order `grib2_scan` reads for
            // a template with none.
            Scan::north_down(),
            "unstructured_grid",
            None,
            Placement::NoRaster,
            Some((grid.points(), 1)),
        );
        Some(georef)
    }
}

/// The `axis` coordinate of `grid` in `reader`'s file, when it holds exactly
/// one message for it and that message decodes to positions.
///
/// Two are refused as [`Session::attach_grid`] refuses two in one attached
/// file: which to keep would be a guess (ADR-0019 D3), so neither is.
fn in_file_half(
    reader: &fieldglass_grib2::Grib2Reader<Bytes>,
    grid: &UnstructuredGrid,
    axis: UnstructuredAxis,
) -> Option<Arc<Coordinate>> {
    let j = in_file_message(reader, grid, axis)?;
    coordinate_values(reader, j, axis, grid).ok()
}

/// The one message in `reader`'s file for the `axis` coordinate of `grid`;
/// `None` for none, or for two.
fn in_file_message(
    reader: &fieldglass_grib2::Grib2Reader<Bytes>,
    grid: &UnstructuredGrid,
    axis: UnstructuredAxis,
) -> Option<usize> {
    let mut matching = reader
        .messages()
        .iter()
        .enumerate()
        .filter(|(_, m)| coordinate_of(m).is_some_and(|(a, g)| a == axis && g == *grid))
        .map(|(j, _)| j);
    let j = matching.next()?;
    matching.next().is_none().then_some(j)
}

/// The index of the first pair of halves that places `grid`, latitudes
/// outermost so the first of each list is paired first.
///
/// `None` when either list is empty; otherwise why the first pair places
/// nothing, when none does.
fn first_placing(
    grid: &UnstructuredGrid,
    lats: &[Arc<Coordinate>],
    lons: &[Arc<Coordinate>],
) -> Option<Result<SpatialIndex, String>> {
    let mut first_reason = None;
    for lat in lats {
        for lon in lons {
            match build_index(grid, lat, lon) {
                Ok(index) => return Some(Ok(index)),
                Err(reason) => {
                    first_reason.get_or_insert(reason);
                }
            }
        }
    }
    first_reason.map(Err)
}

/// The other half of a grid's coordinates.
fn other_axis(axis: UnstructuredAxis) -> UnstructuredAxis {
    match axis {
        UnstructuredAxis::Latitude => UnstructuredAxis::Longitude,
        _ => UnstructuredAxis::Latitude,
    }
}

/// `this` (the `axis` half) and `other`, as `(latitudes, longitudes)`.
fn in_order<'a>(
    axis: UnstructuredAxis,
    this: &'a Coordinate,
    other: &'a Coordinate,
) -> (&'a Coordinate, &'a Coordinate) {
    match axis {
        UnstructuredAxis::Latitude => (this, other),
        _ => (other, this),
    }
}

/// The refusal for one half of `grid` given twice where it must be once.
fn twice(source: &str, axis: UnstructuredAxis, grid: &UnstructuredGrid) -> Error {
    Error::InvalidOption {
        detail: format!(
            "{source} the {} of {} twice, and which to keep would be a guess",
            axis_name(axis),
            describe(grid)
        ),
        range_refusal: None,
    }
}
