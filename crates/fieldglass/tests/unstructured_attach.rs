//! ICON fields placed by their CLAT and CLON (#420, ADR-0019 D2, D3, D9).
//!
//! DWD's ICON-D2 2 m temperature and the CLAT and CLON of its grid, committed
//! unchanged from opendata.dwd.de by #1985 (provenance in the GRIB2 fixtures'
//! `NOTICE.md`), through `Session`: the pair in the same file, the pair
//! attached from other files, and every way a pair is refused. The oracle for
//! positions and values is eccodes 2.34.1, through the committed
//! `.eccodes.ref.json` snapshots: the sampled points of the three files are
//! at the same indices, so the CLAT and CLON samples are the positions of the
//! temperature samples.

use fieldglass::{CombineOp, DecodeOptions, Placement, Session};

const G2: &str = "../fieldglass-grib2/tests/fixtures/";
const D2_CELLS: u32 = 542_040;

fn read(name: &str) -> Vec<u8> {
    let path = format!("{G2}{name}");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn t_2m() -> Vec<u8> {
    read("icon_d2_t_2m.grib2")
}
fn clat() -> Vec<u8> {
    read("icon_d2_clat.grib2")
}
fn clon() -> Vec<u8> {
    read("icon_d2_clon.grib2")
}

/// The offset of section `number` of the one-message file `bytes`.
fn section(bytes: &[u8], number: u8) -> usize {
    let mut at = 16;
    while bytes[at + 4] != number {
        at += u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4")) as usize;
    }
    at
}

/// The eccodes samples of a fixture's values: `(index, value)`, `None` where
/// the bitmap masks the point.
fn samples(name: &str) -> Vec<(usize, Option<f64>)> {
    let path = format!("{G2}{name}.eccodes.ref.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let json: serde_json::Value = serde_json::from_str(&text).expect("json");
    json["values"][0]["sample"]
        .as_array()
        .expect("samples")
        .iter()
        .map(|s| {
            (
                usize::try_from(s[0].as_u64().expect("index")).expect("fits"),
                s[1].as_f64(),
            )
        })
        .collect()
}

fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

fn attached() -> Session {
    let mut session = Session::open(t_2m()).expect("opens");
    session.attach_grid(clat()).expect("CLAT attaches");
    session.attach_grid(clon()).expect("CLON attaches");
    session
}

/// What a placed D2 field reports: placed, a lookup grid over its 542,040
/// cells as one row, an extent over central Europe, and the grid it was
/// drawn with named beside the placement.
fn assert_placed(session: &Session, index: u32) {
    let info = session.message(index).expect("message");
    assert_eq!(info.placement, Placement::Placed);
    assert!(info.reprojectable);
    let grid = info.grid.as_ref().expect("grid");
    assert_eq!(grid.placement, Placement::Placed);
    assert_eq!(grid.kind, "lookup");
    assert_eq!(grid.label, "unstructured_grid");
    assert_eq!((grid.ni, grid.nj), (Some(D2_CELLS), Some(1)));
    let [lat_min, lat_max, lon_min, lon_max] = grid.bounds_lonlat.expect("an extent");
    // eccodes 2.34.1 `grib_ls -p min,max` on CLAT and CLON.
    assert!((42.0..44.0).contains(&lat_min) && (57.0..59.0).contains(&lat_max));
    assert!((-5.0..-3.0).contains(&lon_min) && (19.0..21.0).contains(&lon_max));
    // One row of cells: nothing that needs a neighbor across rows (#1986).
    assert!(!info.supports.contours && !info.supports.vectors);
    let id = info.unstructured_grid.as_ref().expect("names its grid");
    assert_eq!(id.uuid, "c6b12daa-91ad-6404-5b26-c1b6452a2a20");
    assert_eq!(id.number_of_grid_used, 47);
    assert_eq!(id.number_of_grid_in_reference, 1);
    assert_eq!(id.points, D2_CELLS);
    assert_eq!(id.model.as_deref(), Some("ICON-D2"));
    assert_eq!(
        session.message_listing(index).expect("lists").placement,
        Placement::Placed
    );
    assert_eq!(
        session.place_message(index).expect("places").placement,
        Placement::Placed
    );
    let field = session
        .decode(index, &DecodeOptions::default())
        .expect("decodes");
    assert_eq!(field.georef.placement, Placement::Placed);
    assert_eq!(field.georef.kind, "lookup");
}

/// D2 step 1: CLAT and CLON in the same file place every field on their
/// grid, themselves included, with nothing attached.
#[test]
fn clat_and_clon_in_the_same_file_place_the_field() {
    let session = Session::open(concat(&[clat(), clon(), t_2m()])).expect("opens");
    for index in 0..3 {
        assert_placed(&session, index);
    }
}

/// D2 step 2: attached from their own files, in either order. One half
/// alone places nothing.
#[test]
fn clat_and_clon_attached_place_the_field_in_either_order() {
    for (first, second) in [(clat(), clon()), (clon(), clat())] {
        let mut session = Session::open(t_2m()).expect("opens");
        session.attach_grid(first).expect("the first half attaches");
        assert_eq!(
            session.message(0).expect("message").placement,
            Placement::GridUnresolved,
            "one half places nothing"
        );
        session
            .attach_grid(second)
            .expect("the second half attaches");
        assert_placed(&session, 0);
    }
}

/// A half in the file and the other attached make a pair too.
#[test]
fn a_half_in_the_file_pairs_with_the_other_attached() {
    let mut session = Session::open(concat(&[clat(), t_2m()])).expect("opens");
    assert_eq!(
        session.message(1).expect("message").placement,
        Placement::GridUnresolved
    );
    session.attach_grid(clon()).expect("CLON attaches");
    assert_placed(&session, 1);
}

/// The acceptance's probe: at each position eccodes reads off CLAT and CLON,
/// the probe names that cell and reads eccodes' value of it.
#[test]
fn the_probe_names_the_cell_at_its_center_and_reads_the_eccodes_value() {
    let session = attached();
    let field = session
        .decode(0, &DecodeOptions::default())
        .expect("decodes");
    let lats = samples("icon_d2_clat.grib2");
    let lons = samples("icon_d2_clon.grib2");
    let values = samples("icon_d2_t_2m.grib2");
    let mut probed = 0;
    for ((k, lat), ((k2, lon), (k3, value))) in lats.iter().zip(lons.iter().zip(&values)) {
        assert_eq!(
            (k, k),
            (k2, k3),
            "the three snapshots sample the same points"
        );
        let (Some(lat), Some(lon)) = (lat, lon) else {
            continue;
        };
        let probe = session.probe(&field, *lat, *lon).expect("inside the grid");
        // The snapshot rounds positions to a thousandth of a degree, about
        // 100 m, against cells about 2 km across: the nearest center is the
        // sampled cell.
        assert_eq!((probe.i, probe.j), (*k as f64, 0.0), "cell {k}");
        match value {
            Some(v) => {
                let got = probe.value.expect("a value");
                assert!(
                    (got - v).abs() < 1e-3,
                    "cell {k}: {got} against eccodes {v}"
                );
            }
            None => assert_eq!(probe.value, None, "cell {k} is masked"),
        }
        probed += 1;
    }
    assert!(probed >= 15, "probed {probed} cells");
    // Outside the domain the grid's spacing allows, there is no cell.
    assert!(session.probe(&field, -30.0, 100.0).is_none());
}

/// A placed field draws: the warp fills the D2 box, and a pixel's cell is the
/// nearest center to the pixel.
#[test]
fn a_placed_field_warps_onto_a_lat_lon_window() {
    let session = attached();
    let field = session
        .decode(0, &DecodeOptions::default())
        .expect("decodes");
    let mut options = fieldglass::WarpOptions::new(false);
    options.bounds = Some([47.0, 54.0, 6.0, 15.0]);
    options.width = Some(90);
    options.height = Some(70);
    let warped = session.warp(&field, &options).expect("warps");
    let filled = warped.mask.iter().filter(|&&m| m == 1).count();
    assert!(
        filled > 90 * 70 * 9 / 10,
        "{filled} of {} pixels filled",
        90 * 70
    );
    let raster = session
        .render(&field, &fieldglass::PaletteOptions::default(), false)
        .expect("renders");
    assert_eq!((raster.width, raster.height), (D2_CELLS, 1));
}

/// Mutate one part of the match key in CLAT and attach it: refused, naming
/// that part, and the session keeps nothing (D3).
#[test]
fn coordinates_that_differ_in_any_part_of_the_key_are_refused() {
    let clat_bytes = clat();
    let s3 = section(&clat_bytes, 3);
    // §3 octets 7-10 the point count, 16-18 the grid number, 19 the
    // reference, 35 the last octet of the UUID (1-based, so offset - 1).
    type Mutation = Box<dyn Fn(&mut Vec<u8>)>;
    let cases: [(&str, Mutation); 4] = [
        ("uuidOfHGrid", Box::new(move |b| b[s3 + 34] ^= 0xff)),
        ("numberOfGridUsed", Box::new(move |b| b[s3 + 17] = 62)),
        ("numberOfGridInReference", Box::new(move |b| b[s3 + 18] = 3)),
        (
            "numberOfDataPoints",
            Box::new(move |b| b[s3 + 6..s3 + 10].copy_from_slice(&(D2_CELLS - 1).to_be_bytes())),
        ),
    ];
    for (part, mutate) in cases {
        let mut bytes = clat_bytes.clone();
        mutate(&mut bytes);
        let mut session = Session::open(t_2m()).expect("opens");
        let e = session
            .attach_grid(bytes)
            .expect_err("a different grid is refused");
        assert_eq!(e.code(), "invalid_option", "{part}: {e}");
        let text = e.to_string();
        assert!(
            text.contains(&format!("differs in {part}")),
            "{part}: {text}"
        );
        // And it kept nothing: the right CLAT still attaches.
        session.attach_grid(clat()).expect("CLAT still attaches");
        session.attach_grid(clon()).expect("CLON attaches");
        assert_placed(&session, 0);
    }
}

/// In the same file the key is asked too: CLON on another point set leaves
/// the field unresolved, with CLAT beside it.
#[test]
fn a_same_file_pair_on_another_point_set_places_nothing() {
    let mut lon = clon();
    let s3 = section(&lon, 3);
    lon[s3 + 18] = 3; // numberOfGridInReference: the edges, as ELAT is.
    let session = Session::open(concat(&[clat(), lon, t_2m()])).expect("opens");
    assert_eq!(
        session.message(2).expect("message").placement,
        Placement::GridUnresolved
    );
}

/// D3: the only CLAT and CLON read in this release are DWD's.
#[test]
fn coordinates_from_another_center_are_refused() {
    let mut bytes = clat();
    let s1 = section(&bytes, 1);
    // §1 octets 6-7, the originating center: ECMWF.
    bytes[s1 + 5..s1 + 7].copy_from_slice(&98u16.to_be_bytes());
    let mut session = Session::open(t_2m()).expect("opens");
    let e = session.attach_grid(bytes.clone()).expect_err("refused");
    assert_eq!(e.code(), "unsupported", "{e}");
    // Nor do they pair in the same file.
    let session = Session::open(concat(&[bytes, clon(), t_2m()])).expect("opens");
    assert_eq!(
        session.message(2).expect("message").placement,
        Placement::GridUnresolved
    );
}

/// What else `attach_grid` refuses, each keeping nothing.
#[test]
fn attach_grid_refuses_what_is_no_coordinate_it_can_use() {
    let mut session = Session::open(t_2m()).expect("opens");
    // Not GRIB2.
    let e = session
        .attach_grid(b"not a grid".to_vec())
        .expect_err("refused");
    assert_eq!(e.code(), "unsupported_format", "{e}");
    // GRIB2 with no CLAT or CLON in it.
    let e = session.attach_grid(t_2m()).expect_err("refused");
    assert_eq!(e.code(), "invalid_option", "{e}");
    assert!(e.to_string().contains("no CLAT or CLON"), "{e}");
    // A half the session already has.
    session.attach_grid(clat()).expect("attaches");
    let e = session.attach_grid(clat()).expect_err("refused");
    assert_eq!(e.code(), "invalid_option", "{e}");
    assert!(e.to_string().contains("already has the CLAT"), "{e}");
    // Both halves in one call, one of which the session has: neither kept.
    let e = session
        .attach_grid(concat(&[clon(), clat()]))
        .expect_err("refused");
    assert_eq!(e.code(), "invalid_option", "{e}");
    assert_eq!(
        session.message(0).expect("message").placement,
        Placement::GridUnresolved,
        "the refused call kept its CLON"
    );
    // A session with no §3.101 message has nothing to place.
    let mut other = Session::open(read("regular_latlon_surface.grib2")).expect("opens");
    let e = other.attach_grid(clat()).expect_err("refused");
    assert_eq!(e.code(), "invalid_option", "{e}");
    assert!(e.to_string().contains("no message in this session"), "{e}");
}

/// A latitude past a pole is no position: refused before it is kept.
#[test]
fn a_latitude_past_a_pole_is_refused() {
    // CLAT and CLON swapped in meaning: CLON's values, longitudes up to
    // 20.5°, are no latitudes past a pole, so shift them: the reference value
    // (§5 octets 12-15, IEEE float) raised by 100 degrees moves every value
    // past 90.
    let mut lat = clat();
    let s5 = section(&lat, 5);
    let reference = f32::from_be_bytes(lat[s5 + 11..s5 + 15].try_into().expect("4"));
    lat[s5 + 11..s5 + 15].copy_from_slice(&(reference + 100.0).to_be_bytes());
    let mut session = Session::open(t_2m()).expect("opens");
    let e = session.attach_grid(lat).expect_err("refused");
    assert_eq!(e.code(), "decode", "{e}");
    assert!(e.to_string().contains("past a pole"), "{e}");
}

/// D9: two unresolved fields line up only on one grid identity. The same
/// field with one octet of its UUID changed is another mesh with the same
/// point count, and is refused; once both are placed by their own
/// coordinates they are compared by those.
#[test]
fn fields_on_one_identity_combine_and_on_two_do_not() {
    let a = t_2m();
    let mut b = a.clone();
    let s3 = section(&b, 3);
    b[s3 + 34] ^= 0xff;
    let session = Session::open(concat(&[a.clone(), b, a])).expect("opens");
    let field = |i| {
        session
            .decode(i, &DecodeOptions::default())
            .expect("decodes")
    };
    let (f0, f1, f2) = (field(0), field(1), field(2));
    assert_eq!(f0.georef.kind, "unstructured");
    assert!(
        session.combine(&f0, &f2, CombineOp::Difference).is_ok(),
        "one identity"
    );
    let e = session
        .combine(&f0, &f1, CombineOp::Difference)
        .expect_err("two meshes");
    assert_eq!(e.code(), "unsupported", "{e}");
}

/// The refusal to draw an unresolved field names the grid it needs (D7).
#[test]
fn the_refusal_names_the_grid_it_needs() {
    let session = Session::open(t_2m()).expect("opens");
    let field = session
        .decode(0, &DecodeOptions::default())
        .expect("decodes");
    let e = session
        .warp(&field, &fieldglass::WarpOptions::default())
        .expect_err("refused");
    let text = e.to_string();
    assert!(
        text.contains(
            "grid 47, reference 1, 542040 points, UUID c6b12daa-91ad-6404-5b26-c1b6452a2a20"
        ),
        "{text}"
    );
}

/// The placement is built once per grid and shared: a second field on it,
/// and a second ask, get the same cell centers, not a copy of them (D5).
#[test]
fn every_field_on_a_grid_shares_one_index() {
    let session = Session::open(concat(&[clat(), clon(), t_2m()])).expect("opens");
    let geometry = |i| session.place_message(i).expect("places").geometry;
    let (a, b) = (geometry(2), geometry(0));
    let (fieldglass::GridGeometry::Lookup(x), fieldglass::GridGeometry::Lookup(y)) = (&a, &b)
    else {
        panic!("lookup grids");
    };
    assert_eq!(x.fingerprint(), y.fingerprint());
    assert!(fieldglass::same_grid(&a, &b));
}
