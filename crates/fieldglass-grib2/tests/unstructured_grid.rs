//! GRIB2 grid template 3.101, the general unstructured grid, over DWD's own
//! ICON-D2 messages (#1985).
//!
//! The three fixtures are one run's 2 m temperature and its CLAT and CLON,
//! unchanged from opendata.dwd.de (provenance in `fixtures/NOTICE.md`). The
//! eccodes cross-check of their keys and values is `eccodes_reference.rs`,
//! which walks the directory; this file holds what that walk does not ask:
//! the template's own fields as `grib_dump -O` prints them, the shape the
//! values decode onto, and which messages are coordinates.

use fieldglass_grib2::{Grib2Reader, GridTemplate, UnstructuredAxis, UnstructuredTemplate};

const T_2M: &str = "tests/fixtures/icon_d2_t_2m.grib2";
const CLAT: &str = "tests/fixtures/icon_d2_clat.grib2";
const CLON: &str = "tests/fixtures/icon_d2_clon.grib2";

/// The grid every D2 message is on: `grib_dump -O` on all three prints
/// `numberOfGridUsed = 47`, `numberOfGridInReference = 1`, `shapeOfTheEarth =
/// 6` and these 16 octets at §3 octets 20-35.
const D2_UUID: [u8; 16] = [
    0xc6, 0xb1, 0x2d, 0xaa, 0x91, 0xad, 0x64, 0x04, 0x5b, 0x26, 0xc1, 0xb6, 0x45, 0x2a, 0x2a, 0x20,
];
const D2_CELLS: u32 = 542_040;

fn open(path: &str) -> Grib2Reader<Vec<u8>> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    Grib2Reader::from_bytes(bytes).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn template(reader: &Grib2Reader<Vec<u8>>) -> UnstructuredTemplate {
    match reader.messages[0].gds.template {
        GridTemplate::Unstructured(t) => t,
        ref other => panic!("expected §3.101, got {other:?}"),
    }
}

#[test]
fn template_3_101_carries_the_grid_it_names() {
    for path in [T_2M, CLAT, CLON] {
        let reader = open(path);
        let gds = &reader.messages[0].gds;
        assert_eq!(gds.template_number, 101, "{path}");
        let t = template(&reader);
        assert_eq!(t.shape_of_earth, 6, "{path}");
        assert_eq!(t.number_of_grid_used, 47, "{path}");
        assert_eq!(t.number_of_grid_in_reference, 1, "{path}");
        assert_eq!(t.uuid_of_h_grid, D2_UUID, "{path}");
        assert_eq!(t.number_of_points, D2_CELLS, "{path}");
        assert_eq!(gds.template_name(), "unstructured_grid", "{path}");
        // One row of N cells: no rows and columns to invent, and no position.
        assert_eq!(gds.dimensions(), Some((D2_CELLS, 1)), "{path}");
        assert_eq!(gds.bounds(), None, "{path}");
        assert_eq!(gds.scanning_mode(), None, "{path}");
    }
}

/// Values decode as one row through the message's own packing (CCSDS here),
/// with no coordinates anywhere. The eccodes statistics are in
/// `icon_d2_t_2m.grib2.eccodes.ref.json`; `eccodes_reference.rs` compares all
/// of them, and this pins the shape, the bitmap and a plausible range for a
/// December morning over Germany. DWD masks 16,968 of the field's cells with
/// a §6 bitmap (`grib_ls -p numberOfMissing`), so the mask is applied in one
/// row's order too.
#[test]
fn values_decode_as_one_row_of_cells() {
    let reader = open(T_2M);
    let values = reader.decode_message_values(0).expect("decodes");
    assert_eq!(values.len(), D2_CELLS as usize);
    assert_eq!(values.iter().filter(|v| v.is_none()).count(), 16_968);
    let raster = reader.decode_message_raster(0).expect("decodes");
    assert_eq!(raster, values);
    let (lo, hi) = values
        .iter()
        .flatten()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        });
    assert!(240.0 < lo && hi < 300.0, "{lo}..{hi} K");
}

/// CLAT and CLON are WMO's 0/191/1 and 0/191/2 (geographical latitude and
/// longitude, Code Table 4.2) on a 3.101 grid: the coordinates of that grid's
/// points. A field on the same grid is not.
#[test]
fn clat_and_clon_are_recognized_as_the_coordinates_of_their_grid() {
    let lat = open(CLAT).messages[0]
        .unstructured_coordinate()
        .expect("CLAT is a coordinate");
    assert_eq!(lat.axis, UnstructuredAxis::Latitude);
    assert_eq!(lat.grid.uuid_of_h_grid, D2_UUID);
    assert_eq!(lat.grid.number_of_grid_used, 47);
    assert_eq!(lat.grid.number_of_grid_in_reference, 1);
    assert_eq!(lat.grid.number_of_points, D2_CELLS);

    let lon = open(CLON).messages[0]
        .unstructured_coordinate()
        .expect("CLON is a coordinate");
    assert_eq!(lon.axis, UnstructuredAxis::Longitude);
    assert_eq!(lon.grid, lat.grid);

    let field = open(T_2M);
    assert_eq!(field.messages[0].unstructured_coordinate(), None);
    // The field and its coordinates name one grid.
    assert_eq!(template(&field), lat.grid);

    // Category 191 means geographical position only in discipline 0
    // (meteorological products): CLAT's bytes with §0 octet 7 set to
    // discipline 10 (oceanographic) are a different parameter.
    let mut bytes = std::fs::read(CLAT).expect("CLAT");
    assert_eq!(bytes[6], 0, "CLAT is discipline 0");
    bytes[6] = 10;
    let other = Grib2Reader::from_bytes(bytes).expect("still parses");
    assert_eq!(other.messages[0].unstructured_coordinate(), None);
}

/// The coordinates themselves: ICON-D2 covers central Europe, about 43.0°N to
/// 58.2°N and 4.2°W to 20.5°E (eccodes 2.34.1 `grib_ls -p min,max`).
#[test]
fn clat_and_clon_values_are_degrees_over_the_d2_domain() {
    let range = |path| {
        open(path)
            .decode_message_values(0)
            .expect("decodes")
            .into_iter()
            .flatten()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            })
    };
    let (lat_lo, lat_hi) = range(CLAT);
    assert!(42.0 < lat_lo && lat_hi < 59.0, "lat {lat_lo}..{lat_hi}");
    let (lon_lo, lon_hi) = range(CLON);
    assert!(-5.0 < lon_lo && lon_hi < 21.0, "lon {lon_lo}..{lon_hi}");
}

/// A §3.101 shorter than its 35 octets is malformed, not a grid with fewer
/// fields: truncating the UUID must refuse rather than read past the section.
#[test]
fn a_truncated_template_3_101_is_refused() {
    let bytes = std::fs::read(T_2M).expect("fixture");
    // Walk from past §0 to §3 (DWD writes a §2 between).
    let mut at = 16;
    while bytes[at + 4] != 3 {
        at += u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4")) as usize;
    }
    let section = &bytes[at..at + 35];
    assert_eq!(section[..4], 35u32.to_be_bytes(), "§3.101 is 35 octets");
    let mut short = section.to_vec();
    short.truncate(34);
    short[..4].copy_from_slice(&34u32.to_be_bytes());
    assert!(fieldglass_grib2::gds::parse_grid_definition(&short).is_err());
    assert!(fieldglass_grib2::gds::parse_grid_definition(section).is_ok());
}

/// The geometry a §3.101 message converts to carries the four numbers its
/// coordinates are matched by (ADR-0019 D9), so the umbrella can say which
/// grid a field needs and never takes two meshes for one.
#[test]
fn the_geometry_carries_the_grid_identity() {
    let reader = open(T_2M);
    let geometry = fieldglass_grib2::GridGeometry::from(&*reader.messages[0].gds);
    let fieldglass_grib2::GridGeometry::Unstructured(grid) = &geometry else {
        panic!("expected the unstructured arm, got {geometry:?}");
    };
    assert_eq!(grid.uuid(), D2_UUID);
    assert_eq!(grid.uuid_text(), "c6b12daa-91ad-6404-5b26-c1b6452a2a20");
    assert_eq!(grid.number_of_grid_used(), 47);
    assert_eq!(grid.number_of_grid_in_reference(), 1);
    assert_eq!(grid.points(), D2_CELLS);
    assert_eq!(geometry.kind(), "unstructured");
    assert_eq!(geometry.label(), "unstructured_grid");
    // It places nothing: the positions are in another file.
    assert_eq!(geometry.dims(), None);
    assert_eq!(geometry.lonlat_bbox(), None);
}
