//! kerchunk references whose chunks are GRIB messages read through `Session`
//! (#2065).
//!
//! Each reference is kerchunk's own `scan_grib` output over a committed GRIB
//! fixture (`tools/build_kerchunk_grib_fixtures.py`, provenance in
//! `tests/fixtures/NOTICE.md`), opened the way a host opens one: the document
//! as a `KerchunkObjects`, given the GRIB file under the URL its template
//! names, handed to `Session::open_store`. Every array decoded through
//! kerchunk's `grib` codec is checked twice: against `Session::open` over the
//! GRIB itself, exactly, and against what kerchunk's own codec (eccodes
//! underneath) decoded from the same reference, which the builder recorded.
//!
//! The inputs are embedded with `include_bytes!`, so the `wasm32-wasip1` run
//! reads no file.
#![cfg(all(feature = "zarr", feature = "fetchplan", feature = "grib1"))]

use fieldglass::{DecodeOptions, Dtype, Error, LeftOutCause, Session};
use fieldglass_fetchplan::{KerchunkObjects, KerchunkRefs};
use serde_json::Value;

/// One fixture: the GRIB file, kerchunk's reference over it, and the values
/// kerchunk decoded from that reference.
struct Case {
    name: &'static str,
    grib: &'static [u8],
    refs: &'static str,
    oracle: &'static str,
}

macro_rules! case {
    ($crate_dir:literal, $name:literal) => {
        Case {
            name: $name,
            grib: include_bytes!(concat!("../../", $crate_dir, "/tests/fixtures/", $name)),
            refs: include_str!(concat!("fixtures/kerchunk_grib/", $name, ".kerchunk.json")),
            oracle: include_str!(concat!(
                "fixtures/kerchunk_grib/",
                $name,
                ".kerchunk.values.json"
            )),
        }
    };
}

const REGULAR: Case = case!("fieldglass-grib2", "regular_latlon_surface.grib2");
const BITMAP: Case = case!("fieldglass-grib2", "spd2_bitmap_leading_masked.grib2");
const LAMBERT: Case = case!("fieldglass-grib2", "alternate_row_lambert.grib2");
const J_CONSECUTIVE: Case = case!("fieldglass-grib2", "j_consecutive_latlon.grib2");
const GRIB1: Case = case!("fieldglass-grib1", "ecmwf_lfpw_msg0.grib1");

fn f64_options() -> DecodeOptions {
    DecodeOptions::new(Dtype::F64)
}

/// The reference document as JSON, to edit.
fn document(case: &Case) -> Value {
    serde_json::from_str(case.refs).expect("the committed reference is JSON")
}

/// Open `doc` as a host would, with `object` under the template's URL.
fn open_with(doc: &Value, object: &[u8]) -> Result<Session, Error> {
    let refs = KerchunkRefs::parse(&doc.to_string()).expect("the reference parses");
    let mut objects = KerchunkObjects::new(refs);
    let url = doc["templates"]["u"].as_str().expect("a template `u`");
    objects.insert(url, object.to_vec());
    Session::open_store(objects)
}

fn open(case: &Case) -> Session {
    open_with(&document(case), case.grib).unwrap_or_else(|e| panic!("{}: {e}", case.name))
}

/// Every value of variable `name`, `None` where the field marks it absent.
fn read(session: &Session, name: &str) -> Result<Vec<Option<f64>>, Error> {
    let info = session
        .variables()
        .into_iter()
        .find(|v| v.name == name)
        .unwrap_or_else(|| panic!("no variable {name}"));
    let field = session.decode_slice(info.index, 0, 1, &[0, 0], &f64_options())?;
    Ok(field
        .values
        .to_f64()
        .iter()
        .zip(&field.mask)
        .map(|(&v, &present)| (present == 1).then_some(v))
        .collect())
}

/// One array kerchunk decoded through its `grib` codec.
struct Decoded {
    name: String,
    /// How many values it holds.
    count: usize,
    /// How many of them were NaN, the codec's missing.
    missing: usize,
    /// `values` is every `step`-th one.
    step: usize,
    values: Vec<Option<f64>>,
}

/// The arrays kerchunk decoded through its `grib` codec.
fn oracle(case: &Case) -> Vec<Decoded> {
    let doc: Value = serde_json::from_str(case.oracle).expect("the oracle is JSON");
    doc["arrays"]
        .as_object()
        .expect("arrays")
        .iter()
        .map(|(name, array)| {
            let n = |key: &str| array[key].as_u64().expect(key) as usize;
            let values = array["values"]
                .as_array()
                .expect("values")
                .iter()
                .map(Value::as_f64)
                .collect();
            Decoded {
                name: name.clone(),
                count: n("count"),
                missing: n("missing"),
                step: n("step"),
                values,
            }
        })
        .collect()
}

/// `a` and `b` agree to a few float32 ulps of the larger, both absent alike.
fn assert_close(what: &str, a: &[Option<f64>], b: &[Option<f64>], tolerance: f64) {
    assert_eq!(a.len(), b.len(), "{what}: lengths");
    for (k, (x, y)) in a.iter().zip(b).enumerate() {
        match (x, y) {
            (None, None) => {}
            (Some(x), Some(y)) => assert!(
                (x - y).abs() <= tolerance * x.abs().max(y.abs()).max(1.0),
                "{what}[{k}]: {x} != {y}"
            ),
            _ => panic!("{what}[{k}]: {x:?} != {y:?}"),
        }
    }
}

/// The field `Session::open` decodes from the GRIB itself.
fn direct(case: &Case) -> Vec<Option<f64>> {
    let session = Session::open(case.grib.to_vec()).expect("the GRIB opens");
    let field = session.decode(0, &f64_options()).expect("the GRIB decodes");
    field
        .values
        .to_f64()
        .iter()
        .zip(&field.mask)
        .map(|(&v, &present)| (present == 1).then_some(v))
        .collect()
}

/// The value array of a case: the one array whose codec `var` is not a
/// coordinate.
fn value_array(case: &Case) -> String {
    oracle(case)
        .into_iter()
        .map(|decoded| decoded.name)
        .find(|name| name != "latitude" && name != "longitude")
        .expect("a value array")
}

/// Through the reference, the field is what `Session::open` decodes from the
/// message, value for value, and what kerchunk's codec decoded from the same
/// reference, missing points included.
#[test]
fn a_reference_reads_as_the_message_and_as_kerchunk() {
    for case in [&REGULAR, &BITMAP, &GRIB1] {
        let session = open(case);
        let name = value_array(case);
        let through = read(&session, &name).unwrap_or_else(|e| panic!("{}: {e}", case.name));
        assert_eq!(
            through,
            direct(case),
            "{}: the reference against the message",
            case.name
        );
        for Decoded {
            name: array,
            count,
            missing,
            step,
            values,
        } in oracle(case)
        {
            if array != name {
                continue;
            }
            assert_eq!(through.len(), count, "{}: count", case.name);
            assert_eq!(
                through.iter().filter(|v| v.is_none()).count(),
                missing,
                "{}: missing",
                case.name
            );
            let sampled: Vec<Option<f64>> = through.iter().step_by(step).copied().collect();
            assert_close(case.name, &sampled, &values, 1e-9);
        }
    }
}

/// The masked points are absent, not a number: the bitmap case has some.
#[test]
fn a_bitmap_masks_points() {
    let through = read(&open(&BITMAP), "t").expect("reads");
    assert!(through.iter().any(Option::is_none));
    assert!(through.iter().any(Option::is_some));
}

/// A Lambert grid's 2-D coordinates are references into the same message,
/// decoded with `var` `latitude` and `longitude`, and they agree with what
/// eccodes placed through kerchunk.
#[test]
fn a_projected_grid_reads_its_coordinates_from_the_message() {
    let session = open(&LAMBERT);
    for Decoded {
        name: array,
        count,
        missing,
        step,
        values,
    } in oracle(&LAMBERT)
    {
        if array != "latitude" && array != "longitude" {
            continue;
        }
        let through = read(&session, &array).expect("the coordinate reads");
        assert_eq!((through.len(), missing), (count, 0), "{array}");
        let sampled: Vec<Option<f64>> = through.iter().step_by(step).copied().collect();
        assert_close(&array, &sampled, &values, 1e-6);
    }
}

/// A message that scans alternate rows in opposite directions (§3 Flag
/// Table 3.4 bit 4) reads with every row in one direction, as its
/// coordinates are. eccodes' `values` keep the stored order, so kerchunk's
/// array has every second row reversed while its `latitude` and `longitude`
/// arrays do not: the divergence `fieldglass-grib2`'s
/// `tests/fixtures/NOTICE.md` records for this fixture, pinned here through
/// the reference.
#[test]
fn alternate_rows_read_in_the_order_of_their_coordinates() {
    let through = read(&open(&LAMBERT), "t").expect("reads");
    assert_eq!(through, direct(&LAMBERT));
    let Decoded {
        count,
        step,
        values: kerchunk,
        ..
    } = oracle(&LAMBERT)
        .into_iter()
        .find(|decoded| decoded.name == "t")
        .expect("t");
    assert_eq!((count, step), (30, 1));
    let ni = 6;
    for (j, (ours, theirs)) in through.chunks(ni).zip(kerchunk.chunks(ni)).enumerate() {
        let mut stored = ours.to_vec();
        if j % 2 == 1 {
            stored.reverse();
        }
        assert_eq!(stored, theirs, "row {j}");
    }
    assert_ne!(through, kerchunk, "the fixture must tell the orders apart");
}

/// A message that stores columns (§3 Flag Table 3.4 bit 3) reads back into
/// the `(Nj, Ni)` rows its array declares. kerchunk reshapes eccodes'
/// `values`, which are in the stored, column-major order, so its array holds
/// the columns in rows; that divergence is pinned here, point for point.
#[test]
fn a_column_major_message_reads_into_the_declared_rows() {
    let through = read(&open(&J_CONSECUTIVE), "t").expect("reads");
    assert_eq!(through, direct(&J_CONSECUTIVE));
    let Decoded {
        count,
        step,
        values: kerchunk,
        ..
    } = oracle(&J_CONSECUTIVE).remove(0);
    assert_eq!((count, step), (40, 1));
    let (ni, nj) = (8, 5);
    for j in 0..nj {
        for i in 0..ni {
            assert_eq!(through[j * ni + i], kerchunk[i * nj + j], "({i}, {j})");
        }
    }
    assert_ne!(through, kerchunk, "the fixture must tell the orders apart");
}

/// Set the `grib` filter of array `name` in `doc` to `filter`, and its
/// `.zarray` keys in `zarray` (merged).
fn edited(case: &Case, name: &str, edit: impl FnOnce(&mut Value)) -> Value {
    let mut doc = document(case);
    let key = format!("{name}/.zarray");
    let mut zarray: Value =
        serde_json::from_str(doc["refs"][&key].as_str().expect("an inline .zarray")).expect("JSON");
    edit(&mut zarray);
    doc["refs"][&key] = Value::String(zarray.to_string());
    doc
}

/// The refusal a read of `name` gives, as text, and the listing's cause.
fn refusal(doc: &Value, object: &[u8], name: &str) -> (String, Option<LeftOutCause>) {
    let session = open_with(doc, object).expect("the store opens");
    let err = read(&session, name).expect_err("the read is refused");
    let cause = session
        .undecodable()
        .into_iter()
        .find(|left| left.name == name)
        .map(|left| left.cause);
    // The reader's reason, not the one-line summary.
    (err.message(), cause)
}

/// Each codec option kerchunk's codec does not take is refused by name, as
/// kerchunk refuses it, and the array is listed as undecodable with why.
#[test]
fn an_option_the_codec_does_not_take_is_refused_by_name() {
    let doc = edited(&REGULAR, "t2m", |z| {
        z["filters"][0]["north_up"] = Value::Bool(true);
    });
    let (said, cause) = refusal(&doc, REGULAR.grib, "t2m");
    assert!(said.contains("\"north_up\""), "{said}");
    assert!(
        matches!(cause, Some(LeftOutCause::Unsupported)),
        "{cause:?}"
    );
}

/// The codec's options that are read and whose value a reference can get
/// wrong: each wrong one is refused, saying which.
#[test]
fn a_bad_option_value_is_refused() {
    /// What is wrong, the edit that makes it so, and what the refusal says.
    type Wrong = (&'static str, fn(&mut Value), &'static str);
    let cases: [Wrong; 6] = [
        // kerchunk's codec requires `var`.
        (
            "no var",
            |z| drop(z["filters"][0].as_object_mut().unwrap().remove("var")),
            "no `var`",
        ),
        // zarr-python views the output as the array's type without casting,
        // so a float32 decode under a float64 array is half a chunk of noise.
        (
            "float32 under <f8",
            |z| z["filters"][0]["dtype"] = "float32".into(),
            "4-byte floats",
        ),
        // Absent, the values default to float32, with the same mismatch.
        (
            "default dtype",
            |z| drop(z["filters"][0].as_object_mut().unwrap().remove("dtype")),
            "4-byte floats",
        ),
        (
            "an integer dtype",
            |z| z["filters"][0]["dtype"] = "int16".into(),
            "only `float32` and `float64`",
        ),
        (
            "not a type",
            |z| z["filters"][0]["dtype"] = "kelvin".into(),
            "\"kelvin\"",
        ),
        // An integer array of the codec's width: the floats would be read as
        // integers' bits.
        ("an <i8 array", |z| z["dtype"] = "<i8".into(), "8-byte Int"),
    ];
    for (what, edit, expect) in cases {
        let doc = edited(&REGULAR, "t2m", edit);
        let (said, _) = refusal(&doc, REGULAR.grib, "t2m");
        assert!(said.contains(expect), "{what}: {said}");
    }
}

/// A `float32` array whose codec says `float32` reads kerchunk's cast: the
/// message's values rounded to single precision.
#[test]
fn a_float32_codec_rounds_as_kerchunk_casts() {
    let doc = edited(&REGULAR, "t2m", |z| {
        z["dtype"] = "<f4".into();
        z["filters"][0]["dtype"] = "float32".into();
    });
    let through = read(&open_with(&doc, REGULAR.grib).expect("opens"), "t2m").expect("reads");
    let rounded: Vec<Option<f64>> = direct(&REGULAR)
        .into_iter()
        .map(|v| v.map(|v| f64::from(v as f32)))
        .collect();
    assert_eq!(through, rounded);
}

/// The codec stands alone: beside a compressor, or in an array stored in
/// Fortran order, it is refused naming what else is there.
#[test]
fn the_codec_beside_another_is_refused() {
    let doc = edited(&REGULAR, "t2m", |z| {
        z["compressor"] = serde_json::json!({"id": "zlib"})
    });
    let (said, _) = refusal(&doc, REGULAR.grib, "t2m");
    assert!(said.contains("`zlib`"), "{said}");
    let doc = edited(&REGULAR, "t2m", |z| z["order"] = "F".into());
    let (said, _) = refusal(&doc, REGULAR.grib, "t2m");
    assert!(said.contains("`transpose`"), "{said}");
}

/// A chunk that is not one whole GRIB message of one field is refused:
/// bytes that are no message, a message cut short, one with bytes after it,
/// and a message of several fields.
#[test]
fn a_malformed_message_in_a_chunk_is_refused() {
    let doc = document(&REGULAR);
    let length = REGULAR.grib.len();
    let mut not_grib = REGULAR.grib.to_vec();
    not_grib[..4].copy_from_slice(b"GRIM");
    let (said, _) = refusal(&doc, &not_grib, "t2m");
    assert!(
        said.contains("does not begin with a GRIB message"),
        "{said}"
    );

    // A section whose length runs past the message: section 1, after the
    // 16-byte indicator, states its length in its first four octets.
    let mut overrun = REGULAR.grib.to_vec();
    overrun[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
    let (said, _) = refusal(&doc, &overrun, "t2m");
    assert!(!said.is_empty());

    // A range longer than the message.
    let mut longer = REGULAR.grib.to_vec();
    longer.extend_from_slice(&[0; 16]);
    let mut doc = document(&REGULAR);
    doc["refs"]["t2m/0.0"][2] = (length + 16).into();
    let (said, _) = refusal(&doc, &longer, "t2m");
    assert!(said.contains(&format!("states {length}")), "{said}");

    // A range shorter than the message.
    let mut doc = document(&REGULAR);
    doc["refs"]["t2m/0.0"][2] = (length - 10).into();
    let (said, _) = refusal(&doc, REGULAR.grib, "t2m");
    assert!(!said.is_empty());

    // A message of several fields (FM 92 regulation 92.1.3): which one the
    // chunk is, nothing says.
    let multi =
        include_bytes!("../../fieldglass-grib2/tests/fixtures/multi_field_repeat_4_7.grib2");
    let mut doc = document(&REGULAR);
    doc["refs"]["t2m/0.0"][2] = multi.len().into();
    let (said, _) = refusal(&doc, multi, "t2m");
    assert!(said.contains("fields"), "{said}");
}

/// Where GRIB2 section `number` starts in `message`.
fn section(message: &[u8], number: u8) -> usize {
    let mut at = 16;
    while message[at + 4] != number {
        at += u32::from_be_bytes(message[at..at + 4].try_into().expect("4 bytes")) as usize;
    }
    at
}

/// `REGULAR`'s message, stating a grid of `ni` by `nj` points of which it
/// packs `packed`, each in `bits` bits.
fn restated(ni: u32, nj: u32, points: u32, packed: u32, bits: u8) -> Vec<u8> {
    let mut message = REGULAR.grib.to_vec();
    // Template 3.0: the point count at octets 7-10, Ni at 31-34, Nj at 35-38.
    let gds = section(&message, 3);
    message[gds + 6..gds + 10].copy_from_slice(&points.to_be_bytes());
    message[gds + 30..gds + 34].copy_from_slice(&ni.to_be_bytes());
    message[gds + 34..gds + 38].copy_from_slice(&nj.to_be_bytes());
    // Template 5.0: the packed count at octets 6-9, the bit width at 20.
    let drs = section(&message, 5);
    message[drs + 5..drs + 9].copy_from_slice(&packed.to_be_bytes());
    message[drs + 19] = bits;
    message
}

/// A chunk of 1.2 KB can state a grid of 8192 by 8192 points packed in zero
/// bits, which a decode would spend a gigabyte filling. The grid is compared
/// with the array's before anything is decoded, so it is refused for the
/// grid, at no cost.
#[test]
fn a_small_chunk_stating_a_huge_grid_is_refused_before_it_decodes() {
    let huge = restated(8192, 8192, 8192 * 8192, 8192 * 8192, 0);
    let started = std::time::Instant::now();
    let (said, _) = refusal(&document(&REGULAR), &huge, "t2m");
    assert!(
        said.contains("8192 rows by 8192 columns, and the array declares 31 by 16"),
        "{said}"
    );
    // A decode takes seconds in a debug build; the refusal, a parse.
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

/// A message whose grid has the array's count but not its shape, such as
/// its rows and columns swapped, is refused rather than read into the wrong
/// places. So is one whose point count is not its grid's.
#[test]
fn a_message_of_another_grid_is_refused() {
    let swapped = restated(31, 16, 496, 496, 16);
    let (said, _) = refusal(&document(&REGULAR), &swapped, "t2m");
    assert!(
        said.contains("16 rows by 31 columns, and the array declares 31 by 16"),
        "{said}"
    );
    let miscounted = restated(16, 31, 500, 496, 16);
    let (said, _) = refusal(&document(&REGULAR), &miscounted, "t2m");
    assert!(said.contains("states 500 points"), "{said}");
}

/// A reduced grid's rows differ in length, so the chunk is no rectangle:
/// refused, not widened into one, whatever shape the array declares.
#[test]
fn a_reduced_grid_in_a_chunk_is_refused() {
    let reduced =
        include_bytes!("../../fieldglass-grib2/tests/fixtures/reduced_latlon_10deg.grib2");
    let mut doc = document(&REGULAR);
    doc["refs"]["t2m/0.0"][2] = reduced.len().into();
    let (said, _) = refusal(&doc, reduced, "t2m");
    assert!(said.contains("reduced grid"), "{said}");
}
