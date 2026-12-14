//! Local tables (#2054): the bundled DWD and ECMWF tables, and a file's own
//! tables messages, as NCEP's DX tables use them.
//!
//! The oracles are written by `tools/build_bufr_local_fixtures.py`, and
//! `fixtures/NOTICE.md` says where each comes from: eccodes 2.48.0 for the
//! DWD SYNOP (the pinned 2.34.1 agrees) and the ECMWF messages it encodes,
//! and eccodes 2.48.0 reading the NCEP data messages with the file's own
//! tables written as an eccodes local table, which is how NCEP's BUFRLIB
//! reads them. The fixtures are embedded, so the tests run under wasm32 as
//! well.
#![cfg(feature = "wmo-tables")]

use fieldglass_bufr::{BufrReader, Descriptor, ElementEntry, Entry, RefusalKind, Value};
use serde_json::Value as Json;

fn d(number: u32) -> Descriptor {
    Descriptor::from_fxxyyy(number).unwrap()
}

fn fixture(name: &str) -> (&'static [u8], &'static str) {
    match name {
        "dwd_synop" => (
            include_bytes!("fixtures/dwd_synop.bufr"),
            include_str!("fixtures/dwd_synop.bufr.values.json"),
        ),
        "ecmwf_local" => (
            include_bytes!("fixtures/ecmwf_local.bufr"),
            include_str!("fixtures/ecmwf_local.bufr.values.json"),
        ),
        "ncep_dx" => (
            include_bytes!("fixtures/ncep_dx.bufr"),
            include_str!("fixtures/ncep_dx.bufr.values.json"),
        ),
        _ => panic!("no fixture {name}"),
    }
}

fn reader(name: &str) -> BufrReader {
    BufrReader::from_bytes(fixture(name).0.to_vec()).unwrap()
}

/// The entries in the order `bufr_dump -jf` lists them.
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
            text == expected || text.trim_end_matches(' ') == expected.trim_end_matches(' ')
        }
        (Value::Number(number), Json::Number(expected)) => {
            let expected = expected.as_f64().unwrap();
            let unit = 10f64.powi(-entry.scale());
            (number - expected).abs() < unit / 2.0 || number == &expected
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

fn check_reader(name: &str, reader: &BufrReader) {
    let oracle: Json = serde_json::from_str(fixture(name).1).unwrap();
    let messages = oracle["messages"].as_array().unwrap();
    assert_eq!(reader.message_count(), messages.len(), "{name}");
    for (index, expected) in messages.iter().enumerate() {
        let message = reader.message(index).unwrap();
        assert_eq!(message.refusal(), None, "{name} message {index}");
        let subsets = expected["subsets"].as_array().unwrap();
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
                "{name} message {index} subset {s}"
            );
        }
    }
}

fn check_all(name: &str) {
    check_reader(name, &reader(name));
}

fn entries(reader: &BufrReader, index: usize, subset: usize) -> Vec<ElementEntry> {
    let subset = reader.subset(index, subset).unwrap();
    let mut flat = Vec::new();
    flatten(subset.entries(), &mut flat);
    flat.into_iter().cloned().collect()
}

/// Every message of the real DWD SYNOP uses DWD's local elements 0 20 237
/// to 0 20 239 under local table version 8, with no 2 06 before them, and
/// decodes with DWD's table to eccodes' values.
#[test]
fn the_dwd_synop_decodes_with_dwds_local_table() {
    check_all("dwd_synop");
    let reader = reader("dwd_synop");
    for message in reader.messages() {
        let visibility = entries(&reader, message.index(), 0)
            .into_iter()
            .find(|e| e.descriptor() == d(20237))
            .expect("0 20 237 in every message");
        let element = visibility.element().unwrap();
        assert!(element.is_local());
        assert_eq!((element.width(), element.unit()), (18, "m"));
    }
}

/// ECMWF's local tables: local elements and a local sequence under version
/// 1, version 101's own 0 07 065 in the WMO's range, and version 0.
#[test]
fn ecmwf_messages_decode_with_ecmwfs_local_tables() {
    check_all("ecmwf_local");
    let reader = reader("ecmwf_local");
    let first = entries(&reader, 0, 0);
    assert!(first[0].element().unwrap().is_local());
    // 0 01 007 and 0 01 031 inside local sequence 3 01 193 are the WMO's.
    let satellite = first.iter().find(|e| e.descriptor() == d(1007)).unwrap();
    assert!(!satellite.element().unwrap().is_local());
    // Version 101 defines 0 07 065 as a 16-bit height in metres, where the
    // WMO's is a 17-bit pressure in pascals: the local definition reads.
    let second = entries(&reader, 1, 0);
    let element = second[0].element().unwrap();
    assert_eq!(element.descriptor(), d(7065));
    assert!(element.is_local());
    assert_eq!((element.width(), element.unit()), (16, "m"));
}

/// The NCEP dump: two runs of DX tables messages, each read for the data
/// messages after it, against eccodes reading them with those tables.
#[test]
fn ncep_data_messages_decode_with_the_files_dx_tables() {
    check_all("ncep_dx");
    let reader = reader("ncep_dx");
    let tables: Vec<_> = reader.messages().iter().map(|m| m.file_tables()).collect();
    // Tables messages 0 to 3 and their end, 4, read with none; the two
    // dump-time messages and data messages 7 to 9 read with 0 to 3. The
    // second run, 10 to 12 and its end, 13, then data messages 14 and 15.
    let mut expected = vec![None; 5];
    expected.extend(vec![Some(0..=3); 5]);
    expected.extend(vec![None; 4]);
    expected.extend(vec![Some(10..=12); 2]);
    assert_eq!(tables, expected);
    // The bit-pad 0 63 255 after 2 06 001 is in the DX tables, so it reads.
    let first = entries(&reader, 7, 0);
    assert_eq!(first[0].descriptor(), d(63000));
    assert!(first[0].element().unwrap().is_local());
}

/// NCEP's files may be FORTRAN-blocked: each message between two four-octet
/// record lengths. The scan steps over them as over any bytes between
/// messages, so the same messages read the same values.
#[test]
fn a_fortran_blocked_dx_file_reads_the_same() {
    let plain = reader("ncep_dx");
    let bytes = fixture("ncep_dx").0;
    let mut blocked = Vec::new();
    for message in plain.messages() {
        let start = usize::try_from(message.offset()).unwrap();
        let len = usize::try_from(message.length().unwrap()).unwrap();
        let marker = u32::try_from(len).unwrap().to_be_bytes();
        blocked.extend_from_slice(&marker);
        blocked.extend_from_slice(&bytes[start..start + len]);
        blocked.extend_from_slice(&marker);
    }
    check_reader("ncep_dx", &BufrReader::from_bytes(blocked).unwrap());
}

/// A message from another center after a DX run isn't read with it: the
/// tables are the center's own.
#[test]
fn another_centers_message_is_not_read_with_a_files_tables() {
    let plain = reader("ncep_dx");
    let mut bytes = fixture("ncep_dx").0.to_vec();
    // Edition 3: section 1's sixth octet is the center.
    let at = usize::try_from(plain.message(7).unwrap().offset()).unwrap() + 8 + 5;
    assert_eq!(bytes[at], 7);
    bytes[at] = 8;
    let reader = BufrReader::from_bytes(bytes).unwrap();
    let message = reader.message(7).unwrap();
    assert_eq!(message.file_tables(), None);
    let refusal = message.refusal().expect("refused");
    assert_eq!(refusal.kind(), RefusalKind::Unsupported);
    // NCEP's own sequence, which only the file's tables define.
    assert_eq!(refusal.descriptor(), Some(d(363218)));
    assert!(
        refusal
            .reason()
            .contains("no local table version 0 of center 8, sub-center 3"),
        "{}",
        refusal.reason()
    );
    // The NCEP messages around it still read.
    assert_eq!(reader.message(8).unwrap().file_tables(), Some(0..=3));
}

// ---- hand-built messages --------------------------------------------------

/// Section 4's data, most significant bit first.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(mut self, value: u64, width: u32) -> Self {
        for i in (0..width).rev() {
            self.0.push((value >> i) & 1 == 1);
        }
        self
    }

    fn text(mut self, text: &str, chars: usize) -> Self {
        let mut bytes = text.as_bytes().to_vec();
        bytes.resize(chars, b' ');
        for b in bytes {
            self = self.put(u64::from(b), 8);
        }
        self
    }

    fn octets(&self) -> Vec<u8> {
        self.0
            .chunks(8)
            .map(|c| {
                c.iter()
                    .chain(std::iter::repeat(&false))
                    .take(8)
                    .fold(0u8, |a, &b| (a << 1) | u8::from(b))
            })
            .collect()
    }
}

fn section(body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(body.len() + 3).unwrap().to_be_bytes()[1..].to_vec();
    out.extend_from_slice(body);
    out
}

/// An edition 4 message of master table version 38.
fn message(
    center: u16,
    sub_center: u16,
    local_version: u8,
    category: u8,
    descriptors: &[u32],
    subsets: u16,
    data: &Bits,
) -> Vec<u8> {
    let mut s1 = vec![0];
    s1.extend_from_slice(&center.to_be_bytes());
    s1.extend_from_slice(&sub_center.to_be_bytes());
    s1.extend_from_slice(&[
        0,
        0,
        category,
        0,
        0,
        38,
        local_version,
        0x07,
        0xEA,
        12,
        14,
        6,
        0,
        0,
    ]);
    let mut s3 = vec![0];
    s3.extend_from_slice(&subsets.to_be_bytes());
    s3.push(0x80);
    for &n in descriptors {
        s3.extend_from_slice(&d(n).bits().to_be_bytes());
    }
    let mut s4 = vec![0];
    s4.extend(data.octets());
    let body = [section(&s1), section(&s3), section(&s4)].concat();
    let mut out = b"BUFR".to_vec();
    out.extend_from_slice(&u32::try_from(8 + body.len() + 4).unwrap().to_be_bytes()[1..]);
    out.push(4);
    out.extend(body);
    out.extend_from_slice(b"7777");
    out
}

/// One Table B entry as 3 00 004 spells it.
#[derive(Clone, Copy)]
struct Entry0<'a> {
    f: &'a str,
    x: &'a str,
    y: &'a str,
    unit: &'a str,
    scale: (&'a str, &'a str),
    reference: (&'a str, &'a str),
    width: &'a str,
}

const VALID: Entry0<'static> = Entry0 {
    f: "0",
    x: "63",
    y: "000",
    unit: "M",
    scale: ("+", "1"),
    reference: ("-", "100"),
    width: "16",
};

/// A tables message defining `entries` (Table B) and `sequences` (Table D,
/// each its `FXXYYY` and members), in BUFRLIB's DX layout.
fn tables_message(entries: &[Entry0<'_>], sequences: &[(&str, &[&str])]) -> Vec<u8> {
    let mut bits = Bits::default().put(entries.len() as u64, 8);
    for e in entries {
        bits = bits
            .text(e.f, 1)
            .text(e.x, 2)
            .text(e.y, 3)
            .text("TEST    AN ELEMENT", 32)
            .text("", 32)
            .text(e.unit, 24)
            .text(e.scale.0, 1)
            .text(e.scale.1, 3)
            .text(e.reference.0, 1)
            .text(e.reference.1, 10)
            .text(e.width, 3);
    }
    bits = bits.put(sequences.len() as u64, 8);
    for (number, members) in sequences {
        bits = bits
            .text(&number[..1], 1)
            .text(&number[1..3], 2)
            .text(&number[3..], 3)
            .text("TESTSEQ", 64)
            .put(members.len() as u64, 8);
        for m in *members {
            bits = bits.text(m, 6);
        }
    }
    message(
        7,
        3,
        1,
        11,
        &[
            101000, 31001, 300004, 105000, 31001, 300003, 205064, 101000, 31001, 30,
        ],
        1,
        &bits,
    )
}

/// A data message of NCEP's: 0 63 000, 16 bits, holding 1234.
fn data_message() -> Vec<u8> {
    message(7, 3, 0, 2, &[63000], 1, &Bits::default().put(1234, 16))
}

fn open(parts: &[Vec<u8>]) -> BufrReader {
    BufrReader::from_bytes(parts.concat()).unwrap()
}

fn number(reader: &BufrReader, index: usize) -> f64 {
    match entries(reader, index, 0)[0].value() {
        Value::Number(n) => *n,
        other => panic!("{other:?}"),
    }
}

/// A tables message's element reads in the message after it, with its
/// scale and reference value: (1234 - 100) / 10.
#[test]
fn a_tables_message_defines_an_element_for_the_messages_after_it() {
    let reader = open(&[tables_message(&[VALID], &[]), data_message()]);
    assert_eq!(reader.message(0).unwrap().refusal(), None);
    assert_eq!(reader.message(1).unwrap().file_tables(), Some(0..=0));
    assert!((number(&reader, 1) - 113.4).abs() < 1e-9);
    // Before any tables message, the element is unknown.
    let reader = open(&[data_message(), tables_message(&[VALID], &[])]);
    let refusal = reader.message(0).unwrap().refusal().unwrap();
    assert!(
        refusal
            .reason()
            .contains("no local table version 0 of center 7, sub-center 3"),
        "{}",
        refusal.reason()
    );
}

/// A sequence a tables message defines expands, and BUFRLIB's replication
/// sequence, a replication and its factor alone, repeats what follows it.
#[test]
fn a_tables_sequence_and_an_open_replication_expand() {
    let tables = tables_message(
        &[VALID],
        &[
            ("360002", &["101000", "031001"]),
            ("363001", &["360002", "063000"]),
        ],
    );
    let data = message(
        7,
        3,
        0,
        2,
        &[363001],
        1,
        &Bits::default().put(2, 8).put(1100, 16).put(1200, 16),
    );
    let reader = open(&[tables, data]);
    assert_eq!(reader.message(1).unwrap().refusal(), None);
    let subset = reader.subset(1, 0).unwrap();
    let [Entry::Replication(replication)] = subset.entries() else {
        panic!("{:?}", subset.entries());
    };
    assert_eq!(replication.repetitions().len(), 2);
    let values = entries(&reader, 1, 0);
    assert_eq!(values[1].value(), &Value::Number(100.0));
    assert_eq!(values[2].value(), &Value::Number(110.0));
}

/// A replication a tables sequence holds some, but not all, of the
/// descriptors for is the table's fault, as for a bundled table.
#[test]
fn a_tables_sequence_short_of_its_replication_is_refused() {
    let tables = tables_message(&[VALID], &[("363001", &["102000", "031001", "063000"])]);
    let data = message(7, 3, 0, 2, &[363001, 63000], 1, &Bits::default().put(0, 8));
    let reader = open(&[tables, data]);
    let refusal = reader.message(1).unwrap().refusal().unwrap();
    assert_eq!(refusal.kind(), RefusalKind::Unsupported);
    assert_eq!(refusal.descriptor(), Some(d(363001)));
    assert!(
        refusal
            .reason()
            .contains("the tables message 0 of this file"),
        "{}",
        refusal.reason()
    );
    // A delayed replication that ends its sequence without its factor is
    // the table's fault too: only a replication and factor together reach
    // past the sequence.
    let tables = tables_message(
        &[VALID],
        &[
            ("360001", &["101000"]),
            ("363001", &["360001", "031001", "063000"]),
        ],
    );
    let data = message(
        7,
        3,
        0,
        2,
        &[363001],
        1,
        &Bits::default().put(1, 8).put(0, 16),
    );
    let reader = open(&[tables, data]);
    let refusal = reader.message(1).unwrap().refusal().unwrap();
    assert_eq!(refusal.kind(), RefusalKind::Unsupported);
    assert_eq!(refusal.descriptor(), Some(d(360001)));
    assert!(
        refusal.reason().contains("delayed replication factor"),
        "{}",
        refusal.reason()
    );
}

/// A file's definition of a WMO element that reads a value exactly as the
/// WMO's does gives way to the WMO's, name and all; one that reads it
/// differently is the file's, and local.
#[test]
fn a_file_definition_coded_as_the_wmos_keeps_the_wmos() {
    // 0 12 101, temperature: K, scale 2, reference 0, 16 bits.
    let same = Entry0 {
        x: "12",
        y: "101",
        unit: "K",
        scale: ("+", "2"),
        reference: ("+", "0"),
        width: "16",
        ..VALID
    };
    let wider = Entry0 {
        width: "17",
        ..same
    };
    for (entry, width, local) in [(same, 16, false), (wider, 17, true)] {
        let reader = open(&[
            tables_message(&[entry], &[]),
            message(7, 3, 0, 2, &[12101], 1, &Bits::default().put(27315, width)),
        ]);
        let values = entries(&reader, 1, 0);
        let element = values[0].element().unwrap();
        assert_eq!(element.is_local(), local);
        assert_eq!(element.width(), width);
        assert_eq!(
            element.name() == "TEST    AN ELEMENT",
            local,
            "{}",
            element.name()
        );
        assert_eq!(values[0].value(), &Value::Number(273.15));
    }
}

/// A local element has no code meanings, even where the WMO's element of
/// the same descriptor has a code table: the local table's own code
/// tables aren't bundled.
#[cfg(feature = "code-tables")]
#[test]
fn a_local_code_table_element_has_no_meanings() {
    // 0 20 003, present weather: the WMO's is a 10-bit code table.
    let weather = Entry0 {
        x: "20",
        y: "003",
        unit: "CODE TABLE",
        scale: ("+", "0"),
        reference: ("+", "0"),
        width: "12",
        ..VALID
    };
    let reader = open(&[
        tables_message(&[weather], &[]),
        message(7, 3, 0, 2, &[20003], 1, &Bits::default().put(5, 12)),
    ]);
    let values = entries(&reader, 1, 0);
    assert!(values[0].element().unwrap().is_local());
    assert_eq!(values[0].value(), &Value::Number(5.0));
    assert!(values[0].meanings().is_empty());
    // The WMO's reads 5 as a code figure with a meaning.
    let reader = open(&[message(
        7,
        3,
        0,
        2,
        &[20003],
        1,
        &Bits::default().put(5, 10),
    )]);
    assert!(!entries(&reader, 0, 0)[0].meanings().is_empty());
}

/// Consecutive tables messages add up; a later run replaces the earlier;
/// a tables message of no subsets ends a run.
#[test]
fn runs_of_tables_messages_add_up_and_replace() {
    let other = Entry0 { y: "001", ..VALID };
    let wider = Entry0 {
        width: "20",
        ..VALID
    };
    let end = message(7, 3, 1, 11, &[101000, 31001, 300004], 0, &Bits::default());
    let reader = open(&[
        tables_message(&[VALID], &[]),
        tables_message(&[other], &[]),
        data_message(),
        end.clone(),
        tables_message(&[wider], &[]),
        end,
        message(7, 3, 0, 2, &[63000], 1, &Bits::default().put(1234, 20)),
    ]);
    assert_eq!(reader.message(2).unwrap().file_tables(), Some(0..=1));
    assert!((number(&reader, 2) - 113.4).abs() < 1e-9);
    assert_eq!(reader.message(6).unwrap().file_tables(), Some(4..=4));
    assert_eq!(entries(&reader, 6, 0)[0].width(), 20);
    // A tables message of another center starts its own run, which
    // replaces the first: center 7's data message after it has none.
    let center_8 = |mut bytes: Vec<u8>| {
        // Edition 4: section 1's octets 5 and 6 are the center.
        bytes[8 + 5] = 8;
        bytes
    };
    let reader = open(&[
        tables_message(&[VALID], &[]),
        center_8(tables_message(&[VALID], &[])),
        data_message(),
        center_8(data_message()),
    ]);
    assert_eq!(reader.message(2).unwrap().file_tables(), None);
    assert_eq!(reader.message(3).unwrap().file_tables(), Some(1..=1));
}

/// Hostile tables messages are refused, naming why, and add nothing.
#[test]
fn a_malformed_tables_message_is_refused_and_applies_nothing() {
    let cases: [(Entry0<'_>, &str, RefusalKind); 8] = [
        (
            Entry0 { f: "9", ..VALID },
            "not a descriptor",
            RefusalKind::Malformed,
        ),
        (
            Entry0 { f: "1", ..VALID },
            "neither a Table B nor a Table D",
            RefusalKind::Malformed,
        ),
        (
            Entry0 { x: "6A", ..VALID },
            "not a descriptor",
            RefusalKind::Malformed,
        ),
        (
            Entry0 {
                width: "000",
                ..VALID
            },
            "0 bits wide",
            RefusalKind::Malformed,
        ),
        (
            Entry0 {
                width: "X",
                ..VALID
            },
            "not a number",
            RefusalKind::Malformed,
        ),
        (
            Entry0 {
                scale: ("*", "1"),
                ..VALID
            },
            "neither + nor -",
            RefusalKind::Malformed,
        ),
        (
            Entry0 {
                scale: ("-", "999"),
                ..VALID
            },
            "-128 to 127",
            RefusalKind::Unsupported,
        ),
        (
            Entry0 {
                unit: "CCITT IA5",
                width: "12",
                ..VALID
            },
            "whole number of characters",
            RefusalKind::Malformed,
        ),
    ];
    for (entry, says, kind) in cases {
        let reader = open(&[tables_message(&[entry], &[]), data_message()]);
        let refusal = reader.message(0).unwrap().refusal().expect("refused");
        assert_eq!(refusal.kind(), kind, "{}", refusal.reason());
        assert!(refusal.reason().contains(says), "{}", refusal.reason());
        assert_eq!(reader.message(1).unwrap().file_tables(), None);
        assert!(reader.message(1).unwrap().refusal().is_some());
    }
    // A member that isn't a descriptor.
    let reader = open(&[
        tables_message(&[], &[("363001", &["06300X"])]),
        data_message(),
    ]);
    assert!(reader.message(0).unwrap().refusal().is_some());
    // An entry defined twice, differently.
    let wider = Entry0 {
        width: "20",
        ..VALID
    };
    let reader = open(&[
        tables_message(&[VALID], &[]),
        tables_message(&[wider], &[]),
        data_message(),
    ]);
    let refusal = reader.message(1).unwrap().refusal().expect("refused");
    assert!(
        refusal
            .reason()
            .contains("again, differently from in tables message 0"),
        "{}",
        refusal.reason()
    );
    assert_eq!(reader.message(2).unwrap().file_tables(), Some(0..=0));
    assert!((number(&reader, 2) - 113.4).abs() < 1e-9);
    // Within one message, differently, is refused; the same way twice is
    // one definition.
    let reader = open(&[tables_message(&[VALID, wider], &[]), data_message()]);
    let refusal = reader.message(0).unwrap().refusal().expect("refused");
    assert!(
        refusal.reason().contains("earlier in the same message"),
        "{}",
        refusal.reason()
    );
    let reader = open(&[tables_message(&[VALID, VALID], &[]), data_message()]);
    assert_eq!(reader.message(0).unwrap().refusal(), None);
    assert!((number(&reader, 1) - 113.4).abs() < 1e-9);
}

/// An empty Table D entry defines nothing: NCEP's tables list 3 03 051 and
/// 3 03 054 so, and the master table's definition stays.
#[test]
fn an_empty_tables_sequence_keeps_the_masters() {
    let reader = open(&[
        tables_message(&[VALID], &[("301001", &[])]),
        message(
            7,
            3,
            0,
            2,
            &[301001],
            1,
            &Bits::default().put(10, 7).put(384, 10),
        ),
    ]);
    assert_eq!(reader.message(1).unwrap().refusal(), None);
    let values = entries(&reader, 1, 0);
    assert_eq!(values.len(), 2);
    assert_eq!(values[0].descriptor(), d(1001));
}

/// A local descriptor from a center or version this reader has no table for
/// is refused, naming the center and the local table version.
#[test]
fn a_local_table_this_reader_lacks_is_named() {
    let cases = [(78, 0, 9), (78, 999, 8), (254, 0, 1), (7, 0, 0)];
    // One file of them all, whose messages share one descriptor list: each
    // is still named for its own center and version.
    let all: Vec<_> = cases
        .iter()
        .map(|&(center, sub_center, version)| {
            message(
                center,
                sub_center,
                version,
                0,
                &[20237],
                1,
                &Bits::default().put(0, 18),
            )
        })
        .collect();
    let together = open(&all);
    for (index, (center, sub_center, version)) in cases.into_iter().enumerate() {
        let refusal = together.message(index).unwrap().refusal().unwrap();
        let expected =
            format!("no local table version {version} of center {center}, sub-center {sub_center}");
        assert!(refusal.reason().contains(&expected), "{}", refusal.reason());
    }
    for (center, sub_center, version) in cases {
        let bytes = message(
            center,
            sub_center,
            version,
            0,
            &[20237],
            1,
            &Bits::default().put(0, 18),
        );
        let reader = open(&[bytes]);
        let refusal = reader.message(0).unwrap().refusal().expect("refused");
        assert_eq!(refusal.kind(), RefusalKind::Unsupported);
        assert_eq!(refusal.descriptor(), Some(d(20237)));
        let expected =
            format!("no local table version {version} of center {center}, sub-center {sub_center}");
        assert!(refusal.reason().contains(&expected), "{}", refusal.reason());
    }
    // DWD's own key reads.
    let bytes = message(78, 0, 8, 0, &[20237], 1, &Bits::default().put(5000, 18));
    let reader = open(&[bytes]);
    assert_eq!(reader.message(0).unwrap().refusal(), None);
    assert_eq!(entries(&reader, 0, 0)[0].value(), &Value::Number(5000.0));
}
