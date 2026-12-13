//! The ensemble member a GRIB1 message names in its center's PDS extension
//! (#1793): ECMWF's local definitions (from octet 50) and NCEP's ensemble
//! extension (octets 41 to 43), against eccodes.
//!
//! The fixtures and `ensemble_member.eccodes.ref.json` are built by
//! `tools/build_grib1_ensemble_member_fixtures.py` (see `fixtures/NOTICE.md`).
//! The ECMWF member oracle is the eccodes wheel's, since the pinned 2.34.1
//! predates ECC-1954 (2.39.0).

use fieldglass_grib1::Grib1Reader;
use serde_json::Value;

const ECMWF: &[u8] = include_bytes!("fixtures/ensemble_member_ecmwf.grib1");
const NCEP: &[u8] = include_bytes!("fixtures/ensemble_member_ncep.grib1");
const ORACLE: &str = include_str!("fixtures/ensemble_member.eccodes.ref.json");

fn members(bytes: &[u8]) -> Vec<Option<u8>> {
    let reader = Grib1Reader::from_bytes(bytes.to_vec()).expect("reader");
    (0..reader.messages().len())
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

/// The ECMWF messages where Fieldglass and the eccodes wheel differ, by
/// index, each on purpose:
///
/// - 14, local definition 16 with number 300: eccodes reads member 300, and
///   `ensemble_member` is a `u8`, so it has none.
/// - 21, local definition 1, the ensemble mean (`em`) of `tp`: eccodes maps
///   `em` to template 4.2 (a derived forecast), and then, for a parameter it
///   converts as an accumulation (ECC-457), to 4.8, which ECC-1954 turns into
///   the member template 4.11. The MARS type says it is the mean, so it has
///   none, as the mean of `2t` (message 2) has none in eccodes too.
/// - 24 and 25, the ensemble mean in local definitions 40 and 14: eccodes
///   maps any MARS type there to template 4.1 once the ensemble size is above
///   0. A mean is no perturbed member, so it has none, as in definition 1.
/// - 30, local definition 19 with MARS type `sot` (shift of tails): eccodes
///   maps it to template 4.1, but its number is a quantile, as for `efi`
///   (message 20, which eccodes reads no member from), so it has none.
const DIVERGES: [usize; 5] = [14, 21, 24, 25, 30];

/// An ECMWF message is a member where the eccodes wheel maps it to template
/// 4.1 or 4.11 (one member of an ensemble), and its member is then eccodes'
/// `number`. Every other message has none, though eccodes still reads a
/// `number` from most (0 for an analysis, 7 for a `pf` with no ensemble
/// size).
#[test]
fn an_ecmwf_member_is_eccodes_number_where_eccodes_reads_a_member() {
    let rows = oracle("ensemble_member_ecmwf.grib1");
    let ours = members(ECMWF);
    assert_eq!(ours.len(), rows.len());
    for (i, (row, member)) in rows.iter().zip(&ours).enumerate() {
        let wheel = &row["wheel"];
        let template = wheel["productDefinitionTemplateNumber"].as_u64();
        let eccodes_member = matches!(template, Some(1 | 11))
            .then(|| wheel["number"].as_u64())
            .flatten();
        let ours = member.map(u64::from);
        if DIVERGES.contains(&i) {
            assert!(eccodes_member.is_some(), "message {i}: {row}");
            assert_eq!(ours, None, "message {i}: {row}");
        } else {
            assert_eq!(ours, eccodes_member, "message {i}: {row}");
        }
    }
    // The cases the oracle holds, by name, so a fixture rebuilt wrong shows.
    assert_eq!(
        ours,
        vec![
            Some(7),  // pf 7 of 50
            Some(0),  // cf, the control
            None,     // em
            None,     // es
            None,     // an, no ensemble
            None,     // pf 7, no ensemble size
            Some(3),  // local definition 36
            Some(7),  // Rome, sub-center 98: ECMWF's definition
            None,     // Rome, its own sub-center
            Some(4),  // local definition 14
            Some(5),  // local definition 40
            None,     // local definition 40, no ensemble size
            Some(6),  // local definition 50
            Some(9),  // local definition 16, two-octet number, size at 63
            None,     // local definition 16, number 300
            Some(11), // local definition 23, size at 81
            Some(8),  // local definition 15, a member whatever its size
            Some(2),  // local definition 30, a member whatever its size
            None,     // local definition 30, es
            None,     // local definition 13, wave spectra
            None,     // local definition 19, a quantile
            None,     // the mean of tp
            None,     // local definition 16, no ensemble size (octets 63-64)
            None,     // local definition 23, no ensemble size (octets 81-82)
            None,     // local definition 40, em
            None,     // local definition 14, em
            Some(3),  // local definition 218, a member at any size
            Some(4),  // local definition 244
            None,     // local definition 244, no ensemble size
            Some(5),  // local definition 245
            None,     // local definition 19, sot: a quantile
        ]
    );
}

/// The pinned eccodes 2.34.1 reads a member only from local definitions 1,
/// 15, 18, 26, 30, 36 and 218: the rest are ECC-1954's, which is why the
/// member oracle is the wheel's.
#[test]
fn the_pin_reads_fewer_members_than_the_wheel() {
    let rows = oracle("ensemble_member_ecmwf.grib1");
    let from = |row: &Value| {
        matches!(
            row["productDefinitionTemplateNumber"].as_u64(),
            Some(1 | 11)
        )
    };
    let pin: Vec<usize> = (0..rows.len()).filter(|&i| from(&rows[i])).collect();
    let wheel: Vec<usize> = (0..rows.len())
        .filter(|&i| from(&rows[i]["wheel"]))
        .collect();
    assert_eq!(pin, vec![0, 1, 6, 7, 16, 17, 26]);
    assert_eq!(
        wheel,
        vec![
            0, 1, 6, 7, 9, 10, 12, 13, 14, 15, 16, 17, 21, 24, 25, 26, 27, 29, 30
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
    let offset = scanned.messages()[4].byte_offset();
    let at = Grib1Reader::from_message_at(NCEP.to_vec(), offset).expect("reader");
    assert_eq!(at.ensemble_member(0).expect("in range"), Some(5));
}

#[test]
fn an_index_past_the_end_is_an_error() {
    let reader = Grib1Reader::from_bytes(ECMWF.to_vec()).expect("reader");
    assert!(reader.ensemble_member(reader.messages().len()).is_err());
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
