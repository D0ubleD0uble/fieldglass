//! The generated WMO tables, checked against the sources they were built from
//! (#1993).
//!
//! `tools/gen_wmo_bufr_tables.py` writes the tables and
//! `fixtures/wmo_bufr.ref.json` from one set of pinned downloads. The oracle
//! holds the latest tables as parsed from the `wmo-im/BUFR4` CSVs, and, for
//! every older master table version, each entry whose definition differs
//! from the latest, read from that version's own tables (`wmo-im/BUFR4` from
//! v31, eccodes' definitions before). It is written version by version, not
//! from the version ranges the Rust tables are built from, so these tests
//! check the range lookup rather than repeat it.
//!
//! Every lookup is checked over the whole descriptor space of its table (all
//! 16,384 `F X Y` with that `F`), so a shipped entry the sources don't have
//! fails as surely as a missing one.
//!
//! Regenerate both with `python3 tools/gen_wmo_bufr_tables.py`. The code and
//! flag tables are checked in `code_flag_tables.rs`.
#![cfg(feature = "wmo-tables")]

use std::collections::{BTreeMap, BTreeSet};

use fieldglass_bufr::tables::{
    self, Descriptor, Element, LATEST_MASTER_TABLE_VERSION, Operator, ValueKind,
    master_table_version_used, operators,
};
use serde_json::Value;

const ORACLE: &str = include_str!("fixtures/wmo_bufr.ref.json");

fn oracle() -> Value {
    serde_json::from_str(ORACLE).expect("the oracle is JSON")
}

/// Every descriptor with this `F`: `X` 0 to 63, `Y` 0 to 255.
fn descriptors(f: u32) -> impl Iterator<Item = u32> {
    (0..64).flat_map(move |x| (0..256).map(move |y| f * 100_000 + x * 1000 + y))
}

/// The lookups, keyed by the `FXXYYY` number the oracle writes.
fn d(number: u32) -> Descriptor {
    Descriptor::from_fxxyyy(number).unwrap_or_else(|| panic!("{number} is no descriptor"))
}

fn element(descriptor: u32, version: u8) -> Option<&'static Element> {
    tables::element(d(descriptor), version)
}

fn sequence(descriptor: u32, version: u8) -> Option<Vec<u32>> {
    tables::sequence(d(descriptor), version)
        .map(|members| members.iter().map(|m| m.fxxyyy()).collect())
}

fn operator(descriptor: u32) -> Option<&'static Operator> {
    tables::operator(d(descriptor))
}

fn key(descriptor: u32) -> String {
    format!("{descriptor:06}")
}

fn kind(name: &str) -> ValueKind {
    match name {
        "numeric" => ValueKind::Numeric,
        "code" => ValueKind::CodeTable,
        "flag" => ValueKind::FlagTable,
        "character" => ValueKind::Character,
        other => panic!("the oracle names kind {other:?}"),
    }
}

/// What a decoder reads an element with: kind, scale, reference and width.
type DecodeKey = (ValueKind, i32, i64, u32);

fn decode_key(row: &[Value]) -> DecodeKey {
    let n = row.len();
    (
        kind(row[n - 4].as_str().unwrap()),
        i32::try_from(row[n - 3].as_i64().unwrap()).unwrap(),
        row[n - 2].as_i64().unwrap(),
        u32::try_from(row[n - 1].as_u64().unwrap()).unwrap(),
    )
}

fn shipped_key(descriptor: u32, version: u8) -> Option<DecodeKey> {
    element(descriptor, version).map(|e| (e.kind(), e.scale(), e.reference(), e.width()))
}

/// A Table B row as the oracle has it: name, unit, then the decode key.
type Row = (String, String, DecodeKey);

fn row(value: &Value) -> Row {
    let row = value.as_array().unwrap();
    (
        row[0].as_str().unwrap().to_owned(),
        row[1].as_str().unwrap().to_owned(),
        decode_key(row),
    )
}

fn shipped_row(descriptor: u32, version: u8) -> Option<Row> {
    element(descriptor, version).map(|e| {
        (
            e.name().to_owned(),
            e.unit().to_owned(),
            (e.kind(), e.scale(), e.reference(), e.width()),
        )
    })
}

fn members(value: &Value) -> Vec<u32> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap().parse().unwrap())
        .collect()
}

/// The versions the oracle was built from, ascending.
fn versions() -> Vec<u8> {
    oracle()["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
        .collect()
}

/// Table B and Table D as the sources define them at `version`, keyed by
/// descriptor: the latest, overlaid by that version's differing entries. An
/// entry the version doesn't define falls back to the latest, which is what
/// the lookup promises.
fn expected_at(oracle: &Value, version: u8) -> (BTreeMap<u32, Row>, BTreeMap<u32, Vec<u32>>) {
    let mut b: BTreeMap<u32, Row> = oracle["table_b"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(d, r)| (d.parse().unwrap(), row(r)))
        .collect();
    let mut d: BTreeMap<u32, Vec<u32>> = oracle["table_d"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(s, m)| (s.parse().unwrap(), members(m)))
        .collect();
    if version != LATEST_MASTER_TABLE_VERSION {
        let older = &oracle["older"][version.to_string()];
        assert!(older.is_object(), "the oracle has no v{version}");
        for (descriptor, r) in older["table_b"].as_object().unwrap() {
            b.insert(descriptor.parse().unwrap(), row(r));
        }
        for (descriptor, m) in older["table_d"].as_object().unwrap() {
            d.insert(descriptor.parse().unwrap(), members(m));
        }
    }
    // An entry the latest lacks is in a version's list exactly when that
    // version defines it, so it resolves there and nowhere else.
    (b, d)
}

#[test]
fn the_versions_match_the_oracle() {
    let oracle = oracle();
    assert_eq!(
        u64::from(LATEST_MASTER_TABLE_VERSION),
        oracle["latest_version"].as_u64().unwrap()
    );
    assert_eq!(tables::master_table_versions(), versions().as_slice());
    assert_eq!(versions().last(), Some(&LATEST_MASTER_TABLE_VERSION));
}

/// Every Table B entry at the latest version, every field, as the CSVs give it.
#[test]
fn every_latest_element_matches_the_csvs() {
    let oracle = oracle();
    let table_b = oracle["table_b"].as_object().unwrap();
    assert!(table_b.len() > 1800, "the oracle's Table B is short");
    let mut seen = 0;
    for descriptor in descriptors(0) {
        let shipped = element(descriptor, LATEST_MASTER_TABLE_VERSION);
        let Some(row) = table_b.get(&key(descriptor)) else {
            assert!(
                shipped.is_none(),
                "{descriptor:06} ships but the CSVs lack it"
            );
            continue;
        };
        let row = row.as_array().unwrap();
        let shipped =
            shipped.unwrap_or_else(|| panic!("{descriptor:06} is in the CSVs, not shipped"));
        assert_eq!(shipped.descriptor().fxxyyy(), descriptor);
        assert_eq!(
            shipped.name(),
            row[0].as_str().unwrap(),
            "{descriptor:06} name"
        );
        assert_eq!(
            shipped.unit(),
            row[1].as_str().unwrap(),
            "{descriptor:06} unit"
        );
        assert_eq!(
            shipped_key(descriptor, LATEST_MASTER_TABLE_VERSION),
            Some(decode_key(row)),
            "{descriptor:06}"
        );
        seen += 1;
    }
    assert_eq!(seen, table_b.len());
}

/// Every Table B element and Table D sequence, at every version the tables
/// were built from, resolves to that version's own definition, name and unit
/// included.
#[test]
fn every_version_resolves_each_entry_as_its_sources_define_it() {
    let oracle = oracle();
    let mut differing = 0;
    for version in versions() {
        let (b, d) = expected_at(&oracle, version);
        for descriptor in descriptors(0) {
            assert_eq!(
                shipped_row(descriptor, version).as_ref(),
                b.get(&descriptor),
                "Table B {descriptor:06} at v{version}"
            );
        }
        for descriptor in descriptors(3) {
            assert_eq!(
                sequence(descriptor, version).as_ref(),
                d.get(&descriptor),
                "Table D {descriptor:06} at v{version}"
            );
        }
        if version != LATEST_MASTER_TABLE_VERSION {
            let older = &oracle["older"][version.to_string()];
            differing += older["table_b"].as_object().unwrap().len()
                + older["table_d"].as_object().unwrap().len();
        }
    }
    // Fail closed: an oracle with no older differences would make the loop
    // above check only the latest tables over and over.
    assert!(differing > 300, "only {differing} older differences");
}

/// A version without tables of its own reads as the next version up that has
/// them, and one newer than the latest reads as the latest; the lookups
/// answer for it as for the version `master_table_version_used` names.
#[test]
fn a_version_without_tables_reads_as_the_next_one_up() {
    let known = versions();
    for version in 0..=u8::MAX {
        let next_up = known
            .iter()
            .copied()
            .find(|&v| v >= version)
            .unwrap_or(LATEST_MASTER_TABLE_VERSION);
        assert_eq!(master_table_version_used(version), next_up, "v{version}");
    }
    assert_eq!(
        [0, 1, 3, 5, 7, 12, 47, 48, 255].map(master_table_version_used),
        [2, 2, 6, 6, 13, 13, 47, 47, 47]
    );
    let oracle = oracle();
    let mut probed: BTreeSet<u32> = BTreeSet::new();
    for tables in oracle["older"].as_object().unwrap().values() {
        for d in tables["table_b"].as_object().unwrap().keys() {
            probed.insert(d.parse().unwrap());
        }
        for d in tables["table_d"].as_object().unwrap().keys() {
            probed.insert(d.parse().unwrap());
        }
    }
    assert!(probed.len() > 100);
    for version in 0..=u8::MAX {
        if known.contains(&version) {
            continue;
        }
        let stand_in = master_table_version_used(version);
        for &descriptor in &probed {
            assert_eq!(
                shipped_key(descriptor, version),
                shipped_key(descriptor, stand_in),
                "{descriptor:06} at v{version}"
            );
            assert_eq!(
                sequence(descriptor, version),
                sequence(descriptor, stand_in)
            );
        }
    }
}

/// The Table C list as the CSV gives it, and the lookup by descriptor: an
/// operator with a fixed `YYY` answers only that value, one written `YYY`
/// answers any value the fixed ones don't take.
#[test]
fn the_operators_match_the_csv() {
    let oracle = oracle();
    let rows = oracle["table_c"].as_array().unwrap();
    let shipped = operators();
    assert_eq!(shipped.len(), rows.len());
    for (op, row) in shipped.iter().zip(rows) {
        assert_eq!(u64::from(op.x()), row[0].as_u64().unwrap());
        assert_eq!(op.y().map(u64::from), row[1].as_u64());
        assert_eq!(op.name(), row[2].as_str().unwrap());
    }
    for x in 0..64u32 {
        for y in 0..256u32 {
            let descriptor = 200_000 + x * 1000 + y;
            let fixed = rows.iter().find(|r| {
                r[0].as_u64() == Some(u64::from(x)) && r[1].as_u64() == Some(u64::from(y))
            });
            let any = rows
                .iter()
                .find(|r| r[0].as_u64() == Some(u64::from(x)) && r[1].is_null());
            let expected = fixed.or(any).map(|r| r[2].as_str().unwrap());
            assert_eq!(
                operator(descriptor).map(|op| op.name()),
                expected,
                "{descriptor}"
            );
        }
    }
    // Not an operator descriptor at all.
    assert_eq!(operator(1001), None);
    assert_eq!(operator(301001), None);
    assert!(operator(201_130).is_some());
}

/// The worked case from the owner's measurement on #1992: 0 15 083 was added
/// in v36 with reference 0 and corrected to -8192 in v38.
#[test]
fn the_015083_correction_reads_by_version() {
    let v36 = element(15083, 36).unwrap();
    let v37 = element(15083, 37).unwrap();
    let v38 = element(15083, 38).unwrap();
    assert_eq!((v36.reference(), v37.reference()), (0, 0));
    assert_eq!(v38.reference(), -8192);
    assert_eq!(
        element(15083, LATEST_MASTER_TABLE_VERSION)
            .unwrap()
            .reference(),
        -8192
    );
}

/// Older definitions read with today's name where the old one only differs
/// in wording, keep their own where the descriptor named another element,
/// keep an old unit only where it meant something else, and never carry the
/// `(see Note N)` pointers older tables had.
#[test]
fn older_names_and_units_read_as_their_meaning() {
    for version in 0..=LATEST_MASTER_TABLE_VERSION {
        for descriptor in descriptors(0) {
            if let Some(e) = element(descriptor, version) {
                for text in [e.name(), e.unit()] {
                    assert!(
                        !text.to_lowercase().contains("see note"),
                        "{descriptor:06} at v{version}: {text:?}"
                    );
                }
            }
        }
    }
    let latest = |d| element(d, LATEST_MASTER_TABLE_VERSION).unwrap();
    // eccodes' capitals, reworded: today's name.
    let period = element(4024, 2).unwrap();
    assert_ne!(period.reference(), latest(4024).reference());
    assert_eq!(period.name(), latest(4024).name());
    // A descriptor that named another element up to v6.
    assert_eq!(element(2028, 6).unwrap().name(), "RADIOMETER IDENTIFIER");
    assert_ne!(latest(2028).name(), "RADIOMETER IDENTIFIER");
    // Energy up to v6, a flux from v13 on, which 7 to 12 read as.
    assert_eq!(element(14017, 6).unwrap().unit(), "J m-2");
    assert_eq!(element(14017, 12).unwrap().unit(), "W m-2");
    assert_eq!(element(14017, 13).unwrap().unit(), "W m-2");
    // A respelled unit with an older decode reads in today's spelling.
    assert_eq!(element(15083, 36).unwrap().unit(), latest(15083).unit());
}
