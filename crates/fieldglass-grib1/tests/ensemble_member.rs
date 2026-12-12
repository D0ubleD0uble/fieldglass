//! The ensemble member a GRIB1 message names in its center's PDS extension
//! (#1793): ECMWF's local definitions 1 and 36 (octet 50) and NCEP's ensemble
//! extension (octets 41 to 43), against eccodes 2.34.1.
//!
//! The fixtures and `ensemble_member.eccodes.ref.json` are built by
//! `tools/build_grib1_ensemble_member_fixtures.py` (see `fixtures/NOTICE.md`).

use fieldglass_grib1::Grib1Reader;
use serde_json::Value;

const ECMWF: &[u8] = include_bytes!("fixtures/ensemble_member_ecmwf.grib1");
const NCEP: &[u8] = include_bytes!("fixtures/ensemble_member_ncep.grib1");
const ORACLE: &str = include_str!("fixtures/ensemble_member.eccodes.ref.json");

fn members(bytes: &[u8]) -> Vec<Option<u8>> {
    let reader = Grib1Reader::from_bytes(bytes.to_vec()).expect("reader");
    (0..reader.messages.len())
        .map(|i| reader.ensemble_member(i).expect("in range"))
        .collect()
}

/// eccodes' rows for one fixture.
fn oracle(name: &str) -> Vec<Value> {
    let doc: Value = serde_json::from_str(ORACLE).expect("JSON");
    doc[name].as_array().expect("rows").clone()
}

fn int(row: &Value, key: &str) -> Option<u8> {
    row[key]
        .as_u64()
        .map(|n| u8::try_from(n).expect("an octet"))
}

/// An ECMWF message is a member where eccodes maps it to template 4.1 or
/// 4.11 (one member of an ensemble): a local definition 1 or 36 that is
/// neither an ensemble mean nor a spread, from an ensemble of a stated size.
/// Its member is eccodes' `number`. Every other message has none, though
/// eccodes still reads a `number` (0 for an analysis, 7 for a `pf` with no
/// ensemble size).
#[test]
fn an_ecmwf_member_is_eccodes_number_where_eccodes_reads_a_member() {
    let rows = oracle("ensemble_member_ecmwf.grib1");
    let ours = members(ECMWF);
    assert_eq!(ours.len(), rows.len());
    for (i, (row, member)) in rows.iter().zip(&ours).enumerate() {
        let template = row["productDefinitionTemplateNumber"].as_u64();
        let expected = matches!(template, Some(1 | 11))
            .then(|| int(row, "number"))
            .flatten();
        assert_eq!(*member, expected, "message {i}: {row}");
    }
    // The cases the oracle holds, by name, so a fixture rebuilt wrong shows.
    assert_eq!(
        ours,
        vec![
            Some(7), // pf 7 of 50
            Some(0), // cf, the control
            None,    // em
            None,    // es
            None,    // an, no ensemble
            None,    // pf 7, no ensemble size
            Some(3), // local definition 36
            Some(7), // Rome, sub-center 98: ECMWF's definition
            None,    // Rome, its own sub-center
        ]
    );
}

/// An NCEP member is what NCEP's own GRIB1-to-GRIB2 converter (`cnvgrib`,
/// `pds2pdtens`) writes as template 4.1's perturbation number: 0 for a
/// control (type 1), and the identification number for a negatively or
/// positively perturbed forecast (types 2 and 3). A cluster (4) or the whole
/// ensemble (5) is no member. eccodes defines no `number` here; it is the
/// oracle for the octets, `type` and `identificationNumber`.
#[test]
fn an_ncep_member_is_read_from_its_type_and_identification_number() {
    let rows = oracle("ensemble_member_ncep.grib1");
    let ours = members(NCEP);
    assert_eq!(ours.len(), rows.len());
    for (i, (row, member)) in rows.iter().zip(&ours).enumerate() {
        assert!(row["number"].is_null(), "eccodes reads no number: {row}");
        let ncep = row["centre"] == "kwbc" && int(row, "localDefinitionNumber") == Some(1);
        let expected = match (ncep, int(row, "type")) {
            (true, Some(1)) => Some(0),
            (true, Some(2 | 3)) => int(row, "identificationNumber"),
            _ => None,
        };
        assert_eq!(*member, expected, "message {i}: {row}");
    }
    assert_eq!(
        ours,
        vec![
            Some(0), // high-resolution control
            Some(0), // low-resolution control
            Some(1), // n1
            Some(1), // p1
            Some(5), // p5
            None,    // the whole ensemble's mean
            None,    // a cluster
            None,    // UKMO's octets
        ]
    );
}

/// The member is the scan's, read from the PDS it already holds, so it reads
/// the same from a reader built at one message's offset.
#[test]
fn a_reader_at_one_message_reads_its_member() {
    let scanned = Grib1Reader::from_bytes(NCEP.to_vec()).expect("reader");
    let offset = scanned.messages[4].byte_offset;
    let at = Grib1Reader::from_message_at(NCEP.to_vec(), offset).expect("reader");
    assert_eq!(at.ensemble_member(0).expect("in range"), Some(5));
}

#[test]
fn an_index_past_the_end_is_an_error() {
    let reader = Grib1Reader::from_bytes(ECMWF.to_vec()).expect("reader");
    assert!(reader.ensemble_member(reader.messages.len()).is_err());
}

/// Every message a 28-octet PDS, or an extension from a center that writes
/// no member here, has none: the committed corpus, none of which is a member.
#[test]
fn a_message_with_no_member_extension_has_none() {
    for bytes in [
        &include_bytes!("fixtures/ecmwf_lfpw_msg0.grib1")[..], // 28 octets
        &include_bytes!("fixtures/cmc_wind_300_2010052400_p012.grib")[..], // CMC, 40 octets
        &include_bytes!("fixtures/j_consecutive_latlon.grib1")[..], // ECMWF analysis
        &include_bytes!("fixtures/spectral_simple_t63.grib1")[..], // ECMWF analysis
    ] {
        assert_eq!(members(bytes), vec![None]);
    }
}
