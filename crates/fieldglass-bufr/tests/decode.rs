//! Section 4 of uncompressed messages, read subset by subset, against each
//! fixture's `.values.json` (#1995).
//!
//! The oracles are written by `tools/build_bufr_decode_fixtures.py`: eccodes
//! 2.48.0's values at full precision for the real fixtures (which the pinned
//! 2.34.1 agrees with as far as `bufr_dump -jf` prints) and for the messages
//! eccodes encodes, and the specification's values for the messages built by
//! hand. `fixtures/NOTICE.md` says which is which, and where eccodes reads a
//! case differently. The fixtures are embedded, so the tests run under wasm32
//! as well.
#![cfg(feature = "wmo-tables")]

use fieldglass_bufr::{
    BufrReader, Descriptor, ElementEntry, Entry, FieldglassError, RefusalKind, Value,
};
use serde_json::Value as Json;

fn d(number: u32) -> Descriptor {
    Descriptor::from_fxxyyy(number).unwrap()
}

fn fixture(name: &str) -> (&'static [u8], &'static str) {
    match name {
        "dwd_temp" => (
            include_bytes!("fixtures/dwd_temp.bufr"),
            include_str!("fixtures/dwd_temp.bufr.values.json"),
        ),
        "ecmwf_tc_tracks" => (
            include_bytes!("fixtures/ecmwf_tc_tracks.bufr"),
            include_str!("fixtures/ecmwf_tc_tracks.bufr.values.json"),
        ),
        "operators" => (
            include_bytes!("fixtures/operators.bufr"),
            include_str!("fixtures/operators.bufr.values.json"),
        ),
        "replications" => (
            include_bytes!("fixtures/replications.bufr"),
            include_str!("fixtures/replications.bufr.values.json"),
        ),
        "divergences" => (
            include_bytes!("fixtures/divergences.bufr"),
            include_str!("fixtures/divergences.bufr.values.json"),
        ),
        _ => panic!("no fixture {name}"),
    }
}

fn reader(name: &str) -> BufrReader {
    BufrReader::from_bytes(fixture(name).0.to_vec()).unwrap()
}

/// One entry as the oracle flattens it: the descriptor, and the entry.
fn flatten<'a>(entries: &'a [Entry], out: &mut Vec<&'a ElementEntry>) {
    for entry in entries {
        match entry {
            Entry::Element(element) => out.push(element),
            Entry::Replication(replication) => {
                out.extend(replication.factor());
                for repetition in replication.repetitions() {
                    flatten(repetition, out);
                }
            }
            // `bufr_dump -jf` doesn't list them.
            Entry::NewReference(_) => {}
            other => panic!("an entry this test doesn't know: {other:?}"),
        }
    }
}

/// Whether `entry` is what the oracle's `[code, value]` says.
fn same(entry: &ElementEntry, code: &Json, value: &Json) -> Result<(), String> {
    let found = entry.descriptor().fxxyyy();
    if code.as_u64() != Some(u64::from(found)) && !(code == "text" && found / 1000 == 205) {
        return Err(format!("descriptor {found}, oracle {code}"));
    }
    let ok = match (entry.value(), value) {
        (Value::Missing, Json::Null) => true,
        (Value::Text(text), Json::String(expected)) => {
            // eccodes drops trailing spaces from what it prints.
            text == expected || text.trim_end_matches(' ') == expected.trim_end_matches(' ')
        }
        (Value::Number(number), Json::Number(expected)) => {
            // Half a unit of the last place: two different stored values
            // never fall within it.
            let expected = expected.as_f64().unwrap();
            let unit = 10f64.powi(-entry.scale());
            (number - expected).abs() < unit / 2.0 || number == &expected
        }
        (Value::Skipped, Json::Object(skipped)) => {
            skipped.get("skipped").and_then(Json::as_u64) == Some(u64::from(entry.width()))
        }
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{} is {:?}, oracle {value}",
            entry.descriptor(),
            entry.value()
        ))
    }
}

/// Every subset of message `index` of fixture `name` against its oracle.
fn check_message(name: &str, index: usize) {
    let reader = reader(name);
    let oracle: Json = serde_json::from_str(fixture(name).1).unwrap();
    let expected = &oracle["messages"][index];
    let subsets = expected["subsets"].as_array().unwrap();
    let message = reader.message(index).unwrap();
    assert_eq!(
        usize::from(message.description().unwrap().subset_count()),
        subsets.len(),
        "{name} message {index}"
    );
    for (s, values) in subsets.iter().enumerate() {
        let subset = reader
            .subset(index, s)
            .unwrap_or_else(|e| panic!("{name} message {index} subset {s}: {e}"));
        let mut flat = Vec::new();
        flatten(subset.entries(), &mut flat);
        let values = values.as_array().unwrap();
        for (at, (entry, pair)) in flat.iter().zip(values).enumerate() {
            if let Err(why) = same(entry, &pair[0], &pair[1]) {
                panic!("{name} message {index} subset {s} entry {at}: {why}");
            }
        }
        assert_eq!(
            flat.len(),
            values.len(),
            "{name} message {index} subset {s}: entry count"
        );
    }
}

fn check_all(name: &str) {
    let count = reader(name).message_count();
    assert!(count > 0);
    for index in 0..count {
        check_message(name, index);
    }
}

/// The DWD radiosonde: 2035 values in one subset, through 3 09 056's two
/// delayed replications (0 31 002 and 0 31 001), against eccodes.
#[test]
fn the_temp_values_match_eccodes() {
    check_all("dwd_temp");
    // A spot check that doesn't go through the oracle file: the station,
    // its position, and the first level's pressure.
    let subset = reader("dwd_temp").subset(0, 0).unwrap();
    let mut flat = Vec::new();
    flatten(subset.entries(), &mut flat);
    let value = |code: u32| {
        flat.iter()
            .find(|e| e.descriptor() == d(code))
            .map(|e| e.value().clone())
    };
    assert_eq!(value(1002), Some(Value::Number(618.0)));
    // Twenty characters, the serial number's eight and twelve spaces.
    assert_eq!(
        value(1081),
        Some(Value::Text(format!("X1312122{}", " ".repeat(12))))
    );
    assert_eq!(value(31002), Some(Value::Number(198.0)));
    let Some(Value::Number(latitude)) = value(5001) else {
        panic!("no latitude");
    };
    assert!((latitude - 48.70488).abs() < 1e-9, "{latitude}");
}

/// ECMWF's cyclone tracks: eleven messages of one subset each.
#[test]
fn the_cyclone_track_values_match_eccodes() {
    check_all("ecmwf_tc_tracks");
}

/// ECC-2189: 2 01 and 2 02 change an element's width and scale, a missing
/// value at the changed width is all ones of it, and 2 01 000 then 2 02 000
/// cancel them one at a time.
#[test]
fn operators_201_and_202_change_width_and_scale_until_cancelled() {
    check_message("operators", 0);
    let subset = reader("operators").subset(0, 0).unwrap();
    let Entry::Element(first) = &subset.entries()[0] else {
        panic!()
    };
    assert_eq!((first.width(), first.scale()), (16 + 6, 2 + 2));
    let Entry::Element(third) = &subset.entries()[2] else {
        panic!()
    };
    assert_eq!((third.width(), third.scale()), (16, 4));
}

/// 2 03: the elements between 2 03 012 and 2 03 255 define new reference
/// values, 12 bits with a sign bit, which apply until 2 03 000.
#[test]
fn operator_203_defines_reference_values_until_cancelled() {
    check_message("operators", 1);
    let subset = reader("operators").subset(1, 0).unwrap();
    let references: Vec<_> = subset
        .entries()
        .iter()
        .filter_map(|e| match e {
            Entry::NewReference(r) => Some((r.descriptor().fxxyyy(), r.width(), r.reference())),
            _ => None,
        })
        .collect();
    assert_eq!(references, [(12101, 12, -2000), (7004, 12, -1000)]);
}

/// 2 07 002: scale + 2, reference x 100, width + (10 x 2 + 2) / 3 = 7.
#[test]
fn operator_207_increases_scale_reference_and_width() {
    check_message("operators", 2);
    let subset = reader("operators").subset(2, 0).unwrap();
    let Entry::Element(first) = &subset.entries()[0] else {
        panic!()
    };
    assert_eq!((first.width(), first.scale()), (23, 4));
}

/// 2 08 030: a character element is 30 characters wide until 2 08 000, and
/// all ones in every octet is missing.
#[test]
fn operator_208_changes_a_character_width() {
    check_message("operators", 3);
}

/// 2 05 004: four characters with no descriptor of their own, kept with
/// their trailing space.
#[test]
fn operator_205_inserts_characters() {
    check_message("operators", 4);
}

/// 2 06 020 before 0 63 255, which no table defines: its 20 bits are
/// skipped and it is listed with no value. 2 06 012 before 0 12 101, which
/// Table B defines: read at 12 bits, reference 0, scale 0.
#[test]
fn operator_206_skips_a_local_element_and_describes_a_known_one() {
    check_message("operators", 5);
    let subset = reader("operators").subset(5, 0).unwrap();
    let Entry::Element(local) = &subset.entries()[0] else {
        panic!()
    };
    assert_eq!(local.element(), None);
    assert_eq!(local.value(), &Value::Skipped);
}

/// All ones is missing for a number, a code table, a flag table and text,
/// at the element's width; at a width of 1 bit it is the value 1.
#[test]
fn missing_values_are_all_ones_except_at_one_bit() {
    check_message("operators", 6);
}

/// ECC-971: a fixed replication nested in a fixed replication.
#[test]
fn fixed_replications_nest() {
    check_message("replications", 0);
}

/// 0 31 000 (1 bit), 0 31 001 (8 bits) and 0 31 002 (16 bits), each giving
/// its count from the data.
#[test]
fn each_delayed_replication_factor_reads_its_count() {
    check_message("replications", 1);
    let subset = reader("replications").subset(1, 0).unwrap();
    let counts: Vec<_> = subset
        .entries()
        .iter()
        .filter_map(|e| match e {
            Entry::Replication(r) => {
                let factor = r.factor().unwrap();
                Some((
                    factor.descriptor().fxxyyy(),
                    factor.width(),
                    r.repetitions().len(),
                ))
            }
            _ => None,
        })
        .collect();
    assert_eq!(counts, [(31000, 1, 1), (31001, 8, 3), (31002, 16, 5)]);
}

/// ECC-2195: 3 06 017 ends with 0 08 034 after its delayed replication.
#[test]
fn a_descriptor_after_a_delayed_replication_in_a_sequence_is_read() {
    check_message("replications", 2);
}

/// ECC-2300: a delayed factor of 0 reads nothing, and the descriptors after
/// the replication read on from there.
#[test]
fn a_delayed_factor_of_zero_reads_nothing() {
    check_message("replications", 3);
}

/// ECC-2153: nested delayed replications whose inner factor is 0, two and
/// three levels deep. eccodes 2.34.1 loses the rest of the subset in the
/// second.
#[test]
fn nested_delayed_replications_with_an_empty_inner_one() {
    check_message("replications", 4);
    check_message("replications", 5);
}

/// Three subsets with their own factors, read in any order. A 2 01 left in
/// force at the end of one subset ends with it (Table C note 1).
#[test]
fn subsets_read_in_any_order_and_each_starts_afresh() {
    check_message("replications", 6);
    let reader = reader("replications");
    let last = reader.subset(6, 2).unwrap();
    let first = reader.subset(6, 0).unwrap();
    assert_eq!(reader.subset(6, 2).unwrap(), last);
    assert_eq!(reader.subset(6, 0).unwrap(), first);
    assert!(matches!(
        reader.subset(6, 3),
        Err(FieldglassError::OutOfRange { index: 3, bound: 3 })
    ));
}

/// Table C note 10: operators aren't applied to class 31, so the 0 31 001
/// factor read under 2 01 130 is 8 bits, as Table B gives it. eccodes
/// 2.34.1 widens it; 2.48.0 reads it as here.
#[test]
fn a_replication_factor_keeps_its_width_under_201() {
    check_message("divergences", 0);
}

/// Table B note 127: 0 31 011 reads its single element once and repeats
/// it. 0 31 012 does the same for two descriptors, which generalizes the
/// note. eccodes reads them as replications, the data once per repetition.
#[test]
fn delayed_repetition_reads_the_data_once() {
    check_message("divergences", 1);
}

/// Table C, 2 06: YYY bits are described by the one descriptor after it, a
/// code table element here, and the element after that reads as Table B
/// gives it. eccodes reads that next element at the 2 06 width too.
#[test]
fn operator_206_describes_a_code_table_element_at_its_width() {
    check_message("divergences", 2);
}

/// A message refused in the listing, such as a DWD SYNOP with a local
/// descriptor and no 2 06, fails a subset read with that refusal.
#[test]
fn a_refused_message_fails_with_its_refusal() {
    let bytes = include_bytes!("fixtures/dwd_synop.bufr").to_vec();
    let reader = BufrReader::from_bytes(bytes).unwrap();
    for message in reader.messages() {
        let refusal = message.refusal().unwrap();
        assert_eq!(refusal.kind(), RefusalKind::Unsupported);
        assert_eq!(refusal.descriptor(), Some(d(20237)));
        let error = reader.subset(message.index(), 0).unwrap_err();
        assert!(error.to_string().contains("0 20 237"), "{error}");
    }
}

/// Compressed messages are #1996's.
#[test]
fn a_compressed_message_is_not_read_yet() {
    let bytes = include_bytes!("fixtures/ecmwf_tc_ensemble.bufr").to_vec();
    let reader = BufrReader::from_bytes(bytes).unwrap();
    let error = reader.subset(0, 0).unwrap_err();
    assert!(
        matches!(error.kind(), FieldglassError::UnsupportedSection(_)),
        "{error}"
    );
}

/// Code and flag table meanings, for an element whose table the build has.
#[cfg(feature = "code-tables")]
#[test]
fn code_and_flag_values_carry_their_meanings() {
    use fieldglass_bufr::tables::Figure;
    let subset = reader("dwd_temp").subset(0, 0).unwrap();
    let mut flat = Vec::new();
    flatten(subset.entries(), &mut flat);
    let find = |code: u32| *flat.iter().find(|e| e.descriptor() == d(code)).unwrap();
    // 0 02 013, solar and infrared radiation correction, 4.
    let correction = find(2013);
    assert_eq!(correction.value(), &Value::Number(4.0));
    let meanings = correction.meanings();
    assert_eq!(meanings.len(), 1);
    assert!(matches!(
        meanings[0].figure(),
        Figure::Code {
            first: 4,
            last: 4,
            ..
        }
    ));
    assert_eq!(
        meanings[0].name(),
        "Solar and infrared corrected automatically by radiosonde system"
    );
    // 0 02 011, radiosonde type, is in Common Code Table C-2, which the
    // build doesn't hold.
    assert!(find(2011).meanings().is_empty());
    // 0 08 042, extended vertical sounding significance, 18 bits: 14336 is
    // bits 5, 6 and 7 counted from the most significant.
    let significance = flat
        .iter()
        .find(|e| e.descriptor() == d(8042) && e.value() == &Value::Number(14336.0))
        .unwrap();
    let bits: Vec<_> = significance
        .meanings()
        .iter()
        .map(|m| match m.figure() {
            Figure::Bits { first, last, .. } => (first, last),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(bits, [(5, 5), (6, 6), (7, 7)]);
    // A number has none.
    assert!(find(1002).meanings().is_empty());
}
