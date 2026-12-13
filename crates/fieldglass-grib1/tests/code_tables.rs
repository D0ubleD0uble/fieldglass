//! GRIB1 Code Tables 3, 4 and 5, held to the authorities that define them (#869).
//!
//! `lookup_level_type` (Table 3) was hand-written one code off for 0-9: it
//! called 1 "Cloud base level", 2 "Cloud top level" and so on, so every surface
//! field — 2 m temperature, mean sea level pressure, precipitation — read as a
//! cloud base. NCEP's local types were shifted too. Nothing compared the table
//! to anything, so nothing noticed.
//!
//! The oracles are two committed snapshots, both written by
//! `tools/gen_grib1_code_table_snapshot.py`:
//!
//! * `code_tables.eccodes.ref.json` — what eccodes 2.34.1 *decodes* for every
//!   code 0-255, from messages stamped with centers 74 (no local tables, so the
//!   WMO master table), 7 (NCEP, which eccodes also reads from the master),
//!   34 (JMA) and 98 (ECMWF), whose local tables add codes, and 78 (DWD),
//!   whose local Table 5 does.
//! * `code_tables.on388.ref.json` — NCEP's ON388 Tables 3 and 5, the only
//!   source for NCEP's local level types and local time-range indicators,
//!   which eccodes 2.34.1 does not carry.
//!
//! Three things are held, each in both directions:
//!
//! 1. **Which codes have a name.** A code the authority names and we do not,
//!    or the reverse, fails — a one-directional check skips exactly the codes
//!    nobody noticed.
//! 2. **What the name says.** Every substantial word of ours (three letters or
//!    more) and every number we state must appear in the authority's text for
//!    *that* code. Three letters is deliberate: the old code 2, "Cloud top
//!    level", shares "cloud" and "level" with the authority's "Cloud base
//!    level", and only "top" tells them apart.
//! 3. **How the value octets read** (Table 3 only). Whether octets 11-12 carry
//!    nothing, one value, or two layer bounds, against ON388's contents column
//!    and eccodes' own list of layer types.

use std::collections::{BTreeMap, BTreeSet};

use fieldglass_grib1::{ProductDefinition, forecast_display, level_value_str};
use fieldglass_grib1::{lookup_level_type, lookup_time_unit};
use serde_json::Value;

const ECCODES: &str = include_str!("fixtures/code_tables.eccodes.ref.json");
const ON388: &str = include_str!("fixtures/code_tables.on388.ref.json");

const CENTRE_NCEP: u8 = 7;
/// The centers the eccodes snapshot was stamped with.
const CENTRES: [u8; 5] = [74, CENTRE_NCEP, 34, 98, 78];

/// eccodes' decoded names for one table at one center, code → title.
fn eccodes(centre: u8, table: &str) -> BTreeMap<u8, String> {
    let snapshot: Value = serde_json::from_str(ECCODES).expect("eccodes snapshot parses");
    assert_eq!(
        snapshot["eccodes"], "2.34.1",
        "the snapshot is from the pin"
    );
    snapshot["centres"][centre.to_string()][table]
        .as_object()
        .unwrap_or_else(|| panic!("center {centre} table {table} in the snapshot"))
        .iter()
        .map(|(code, title)| {
            (
                code.parse().expect("code"),
                title.as_str().expect("title").to_string(),
            )
        })
        .collect()
}

/// ON388 Table 3: code → (meaning, octet-contents cells).
fn on388() -> BTreeMap<u8, (String, Vec<String>)> {
    let snapshot: Value = serde_json::from_str(ON388).expect("ON388 snapshot parses");
    snapshot["3"]
        .as_object()
        .expect("table 3")
        .iter()
        .map(|(code, row)| {
            let contents = row["contents"]
                .as_array()
                .expect("contents")
                .iter()
                .map(|c| c.as_str().expect("cell").to_string())
                .collect();
            (
                code.parse().expect("code"),
                (
                    row["meaning"].as_str().expect("meaning").to_string(),
                    contents,
                ),
            )
        })
        .collect()
}

/// ON388 Table 5: code → meaning.
fn on388_table5() -> BTreeMap<u8, String> {
    let snapshot: Value = serde_json::from_str(ON388).expect("ON388 snapshot parses");
    snapshot["5"]
        .as_object()
        .expect("table 5")
        .iter()
        .map(|(code, meaning)| {
            (
                code.parse().expect("code"),
                meaning.as_str().expect("meaning").to_string(),
            )
        })
        .collect()
}

/// What the authority calls a level type at a center, or nothing where it
/// names nothing. A "Reserved" row is code space, not a name.
///
/// NCEP reads ON388, falling back to eccodes for the WMO code ON388 leaves out
/// (255, missing). Every other center reads eccodes, which applies its local
/// table where it ships one. ON388 and eccodes both transcribe WMO's table, so
/// for a WMO code either wording is accepted at any center;
/// [`the_two_authorities_assign_the_same_wmo_codes`] holds them to agreeing on
/// which codes those are. 210 is not one: eccodes' meaning is an ECMWF
/// extension, and NCEP's is its own.
fn level_authorities(code: u8, centre: u8) -> Vec<String> {
    let on388 = on388().remove(&code).map(|(meaning, _)| meaning);
    let eccodes = eccodes(centre, "3").remove(&code);
    let wmo = code <= 201;
    let mut texts: Vec<String> = if centre == CENTRE_NCEP {
        match on388 {
            Some(meaning) => std::iter::once(meaning)
                .chain(eccodes.filter(|_| wmo))
                .collect(),
            None => eccodes.into_iter().collect(),
        }
    } else {
        match eccodes {
            Some(title) => std::iter::once(title)
                .chain(on388.filter(|_| wmo))
                .collect(),
            None => Vec::new(),
        }
    };
    texts.retain(|t| !t.eq_ignore_ascii_case("reserved"));
    texts
}

/// Lower-case words, split on anything that is not a letter or digit.
fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// A word with a plural `s` taken off, so "heights" meets "height".
fn stem(w: &str) -> &str {
    w.strip_suffix('s').filter(|s| s.len() >= 3).unwrap_or(w)
}

/// Whether our label still says what the authority's text says: every
/// substantial word of ours is one of theirs, and every number of ours is a
/// number of theirs.
fn says_what_it_says(ours: &str, theirs: &str) -> bool {
    const STOP: [&str; 2] = ["the", "and"];
    let their_words: BTreeSet<String> = words(theirs).iter().map(|w| stem(w).to_string()).collect();
    let numbers = |s: &str| -> BTreeSet<String> {
        s.split(|c: char| !c.is_ascii_digit())
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .collect()
    };
    let words_hold = words(ours)
        .iter()
        .filter(|w| {
            w.len() >= 3 && !STOP.contains(&w.as_str()) && !w.chars().all(|c| c.is_ascii_digit())
        })
        .all(|w| their_words.contains(stem(w)));
    words_hold && numbers(ours).is_subset(&numbers(theirs))
}

#[test]
fn every_level_type_names_what_its_authority_names() {
    let mut wrong = Vec::new();
    let mut named = 0usize;
    for centre in CENTRES {
        for code in 0..=u8::MAX {
            let theirs = level_authorities(code, centre);
            match (lookup_level_type(code, centre), theirs.is_empty()) {
                (None, true) => {}
                (Some(ours), true) => wrong.push(format!(
                    "  center {centre} code {code}: ours {ours:?}, the authority names nothing"
                )),
                (None, false) => wrong.push(format!(
                    "  center {centre} code {code}: ours names nothing, the authority {theirs:?}"
                )),
                (Some(ours), false) => {
                    named += 1;
                    if !theirs.iter().any(|t| says_what_it_says(ours, t)) {
                        wrong.push(format!(
                            "  center {centre} code {code}: ours {ours:?}, the authority {theirs:?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} level type(s) disagree with their authority:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    // A floor, so a walk that lined nothing up cannot report agreement: the
    // five centers name 238 codes between them (39 at center 74 and at DWD,
    // which has no local Table 3, 77 at NCEP, 42 at JMA and 41 at ECMWF).
    assert!(named > 230, "only {named} named level types were compared");
}

#[test]
fn the_two_authorities_assign_the_same_wmo_codes() {
    // Two independent transcriptions of one WMO table. Over the WMO range they
    // should assign exactly the same codes; a difference is a parse error in
    // one snapshot, or a code one authority added. Reserved code 0 is
    // eccodes-only, and 126 (isobaric level in Pa) is ON388's own addition:
    // no WMO table and no eccodes table carries it.
    let wmo: BTreeSet<u8> = eccodes(74, "3")
        .into_iter()
        .filter(|(code, title)| *code <= 201 && title != "Reserved")
        .map(|(code, _)| code)
        .collect();
    let ncep: BTreeSet<u8> = on388().into_keys().filter(|&code| code <= 201).collect();
    let only_on388: Vec<u8> = ncep.difference(&wmo).copied().collect();
    let only_eccodes: Vec<u8> = wmo.difference(&ncep).copied().collect();
    assert_eq!((only_on388, only_eccodes), (vec![126], vec![]));
    assert!(wmo.len() > 35, "only {} WMO codes lined up", wmo.len());
}

#[test]
fn eccodes_still_reads_ncep_from_the_master_table() {
    // NCEP's local level types come from ON388 because eccodes 2.34.1 has no
    // `grib1/local/kwbc/3.table`, so it decodes a center-7 message exactly as
    // it does a center-74 one. If a later eccodes adds that table, this fails,
    // and NCEP's arms should be held to it as well.
    assert_eq!(eccodes(CENTRE_NCEP, "3"), eccodes(74, "3"));
}

/// How a level type's octets 11-12 read, as `level_value_str` shows it.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Reads {
    Nothing,
    OneValue,
    Layer,
}

fn reads(code: u8, centre: u8) -> Reads {
    let pds = {
        let mut p = pds();
        p.level_type = code;
        p.originating_centre = centre;
        // Nonzero, so a type with no value is shown to ignore them.
        p.level_value_1 = 3;
        p.level_value_2 = 7;
        p
    };
    match level_value_str(&pds) {
        None => Reads::Nothing,
        Some(s) if s.contains(" – ") => Reads::Layer,
        Some(_) => Reads::OneValue,
    }
}

#[test]
fn level_values_read_as_on388s_contents_column_says() {
    // ON388 Table 3 states the contents of octets 11 and 12 for every code:
    // "0" for none, one cell for a value, one per octet for a layer. Table 3a
    // (codes below 100, and NCEP's special levels) has no contents column, so
    // its levels carry no value except where the meaning says so in words.
    let in_words: BTreeMap<u8, Reads> = BTreeMap::from([
        // "Isothermal level (temperature in 1/100 K in octets 11 and 12)"
        (20, Reads::OneValue),
        // "Ocean Isotherm Level (1/10 deg C)"
        (235, Reads::OneValue),
        // "Layer between two depths below ocean surface depth of upper
        // surface (dam) (octet 11) depth of lower surface (dam) (octet 12)"
        (236, Reads::Layer),
        // "Ordered Sequence of Data": the value is the position in it.
        (241, Reads::OneValue),
    ]);
    let mut wrong = Vec::new();
    for (code, (meaning, contents)) in on388() {
        let expected = match contents.as_slice() {
            [] => in_words.get(&code).copied().unwrap_or(Reads::Nothing),
            cells if cells.iter().all(|c| c.starts_with('0')) => Reads::Nothing,
            [_] => Reads::OneValue,
            [_, _] => Reads::Layer,
            other => panic!("code {code}: {} contents cells", other.len()),
        };
        let ours = reads(code, CENTRE_NCEP);
        if ours != expected {
            wrong.push(format!(
                "  {code} {meaning:?} {contents:?}: reads {ours:?}, expected {expected:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn layer_types_are_eccodes_layer_types() {
    // eccodes' `grib1/section.1.def` reads octets 11 and 12 as `topLevel` and
    // `bottomLevel` for exactly these codes, and as one 16-bit `level`
    // otherwise. Held at every center eccodes reads from its own tables.
    const ECCODES_LAYERS: [u8; 12] = [101, 104, 106, 108, 110, 112, 114, 116, 120, 121, 128, 141];
    for centre in [74, 34, 98] {
        let layers: Vec<u8> = (0..=u8::MAX)
            .filter(|&code| reads(code, centre) == Reads::Layer)
            .collect();
        assert_eq!(layers, ECCODES_LAYERS, "center {centre}");
    }
}

#[test]
fn every_time_unit_names_what_eccodes_names() {
    // Table 4 has no local versions: `section.1.def` reads `grib1/4.table`
    // for every center.
    for centre in CENTRES {
        assert_eq!(eccodes(centre, "4"), eccodes(74, "4"), "center {centre}");
    }
    let theirs = eccodes(74, "4");
    let mut wrong = Vec::new();
    for code in 0..=u8::MAX {
        match (lookup_time_unit(code), theirs.get(&code)) {
            (None, None) => {}
            (Some(ours), Some(t)) if says_what_it_says(ours, t) => {}
            (ours, t) => wrong.push(format!("  {code}: ours {ours:?}, eccodes {t:?}")),
        }
    }
    assert!(
        theirs.len() > 10,
        "only {} time units lined up",
        theirs.len()
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The P1 and P2 the walk stamps each Table 5 code with: 6 and 18 hours, so
/// a period runs forward from P1 to P2. Code 6's period runs from reference
/// time − P1 to reference time − P2, so it runs forward the other way round,
/// from P1 = 18 to P2 = 6.
///
/// The two are distinct and do not divide each other, so a display that
/// swaps them, drops one or uses the wrong interval reads differently.
fn forward_octets(code: u8) -> (u8, u8) {
    if code == 6 { (18, 6) } else { (6, 18) }
}

/// What `forecast_display` shows for each Table 5 code its authority names,
/// at [`forward_octets`], keyed by which center's table holds the code.
fn expected_time_range(centre: u8, code: u8) -> Option<&'static str> {
    const ECMWF: u8 = 98;
    const JMA: u8 = 34;
    const DWD: u8 = 78;
    Some(match (code, centre) {
        // A field a code does not read is named when it is not 0 (#1674): a
        // forecast does not read P2, nor an analysis P1 or P2.
        (0, _) => "+6h (P2 18h not used)",
        (1, _) => "analysis (P1 6h, P2 18h not used)",
        (2, _) => "6–18h valid",
        (3, _) => "6–18h average",
        (4, _) => "6–18h accum",
        (5, _) => "6–18h diff",
        (6, _) => "−18h to −6h average",
        (7, _) => "−6h to +18h average",
        // 10 reads octets 19-20 as one P1: 6 × 256 + 18.
        (10, _) => "+1554h",
        (51, _) => "climatological mean",
        (113, _) => "average of +6h forecasts issued every 18h",
        (114, _) => "accum of +6h forecasts issued every 18h",
        (115, _) => "average of +6h, +24h, … forecasts of one run",
        (116, _) => "accum of +6h, +24h, … forecasts of one run",
        (117, _) => "average of forecasts valid at +6h, issued every 18h",
        (118, _) => "variance of initialized analyses issued every 18h (P1 6h not used)",
        (119, _) => "std dev of +6h, +24h, … forecasts of one run",
        (123, _) => "average of analyses every 18h (P1 6h not used)",
        (124, _) => "accum of analyses every 18h (P1 6h not used)",
        (125, _) => "std dev of the tendency of +6h, +24h, … forecasts of one run",
        (11, DWD) => "+6h initialized (IDFI) (P2 18h not used)",
        (13, DWD) => "analysis (P1 6h, P2 18h not used)",
        (14, DWD) => "+6h (IFS on GME grid) (P2 18h not used)",
        (128, ECMWF | JMA) => "average of 6–18h products issued every 24h",
        (130, ECMWF | JMA) => "average of 6–18h products issued every 12h",
        (133, ECMWF) => "average of products every 6h from +6h to +18h",
        (129, JMA) => "variance of 6–18h products issued every 24h",
        (131, JMA) => "variance of 6–18h products issued every 12h",
        (132, JMA) => "variance of +6h forecasts issued every 18h",
        // NCEP's, from ON388. The same numbers as ECMWF's and JMA's mean
        // other things: NCEP 128 averages accumulations, 130 averages, and
        // 133 is a climatology of forecasts a year apart.
        (128, CENTRE_NCEP) => "average of 6–18h accums issued every 24h",
        (129, CENTRE_NCEP) => "average of 6–18h accums issued every 12h",
        (130, CENTRE_NCEP) => "average of 6–18h averages issued every 24h",
        (131, CENTRE_NCEP) => "average of 6–18h averages issued every 12h",
        (132, CENTRE_NCEP) => "climatological average of 6–18h analyses a year apart",
        (133, CENTRE_NCEP) => "climatological average of 6–18h forecasts a year apart",
        (134, CENTRE_NCEP) => {
            "climatological RMS diff of 6–18h forecasts and analyses a year apart"
        }
        (135, CENTRE_NCEP) => "climatological std dev of 6–18h forecasts a year apart",
        (136, CENTRE_NCEP) => "climatological std dev of 6–18h analyses a year apart",
        (137, CENTRE_NCEP) => "average of 6–18h accums issued every 6h",
        (138, CENTRE_NCEP) => "average of 6–18h averages issued every 6h",
        (139, CENTRE_NCEP) => "average of 6–18h accums issued every 12h",
        (140, CENTRE_NCEP) => "average of 6–18h averages issued every 12h",
        _ => return None,
    })
}

/// The word a display must carry for what eccodes' title says the product
/// is, so an expected string above cannot drift from the oracle unnoticed.
fn kind_word(title: &str) -> Option<&'static str> {
    let t = title.to_lowercase();
    [
        ("standard deviation", "std dev"),
        ("variance", "variance"),
        ("average", "average"),
        ("accumulation", "accum"),
        ("difference", "diff"),
        ("climatological", "climatological"),
        ("initialized forecast", "initialized"),
        ("analys", "analys"),
        ("valid time ranging", "valid"),
    ]
    .into_iter()
    .find(|(theirs, _)| t.contains(theirs))
    .map(|(_, ours)| ours)
}

/// The committed `j_consecutive_latlon.grib1` with its PDS restamped and read
/// back through the reader, so the test goes through the parse a file takes.
fn stamped(centre: u8, time_range: u8, p1: u8, p2: u8) -> ProductDefinition {
    stamped_in(1, centre, time_range, p1, p2)
}

/// [`stamped`], with the unit of time (PDS octet 18, Table 4) restamped too.
fn stamped_in(time_unit: u8, centre: u8, time_range: u8, p1: u8, p2: u8) -> ProductDefinition {
    // Section 0 is 8 octets, so PDS octet n sits at 8 + n - 1.
    let mut bytes = include_bytes!("fixtures/j_consecutive_latlon.grib1").to_vec();
    bytes[8 + 5 - 1] = centre;
    bytes[8 + 18 - 1] = time_unit;
    bytes[8 + 19 - 1] = p1;
    bytes[8 + 20 - 1] = p2;
    bytes[8 + 21 - 1] = time_range;
    let reader = fieldglass_grib1::Grib1Reader::from_bytes(bytes).expect("reader");
    let pds = *reader.messages().first().expect("one message").pds();
    assert_eq!(pds.time_unit, time_unit, "the stamp reached the PDS");
    pds
}

/// The title the authority gives a Table 5 code at a center, or `None` where
/// it names nothing; the display must say the kind of product it names.
///
/// NCEP reads ON388 Table 5, since eccodes 2.34.1 has no NCEP Table 5 and
/// reads a center-7 message from the master table
/// ([`eccodes_reads_ncep_time_ranges_from_the_master_table`]). For a WMO code
/// at NCEP the title is eccodes', the one the other centers are held to:
/// ON388's text for code 0 also mentions analyses, which a forecast's display
/// rightly does not. Which codes are named is still ON388's, and
/// [`the_two_authorities_assign_the_same_wmo_time_ranges`] holds the two to
/// the same WMO codes. Every other center reads eccodes.
fn time_range_authority(centre: u8, code: u8) -> Option<String> {
    let eccodes = eccodes(centre, "5").remove(&code);
    if centre == CENTRE_NCEP {
        let on388 = on388_table5().remove(&code)?;
        Some(eccodes.unwrap_or(on388))
    } else {
        eccodes
    }
}

#[test]
fn every_time_range_its_authority_names_is_shown_as_what_it_describes() {
    // Table 5 is read from `grib1/local/<center>/5.table` before the master,
    // as Table 3 is, so ECMWF, JMA and DWD each add codes; NCEP's own come
    // from ON388 (#1554). Both directions are held at every center: a code
    // the authority names must get its own display (not the unknown form),
    // and a code it does not name must not get one, so a local code that
    // leaks to another center fails here. Before #876 every code past 51
    // printed `+P1`, so a 10-day mean read as a plain forecast.
    let mut wrong = Vec::new();
    let mut named = 0usize;
    for centre in CENTRES {
        for code in 0..=u8::MAX {
            let (p1, p2) = forward_octets(code);
            let pds = stamped(centre, code, p1, p2);
            let shown = forecast_display(&pds);
            let hours = fieldglass_grib1::forecast_hours(&pds);
            let unknown = format!("time range {code}, P1 {p1}h, P2 {p2}h");
            match (
                time_range_authority(centre, code),
                expected_time_range(centre, code),
            ) {
                (None, None) => {
                    if shown != unknown {
                        wrong.push(format!(
                            "  center {centre} code {code}: the authority names nothing, shows {shown:?}"
                        ));
                    }
                    if hours.is_some() {
                        wrong.push(format!(
                            "  center {centre} code {code}: unnamed, but has a lead in hours"
                        ));
                    }
                }
                (Some(title), Some(want)) => {
                    named += 1;
                    if shown != want {
                        wrong.push(format!(
                            "  center {centre} code {code}: shows {shown:?}, expected {want:?}"
                        ));
                    }
                    if hours.is_none() {
                        wrong.push(format!(
                            "  center {centre} code {code}: named, but has no lead in hours"
                        ));
                    }
                    if let Some(word) = kind_word(&title)
                        && !shown.contains(word)
                    {
                        wrong.push(format!(
                            "  center {centre} code {code}: {shown:?} lacks {word:?} for {title:?}"
                        ));
                    }
                }
                (title, want) => wrong.push(format!(
                    "  center {centre} code {code}: the authority {title:?}, expected here {want:?}"
                )),
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} time range(s) disagree with their authority:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    // A count, so a walk that lined nothing up cannot report agreement: 20 at
    // center 74, 33 at NCEP, 25 at JMA, 23 at ECMWF and DWD.
    assert_eq!(named, 124, "named time ranges compared");
}

/// Whether a Table 5 code's display states a period from one offset to
/// another, which only reads when the period runs forward.
///
/// WMO's 2 to 7 are one product over a period. ECMWF's and JMA's 128 to 131
/// and NCEP's 128 to 140 are statistics over products that each cover the
/// period from P1 to P2, and ECMWF's 133 covers products from P1 to P2.
fn states_a_period(centre: u8, code: u8) -> bool {
    matches!(
        (code, centre),
        (2..=7, _) | (128 | 130, 98 | 34) | (129 | 131, 34) | (133, 98) | (128..=140, CENTRE_NCEP)
    )
}

/// Whether a period from `p1` to `p2` under `code` at `centre` reads: from
/// +P1 to +P2 for every code but 6 and 7, from −P1 to −P2 for 6, and from
/// −P1 to +P2 for 7, which never runs backwards (WMO FM 92 Code Table 5).
///
/// Whether P1 = P2 reads is decided per code from its table text (#1567):
///
/// - WMO's 2 to 7 are one product, and keep a period that starts and ends at
///   the same time, such as a first step's empty accumulation (`0–0h accum`).
/// - NCEP's 132 to 136 (ON388 Table 5) are climatologies of N analyses or
///   forecasts a year apart "for the period from R+P1 to R+P2". Nothing there
///   asks the period to cover time, and a climatology of instantaneous
///   analyses is written P1 = P2 = 0, so P1 = P2 reads.
/// - ECMWF's and JMA's 128 ("Average of N forecast products with a valid
///   time ranging between reference time + P1 and reference time + P2",
///   eccodes `grib1/local/ecmf/5.table` and `rjtd/5.table`) and JMA's 129
///   ("each product has valid time ranging between R + P1 and R + P2") use
///   the words of WMO's code 2, which keeps P1 = P2, and step by a fixed 24
///   hours, so P1 = P2 is an average or variance of instantaneous forecasts
///   a day apart and reads.
/// - NCEP's 128, 130 and 137 to 140 are averages of forecast accumulations
///   or averages, with "P1 = start of accumulation period. P2 = end of
///   accumulation period" (or averaging period). WMO's 4 keeps the empty
///   accumulation of a first step, but an average of N empty accumulations
///   or averages is not a product anyone writes, so P1 = P2 is raw.
/// - NCEP's 129 and 131, ECMWF's and JMA's 130 and JMA's 131 step by
///   P2 − P1, so P1 = P2 places every product at the same time and is raw.
/// - ECMWF's 133 covers products "from reference time + P1 to reference
///   time + P2" at a regular interval, a span of several products, so
///   P1 = P2 is raw.
fn runs_forward(centre: u8, code: u8, p1: u8, p2: u8) -> bool {
    match (code, centre) {
        (6, _) => p1 >= p2,
        (7, _) => true,
        (2..=5, _) | (132..=136, CENTRE_NCEP) | (128, 98 | 34) | (129, 34) => p2 >= p1,
        _ => p2 > p1,
    }
}

/// Whether a code's products step by P2 alone, so a P2 of 0 places every
/// product at the same time (#1554): WMO's 113 to 125 and JMA's 132.
fn steps_by_p2(centre: u8, code: u8) -> bool {
    matches!((code, centre), (113..=125, _) | (132, 34))
}

/// The time units Table 4 does not name, each with the label a lead in it
/// reads: the missing one (255), and a sample of the reserved ones, 8, 9 and
/// 15 to 253, from each end of each run (#1632).
const UNNAMED_TIME_UNITS: [(u8, &str); 6] = [
    (255, "Missing"),
    (8, "time unit 8"),
    (9, "time unit 9"),
    (15, "time unit 15"),
    (100, "time unit 100"),
    (253, "time unit 253"),
];

#[test]
fn a_period_that_does_not_run_forward_shows_the_raw_form_at_every_code() {
    // The walk above, at octets where a period from P1 to P2 runs backwards
    // or covers no time. A display that states a period running backwards,
    // such as `average of 18–6h accums issued every 24h` or `18–6h accum`,
    // describes no product, so it shows the raw P1 and P2 and has no lead in
    // hours, as a step that is not forward does (#1554, #1567). Whether a
    // period of no length reads is decided per code, in [`runs_forward`].
    //
    // In the missing time unit (255) a period is raw however it runs, and so
    // is a step between products, as in a unit Table 4 reserves (8, 9 and
    // 15 to 253, #1632): the message does not say what P1 and P2
    // count, so `0–6 Missing accum` would be a window of unknown length, and
    // `every 6 Missing` products an unknown time apart, which GRIB2 shows
    // raw too. A period there has no lead in hours. A statistic over
    // analyses that starts at the reference time (118, 123, 124) keeps its
    // 0, since where it starts does not use the step; the others start at
    // P1, which in the missing unit has no hours. A code whose display
    // states no period or step is unaffected, and still reads as what it is.
    let mut wrong = Vec::new();
    let mut raw = 0usize;
    let mut missing_raw = 0usize;
    let mut periods = 0usize;
    for centre in CENTRES {
        for code in 0..=u8::MAX {
            let Some(title) = time_range_authority(centre, code) else {
                continue;
            };
            if states_a_period(centre, code) {
                periods += 1;
            }
            let (p1, p2) = forward_octets(code);
            // Forward, in the missing time unit and in units Table 4
            // reserves (#1632).
            for (unit, label) in UNNAMED_TIME_UNITS {
                let pds = stamped_in(unit, centre, code, p1, p2);
                let shown = forecast_display(&pds);
                let unknown = format!("time range {code}, P1 {p1} {label}, P2 {p2} {label}");
                let at = format!("center {centre} code {code}, unit {unit}");
                if states_a_period(centre, code) || steps_by_p2(centre, code) {
                    missing_raw += 1;
                    let hours = fieldglass_grib1::forecast_hours(&pds);
                    let want_hours = matches!(code, 118 | 123 | 124).then_some(0);
                    if shown != unknown || hours != want_hours {
                        wrong.push(format!("  {at}: shows {shown:?} at {hours:?} hours"));
                    }
                } else if shown == unknown {
                    wrong.push(format!("  {at}: no period or step, shows {shown:?}"));
                }
            }
            // Reversed, equal, and both 0.
            for (p1, p2) in [(p2, p1), (12, 12), (0, 0)] {
                let pds = stamped(centre, code, p1, p2);
                let shown = forecast_display(&pds);
                let hours = fieldglass_grib1::forecast_hours(&pds);
                let unknown = format!("time range {code}, P1 {p1}h, P2 {p2}h");
                let want_raw = (states_a_period(centre, code)
                    && !runs_forward(centre, code, p1, p2))
                    || (steps_by_p2(centre, code) && p2 == 0);
                let at = format!("center {centre} code {code}, P1 {p1}, P2 {p2}");
                if want_raw {
                    raw += 1;
                    if shown != unknown || hours.is_some() {
                        wrong.push(format!("  {at}: shows {shown:?} at {hours:?} hours"));
                    }
                } else if shown == unknown || hours.is_none() {
                    wrong.push(format!(
                        "  {at}: a valid product, shows {shown:?} at {hours:?} hours"
                    ));
                } else if let Some(word) = kind_word(&title)
                    && !shown.contains(word)
                {
                    wrong.push(format!("  {at}: {shown:?} lacks {word:?} for {title:?}"));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} display(s) wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    // Counts, so a walk that matched nothing cannot pass: 6 WMO period codes
    // at each of the 5 centers, 3 more at ECMWF, 4 at JMA and 13 at NCEP,
    // all raw in the missing unit. Of the 20 local codes, the 12 that need
    // a period covering time are raw at all three octet pairs, and the 8
    // that keep P1 = P2 (NCEP's 132 to 136, ECMWF's 128, JMA's 128 and 129)
    // only reversed. WMO's 2 to 6 keep P1 = P2, so they are raw only
    // reversed, and 7 is never raw: 5 at each center. The 11 P2-step codes
    // at JMA and 10 at each other center are raw at 0 and 0.
    assert_eq!(periods, 50, "period codes compared");
    // In each unnamed unit, the 50 period codes and the 51 P2-step codes.
    assert_eq!(
        missing_raw,
        (50 + 51) * UNNAMED_TIME_UNITS.len(),
        "periods and steps in the unnamed units compared"
    );
    assert_eq!(raw, 12 * 3 + 8 + 5 * 5 + 51, "raw forms compared");
}

#[test]
fn a_backward_or_empty_period_shows_its_raw_p1_and_p2() {
    // The cases the review of #1559 found (#1567), and one of each kind.
    for (centre, code, p1, p2) in [
        (CENTRE_NCEP, 128u8, 18u8, 6u8),
        (98, 128, 18, 6),
        (34, 128, 18, 6),
        (CENTRE_NCEP, 130, 18, 6),
        (CENTRE_NCEP, 137, 18, 6),
        (CENTRE_NCEP, 140, 18, 6),
        (CENTRE_NCEP, 136, 18, 6),
        // A period of no length on a code whose products are each a
        // statistic over it (NCEP 128, 130, 137-140), or that steps by
        // P2 − P1 (NCEP 129 and 131, ECMWF's and JMA's 130, JMA's 131), or
        // that spans several products (ECMWF 133). See `runs_forward`.
        (CENTRE_NCEP, 128, 6, 6),
        (CENTRE_NCEP, 130, 0, 0),
        (CENTRE_NCEP, 137, 6, 6),
        (CENTRE_NCEP, 129, 6, 6),
        (98, 130, 6, 6),
        (34, 131, 6, 6),
        (98, 133, 6, 6),
        (74, 2, 18, 6),
        (74, 3, 18, 6),
        (74, 4, 18, 6),
        (74, 5, 18, 6),
        (98, 133, 30, 6),
        // Code 6 runs from −P1 to −P2, so −6h to −18h runs backwards.
        (74, 6, 6, 18),
    ] {
        assert_eq!(
            shown(stamped(centre, code, p1, p2)),
            (format!("time range {code}, P1 {p1}h, P2 {p2}h"), None),
            "center {centre}"
        );
    }
    // The same codes running forward still read. Code 7, from −P1 to +P2,
    // never runs backwards, and WMO's one-product codes keep P1 = P2, as
    // 0.6.0 showed them.
    for (centre, code, p1, p2, text, hours) in [
        (
            CENTRE_NCEP,
            128u8,
            6u8,
            18u8,
            "average of 6–18h accums issued every 24h",
            6,
        ),
        (74, 4, 0, 6, "0–6h accum", 0),
        // WMO's one-product periods keep P1 = P2: a first step's empty
        // accumulation reads as 0.6.0 showed it, and as GRIB2 shows a
        // statistic over a period of length 0.
        (74, 4, 0, 0, "0–0h accum", 0),
        (74, 4, 6, 6, "6–6h accum", 6),
        (74, 3, 6, 6, "6–6h average", 6),
        (74, 6, 18, 6, "−18h to −6h average", -18),
        (74, 7, 6, 0, "−6h to +0h average", -6),
        (74, 7, 0, 6, "−0h to +6h average", 0),
        (74, 7, 0, 0, "−0h to +0h average", 0),
        (74, 6, 6, 6, "−6h to −6h average", -6),
        // The climatologies of NCEP's 132 to 136 are "for the period from
        // R+P1 to R+P2", and one of instantaneous analyses is written
        // P1 = P2 = 0, as 0.6.0 read it with its hours.
        (
            CENTRE_NCEP,
            132,
            0,
            0,
            "climatological average of 0–0h analyses a year apart",
            0,
        ),
        (
            CENTRE_NCEP,
            136,
            6,
            6,
            "climatological std dev of 6–6h analyses a year apart",
            6,
        ),
        // ECMWF's and JMA's 128 and JMA's 129 cover products "with a valid
        // time ranging between" P1 and P2, as WMO's 2 does, 24 hours apart.
        (
            98,
            128,
            6,
            6,
            "average of 6–6h products issued every 24h",
            6,
        ),
        (
            34,
            129,
            0,
            0,
            "variance of 0–0h products issued every 24h",
            0,
        ),
    ] {
        assert_eq!(
            shown(stamped(centre, code, p1, p2)),
            (text.to_string(), Some(hours)),
            "center {centre} code {code}"
        );
    }
}

#[test]
fn a_period_or_step_in_the_missing_time_unit_shows_its_raw_p1_and_p2() {
    // Unit 255 says nothing about what P1 and P2 count (#1595), so a period
    // from P1 to P2 in it has no known length. 0.6.0 showed `0–6 time unit
    // 255 accum`, and before #1567 it read `0–6 Missing accum`. GRIB2 shows
    // a statistic in the missing unit raw (#1566), and GRIB1 now does too,
    // at WMO's 2 to 7 and every local code over a period.
    for (centre, code, p1, p2) in [
        (74, 2u8, 0u8, 6u8),
        (74, 3, 0, 6),
        (74, 4, 0, 6),
        (74, 5, 0, 6),
        (74, 6, 6, 0),
        (74, 7, 6, 6),
        (74, 4, 0, 0),
        (CENTRE_NCEP, 128, 6, 18),
        (CENTRE_NCEP, 132, 0, 0),
        (98, 128, 6, 18),
        (34, 131, 6, 18),
    ] {
        assert_eq!(
            shown(stamped_in(255, centre, code, p1, p2)),
            (
                format!("time range {code}, P1 {p1} Missing, P2 {p2} Missing"),
                None
            ),
            "center {centre} code {code}"
        );
    }
    // A step between products in the missing unit is raw too, as GRIB2 shows
    // a statistic over runs when a unit is missing: before, 113 read
    // `average of initialized analyses issued every 6 Missing`. A statistic
    // over analyses keeps its 0 hours, since its start does not use the
    // step; one that starts at P1 has none in the missing unit.
    for (centre, code, p1, p2, hours) in [
        (74, 113u8, 0u8, 6u8, Some(0)),
        (74, 113, 6, 6, None),
        (74, 115, 6, 6, None),
        (74, 117, 6, 6, None),
        (74, 118, 0, 6, Some(0)),
        (74, 123, 0, 6, Some(0)),
        (74, 125, 6, 6, None),
        (34, 132, 0, 6, Some(0)),
    ] {
        assert_eq!(
            shown(stamped_in(255, centre, code, p1, p2)),
            (
                format!("time range {code}, P1 {p1} Missing, P2 {p2} Missing"),
                hours
            ),
            "center {centre} code {code}"
        );
    }
    // A code with no period or step keeps its text, and a lead in the
    // missing unit still says `Missing` (#1605).
    assert_eq!(
        shown(stamped_in(255, 74, 0, 6, 0)),
        ("+6 Missing".to_string(), None)
    );
    assert_eq!(
        shown(stamped_in(255, 74, 1, 0, 0)),
        ("analysis".to_string(), Some(0))
    );
}

#[test]
fn a_period_or_step_in_a_reserved_time_unit_shows_its_raw_p1_and_p2() {
    // ON388 Table 4 names units 0 to 7, 10 to 14 and 254, and reserves 8, 9
    // and 15 to 253, so what P1 and P2 count there is as unknown as in the
    // missing unit (255). Before #1632, code 4 from 0 to 6 in unit 20 read
    // `0–6 time unit 20 accum`, a window of unknown length, and 123 read
    // `average of analyses every 6 time unit 20`.
    //
    // The hours are what they were: a start of 0 is 0 hours in any unit
    // that is not missing, and any other start in a unit with no fixed
    // length has none.
    for unit in [8u8, 9, 15, 20, 253] {
        for (centre, code, p1, p2, hours) in [
            (74, 2u8, 0u8, 6u8, Some(0)),
            (74, 3, 6, 12, None),
            (74, 4, 0, 6, Some(0)),
            (74, 4, 0, 0, Some(0)),
            (74, 5, 6, 12, None),
            (74, 6, 6, 0, None),
            (74, 7, 0, 6, Some(0)),
            (CENTRE_NCEP, 128, 6, 18, None),
            (CENTRE_NCEP, 132, 0, 0, Some(0)),
            (98, 128, 6, 18, None),
            (98, 130, 6, 18, None),
            (34, 131, 6, 18, None),
            // Steps between products.
            (74, 113, 0, 6, Some(0)),
            (74, 113, 6, 6, None),
            (74, 115, 6, 6, None),
            (74, 117, 6, 6, None),
            (74, 118, 0, 6, Some(0)),
            (74, 123, 0, 6, Some(0)),
            (74, 124, 6, 6, Some(0)),
            (74, 125, 6, 6, None),
            (34, 132, 0, 6, Some(0)),
        ] {
            assert_eq!(
                shown(stamped_in(unit, centre, code, p1, p2)),
                (
                    format!(
                        "time range {code}, P1 {p1} time unit {unit}, P2 {p2} time unit {unit}"
                    ),
                    hours
                ),
                "unit {unit}, center {centre} code {code}"
            );
        }
        // A lead is not a period: it keeps its text and its code, as one in
        // the missing unit keeps `Missing`, and has no hours unless it is 0.
        let pds = stamped_in(unit, 74, 0, 6, 0);
        assert_eq!(
            (shown(pds), fieldglass_grib1::forecast_hours(&pds)),
            ((format!("+6 time unit {unit}"), None), None),
            "unit {unit}"
        );
        assert_eq!(
            shown(stamped_in(unit, 74, 0, 0, 0)),
            (format!("+0 time unit {unit}"), Some(0)),
            "unit {unit}"
        );
        assert_eq!(
            shown(stamped_in(unit, 74, 1, 0, 0)),
            ("analysis".to_string(), Some(0)),
            "unit {unit}"
        );
    }
    // A named unit with no fixed length still reads in words.
    assert_eq!(
        shown(stamped_in(3, 74, 4, 0, 6)),
        ("0–6 month accum".to_string(), Some(0))
    );
}

#[test]
fn the_two_authorities_assign_the_same_wmo_time_ranges() {
    // ON388 Table 5 transcribes WMO's codes below 128 and adds NCEP's own
    // from 128. Over the WMO range it should assign exactly the codes eccodes'
    // master table does; a difference is a parse error in one snapshot.
    let wmo: BTreeSet<u8> = eccodes(74, "5").into_keys().collect();
    let ncep: BTreeSet<u8> = on388_table5()
        .into_keys()
        .filter(|&code| code < 128)
        .collect();
    assert_eq!(ncep, wmo);
    assert_eq!(wmo.len(), 20, "WMO codes lined up");
    let local: Vec<u8> = on388_table5()
        .into_keys()
        .filter(|&code| code >= 128)
        .collect();
    assert_eq!(local, (128..=140).collect::<Vec<u8>>());
}

#[test]
fn eccodes_reads_ncep_time_ranges_from_the_master_table() {
    // NCEP's local codes come from ON388 because eccodes 2.34.1 has no
    // `grib1/local/kwbc/5.table`. If a later eccodes adds one, this fails, and
    // NCEP's arms should be held to it as well.
    assert_eq!(eccodes(CENTRE_NCEP, "5"), eccodes(74, "5"));
}

#[test]
fn time_ranges_over_analyses_say_analyses_when_p1_is_zero() {
    // 113, 114 and JMA's 132 cover analyses as well as forecasts: WMO's text
    // says P1 = 0 for the analyses.
    let at = |centre, code| forecast_display(&stamped(centre, code, 0, 12));
    assert_eq!(
        at(74, 113),
        "average of initialized analyses issued every 12h"
    );
    assert_eq!(
        at(74, 114),
        "accum of initialized analyses issued every 12h"
    );
    assert_eq!(at(34, 132), "variance of analyses issued every 12h");
}

#[test]
fn ecmwf_133_steps_by_the_remainder_of_p1_over_24() {
    // The walk's P1 of 6 is its own remainder, so it cannot tell P1 mod 24
    // from P1. At P1 = 30 the products are 6 hours apart.
    assert_eq!(
        forecast_display(&stamped(98, 133, 30, 48)),
        "average of products every 6h from +30h to +48h"
    );
}

/// ECMWF's 133 reads only in hours, with P2 after P1 and a step (P1 mod 24)
/// that is not 0. Each other form shows raw and has no hours, which the
/// `forecast_hours` docs promise (#1684); in hours, forward, it starts at P1.
#[test]
fn ecmwf_133_has_hours_only_where_it_reads() {
    for (what, pds) in [
        ("in minutes", stamped_in(0, 98, 133, 30, 48)),
        ("in days", stamped_in(2, 98, 133, 1, 3)),
        ("P2 before P1", stamped(98, 133, 30, 6)),
        ("P2 equal to P1", stamped(98, 133, 6, 6)),
        ("P1 a whole number of days", stamped(98, 133, 24, 48)),
    ] {
        assert_eq!(fieldglass_grib1::forecast_hours(&pds), None, "{what}");
        let text = forecast_display(&pds);
        assert!(text.starts_with("time range 133, P1 "), "{what}: {text}");
    }
    assert_eq!(
        fieldglass_grib1::forecast_hours(&stamped(98, 133, 30, 48)),
        Some(30)
    );
}

#[test]
fn a_local_time_range_is_read_only_at_its_own_center() {
    // 133 is ECMWF's, 129 JMA's and 11 DWD's. The same code from another
    // center is not theirs to read, so it shows as an unknown code.
    assert_eq!(
        forecast_display(&stamped(34, 133, 6, 18)),
        "time range 133, P1 6h, P2 18h"
    );
    assert_eq!(
        forecast_display(&stamped(98, 129, 6, 18)),
        "time range 129, P1 6h, P2 18h"
    );
    assert_eq!(
        forecast_display(&stamped(74, 11, 6, 18)),
        "time range 11, P1 6h, P2 18h"
    );
}

#[test]
fn ncep_local_time_ranges_are_read_only_at_ncep() {
    // The same number means different things: NCEP 133 is a climatology of
    // forecasts a year apart, ECMWF 133 an average within one run.
    assert_eq!(
        forecast_display(&stamped(CENTRE_NCEP, 133, 6, 18)),
        "climatological average of 6–18h forecasts a year apart"
    );
    assert_eq!(
        forecast_display(&stamped(98, 133, 6, 18)),
        "average of products every 6h from +6h to +18h"
    );
    // 134-140 are NCEP's alone, and ECMWF's, JMA's and DWD's own codes are
    // not NCEP's to read.
    for centre in [74, 34, 98, 78] {
        for code in 134..=140 {
            assert_eq!(
                forecast_display(&stamped(centre, code, 6, 18)),
                format!("time range {code}, P1 6h, P2 18h"),
                "center {centre}"
            );
        }
    }
    assert_eq!(
        forecast_display(&stamped(CENTRE_NCEP, 11, 6, 18)),
        "time range 11, P1 6h, P2 18h"
    );
}

/// The display and the hours number of one restamped message: the two must
/// agree on whether the message has a lead at all.
fn shown(pds: ProductDefinition) -> (String, Option<i32>) {
    (
        forecast_display(&pds),
        fieldglass_grib1::forecast_hours(&pds),
    )
}

#[test]
fn ecmwf_133_with_no_step_shows_its_raw_p1_and_p2() {
    // P1 a whole number of days leaves P1 mod 24 at 0: products 0 hours
    // apart, which printed `every 0h` (#1554).
    assert_eq!(
        shown(stamped(98, 133, 24, 48)),
        ("time range 133, P1 24h, P2 48h".to_string(), None)
    );
    assert_eq!(
        shown(stamped(98, 133, 48, 72)),
        ("time range 133, P1 48h, P2 72h".to_string(), None)
    );
    // The 24 is a day in hours, so the code is not read in another unit.
    assert_eq!(
        shown(stamped_in(2, 98, 133, 1, 2)),
        ("time range 133, P1 24h, P2 48h".to_string(), None)
    );
}

#[test]
fn a_step_between_products_that_is_not_forward_shows_the_raw_form() {
    // 130 and 131 step by P2 - P1. P2 < P1 printed a negative interval, and
    // P2 = P1 an interval of 0h (#1554).
    for (centre, code) in [
        (98, 130),
        (34, 130),
        (34, 131),
        (CENTRE_NCEP, 129),
        (CENTRE_NCEP, 131),
    ] {
        for (p1, p2) in [(18, 6), (12, 12)] {
            assert_eq!(
                shown(stamped(centre, code, p1, p2)),
                (format!("time range {code}, P1 {p1}h, P2 {p2}h"), None),
                "center {centre}"
            );
        }
    }
    // WMO's 113-125 and JMA's 132 step by P2, so a P2 of 0 is no step.
    for (centre, code) in [
        (74, 113),
        (74, 114),
        (74, 115),
        (74, 116),
        (74, 117),
        (74, 118),
        (74, 119),
        (74, 123),
        (74, 124),
        (74, 125),
        (34, 132),
    ] {
        assert_eq!(
            shown(stamped(centre, code, 6, 0)),
            (format!("time range {code}, P1 6h, P2 0h"), None),
            "center {centre}"
        );
    }
    // A step forward still reads, whichever way P1 and P2 compare where the
    // step is P2 alone.
    assert_eq!(
        shown(stamped(74, 113, 24, 12)),
        (
            "average of +24h forecasts issued every 12h".to_string(),
            Some(24)
        )
    );
}

#[test]
fn sub_hour_units_show_minutes_rather_than_rounded_hours() {
    // Table 4: 13 is 15 minutes, 14 is 30 minutes, 0 a minute. A 15-minute
    // interval rounded to `every 0h` (#1554).
    assert_eq!(
        shown(stamped_in(13, 74, 123, 0, 1)),
        ("average of analyses every 15min".to_string(), Some(0))
    );
    assert_eq!(
        shown(stamped_in(14, 98, 130, 2, 3)),
        (
            "average of 60–90min products issued every 30min".to_string(),
            Some(1)
        )
    );
    assert_eq!(
        shown(stamped_in(0, 74, 113, 90, 120)),
        (
            "average of +90min forecasts issued every 2h".to_string(),
            Some(2)
        )
    );
    // A plain lead too; the hours number still rounds to its column.
    assert_eq!(
        shown(stamped_in(13, 74, 0, 1, 0)),
        ("+15min".to_string(), Some(0))
    );
    assert_eq!(
        shown(stamped_in(14, 74, 4, 0, 3)),
        ("0–90min accum".to_string(), Some(0))
    );
    // Whole hours stay hours: 8 × 15 minutes.
    assert_eq!(
        shown(stamped_in(13, 74, 0, 8, 0)),
        ("+2h".to_string(), Some(2))
    );
    // Seconds (254) that are not whole minutes stay seconds; time range 10
    // reads octets 19-20 as one P1.
    assert_eq!(
        shown(stamped_in(254, 74, 10, 0, 90)),
        ("+90s".to_string(), Some(0))
    );
    assert_eq!(
        shown(stamped_in(254, 74, 10, 0, 120)),
        ("+2min".to_string(), Some(0))
    );
}

#[test]
fn a_surface_field_reads_as_the_surface() {
    // ECMWF table 128 parameter 167, 2 m temperature, at level type 1. Its own
    // `.eccodes.ref.json` records `indicatorOfTypeOfLevel` 1.
    // Embedded, not read from disk: the wasm32-wasip1 job runs this under
    // wasmtime, which sees no absolute paths.
    let bytes = include_bytes!("fixtures/j_consecutive_latlon.grib1");
    let reader = fieldglass_grib1::Grib1Reader::from_bytes(bytes.to_vec()).expect("reader");
    let msg = reader.messages().first().expect("one message");
    assert_eq!(msg.pds().level_type, 1);
    assert_eq!(
        fieldglass_grib1::level_type_str(msg.pds()),
        "Ground or water surface"
    );
    assert_eq!(level_value_str(msg.pds()), None);
}

#[test]
fn ncep_243_is_the_convective_cloud_top_with_no_level_value() {
    let at = |centre| {
        let mut p = pds();
        p.level_type = 243;
        p.originating_centre = centre;
        p.level_value_1 = 3;
        p.level_value_2 = 7;
        p
    };
    assert_eq!(
        fieldglass_grib1::level_type_str(&at(CENTRE_NCEP)),
        "Convective cloud top level"
    );
    assert_eq!(level_value_str(&at(CENTRE_NCEP)), None);
    // NCEP's local code means nothing from another center.
    assert_eq!(fieldglass_grib1::level_type_str(&at(98)), "Level type 243");
}

#[test]
fn level_type_210_is_ncep_cloud_top_or_wmo_isobaric_pascals() {
    // The one code where NCEP's local table and eccodes' master table (an
    // ECMWF extension it applies to every center) disagree.
    let at = |centre| {
        let mut p = pds();
        p.level_type = 210;
        p.originating_centre = centre;
        p.level_value_1 = 0x03;
        p.level_value_2 = 0xe8;
        p
    };
    assert_eq!(
        fieldglass_grib1::level_type_str(&at(98)),
        "(Pa) Isobaric surface"
    );
    assert_eq!(level_value_str(&at(98)).as_deref(), Some("1000"));
    assert_eq!(
        fieldglass_grib1::level_type_str(&at(CENTRE_NCEP)),
        "Boundary layer cloud top level"
    );
    assert_eq!(level_value_str(&at(CENTRE_NCEP)), None);
}

/// A PDS with every field set here. It starts from a real message's, because
/// `ProductDefinition` is `#[non_exhaustive]` and cannot be built by a
/// literal outside its crate (#1076); every field is then overwritten.
fn pds() -> ProductDefinition {
    let bytes = include_bytes!("fixtures/j_consecutive_latlon.grib1");
    let reader = fieldglass_grib1::Grib1Reader::from_bytes(bytes.to_vec()).expect("reader");
    let mut p = *reader.messages()[0].pds();
    p.section_len = 28;
    p.table_version = 2;
    p.originating_centre = 74;
    p.generating_process = 0;
    p.grid_number = 255;
    p.has_gds = true;
    p.has_bms = false;
    p.parameter_id = 11;
    p.level_type = 1;
    p.level_value_1 = 0;
    p.level_value_2 = 0;
    p.reference_year = 24;
    p.reference_month = 1;
    p.reference_day = 1;
    p.reference_hour = 0;
    p.reference_minute = 0;
    p.time_unit = 1;
    p.p1 = 0;
    p.p2 = 0;
    p.time_range = 0;
    p.century = 21;
    p.sub_centre = 0;
    p.decimal_scale_factor = 0;
    p
}
