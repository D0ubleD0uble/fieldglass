//! The README "GRIB2 packing modes" table is the one place that states which
//! §5 templates decode (#1878), and it ships to the Marketplace. Nothing else
//! ties it to the decoder, so a template that starts or stops decoding could
//! leave it wrong. This reads the table and the "every registered template"
//! sentence above it and holds them to the templates `fieldglass-grib2`'s
//! §5 parser registers.
//!
//! The README is embedded with `include_str!`, so the test needs no
//! filesystem under `wasm32-wasip1`. It lives in this crate because the
//! umbrella's `tests/` is excluded from its crates.io package; the README sits
//! outside every published crate, so a test in `fieldglass-grib2` could not
//! build from its `.crate`.

#![cfg(feature = "grib2")]

use std::collections::BTreeSet;

use fieldglass_grib2::{DataRepresentationTemplate, Grib2Reader};

/// A real message to carry each synthetic §5: its first message, with the §5
/// swapped for one naming the template under test.
const CARRIER: &[u8] =
    include_bytes!("../../fieldglass-grib2/tests/fixtures/regular_latlon_surface.grib2");

const README: &str = include_str!("../../../README.md");

/// Local-use templates the parser registers that the table deliberately omits:
/// they are not in Code Table 5.0 and decode through the image codec of the
/// registered template they predate (5.40000 -> 5.40, 5.40010 -> 5.41). The
/// table's own scope is Code Table 5.0 plus the 5.50001/5.50002 rows.
const UNLISTED_LOCAL: &[u16] = &[40000, 40010];

/// Whether the §5 parser models template `n`: anything but `Unsupported`. A
/// zero-filled payload is enough, because the template number is matched
/// before the payload is read; a registered template may then return `Ok` or a
/// parse error for the degenerate body, and both count as registered.
///
/// The section is read the way a caller reads one, inside a whole message
/// through [`Grib2Reader`], since the section parser is internal to the crate
/// (#1076). It keeps the carrier's value count, so nothing but the template
/// differs from a message the reader opens.
fn registered(n: u16) -> bool {
    let be32 = |at: usize| u32::from_be_bytes(CARRIER[at..at + 4].try_into().expect("4")) as usize;
    let total = u64::from_be_bytes(CARRIER[8..16].try_into().expect("8")) as usize;
    let mut at = 16;
    while CARRIER[at + 4] != 5 {
        at += be32(at);
    }
    let mut section = vec![0u8; 11 + 128];
    let len = section.len() as u32;
    section[0..4].copy_from_slice(&len.to_be_bytes());
    section[4] = 5;
    section[5..9].copy_from_slice(&CARRIER[at + 5..at + 9]);
    section[9..11].copy_from_slice(&n.to_be_bytes());
    let mut message = CARRIER[..at].to_vec();
    message.extend_from_slice(&section);
    message.extend_from_slice(&CARRIER[at + be32(at)..total]);
    let new_total = message.len() as u64;
    message[8..16].copy_from_slice(&new_total.to_be_bytes());
    match Grib2Reader::from_bytes(message) {
        Ok(reader) => !matches!(
            reader.messages()[0].drs().template,
            DataRepresentationTemplate::Unsupported(_)
        ),
        Err(_) => true,
    }
}

/// The "GRIB2 packing modes" section: from its heading to the `<details>`
/// block that follows the table.
fn section() -> &'static str {
    let start = README
        .find("### GRIB2 packing modes")
        .expect("the README has a GRIB2 packing modes section");
    let rest = &README[start..];
    let end = rest.find("\n<details>").unwrap_or(rest.len());
    &rest[..end]
}

/// Every table row as (template number, decode cell).
fn table_rows() -> Vec<(u16, String)> {
    let rows: Vec<(u16, String)> = section()
        .lines()
        .filter_map(|line| {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            // `| first | second | decode |` splits to ["", first, second, decode, ""].
            let [_, first, _, decode, _] = cells[..] else {
                return None;
            };
            let number = first
                .trim_start_matches('[')
                .strip_prefix("5.")?
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<u16>()
                .ok()?;
            Some((number, decode.to_string()))
        })
        .collect();
    assert!(!rows.is_empty(), "no template rows found in the table");
    rows
}

#[test]
fn the_table_lists_exactly_the_templates_the_parser_registers() {
    let rows = table_rows();
    let listed: BTreeSet<u16> = rows.iter().map(|(n, _)| *n).collect();
    assert_eq!(listed.len(), rows.len(), "a template is listed twice");

    let known: BTreeSet<u16> = (0..=u16::MAX)
        .filter(|&n| registered(n) && !UNLISTED_LOCAL.contains(&n))
        .collect();

    let missing_from_table: Vec<_> = known.difference(&listed).collect();
    let not_registered: Vec<_> = listed.difference(&known).collect();
    assert!(
        missing_from_table.is_empty() && not_registered.is_empty(),
        "README GRIB2 packing modes table disagrees with the §5 parser: \
         registered but not in the table {missing_from_table:?}; \
         in the table but not registered {not_registered:?}"
    );

    // The exemption list must not go stale.
    for n in UNLISTED_LOCAL {
        assert!(registered(*n), "5.{n} is exempted but no longer registered");
    }
}

#[test]
fn every_row_states_a_decode_status() {
    for (n, decode) in table_rows() {
        assert!(
            decode.starts_with('\u{2705}') || decode.starts_with('\u{1F6A7}'),
            "5.{n}: the Decode cell {decode:?} is neither a check mark nor a construction sign"
        );
    }
}

#[test]
fn the_summary_sentence_claims_every_registered_template() {
    let sentence = section()
        .lines()
        .find(|l| l.contains("every registered template"))
        .expect("the sentence above the table says it decodes \"every registered template\"");
    assert!(
        sentence.contains("Code Table 5.0"),
        "the summary sentence no longer names Code Table 5.0: {sentence}"
    );
    // "Every registered template decodes" is only true while the rows agree
    // with the parser (the first test); the one partial row is the
    // coefficients-only 5.53, which the same paragraph names.
    for (n, decode) in table_rows() {
        if decode.starts_with('\u{1F6A7}') {
            assert_eq!(n, 53, "5.{n} is marked as only partly decoding");
        }
    }
}

/// The carrier itself opens, and a number no template uses comes back
/// `Unsupported`: without this, a carrier the reader refused would count every
/// template as registered.
#[test]
fn the_probe_tells_registered_from_unregistered() {
    assert!(Grib2Reader::from_bytes(CARRIER.to_vec()).is_ok());
    assert!(!registered(60_000));
    assert!(registered(0));
}
