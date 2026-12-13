//! `Session::find_messages` and `Session::variable`: messages and variables
//! found by name, through the real readers (#1071).
//!
//! The filter follows `grib_ls -w`: `key=a/b` keeps a message whose key is
//! one of the values, `key!=a/b` one whose key is none of them, and a message
//! is kept when it meets every condition. The first test replays eccodes
//! 2.34.1 on `uv_mismatch.grib1`, a file where eccodes' `shortName`, `level`
//! and `step` and this crate's `abbreviation`, `level` and `forecast_hours`
//! agree, so its answers are an oracle for the matching rules.
//!
//! The ambiguities a name filter meets in real files (#1071, 2026-12-10) are
//! each a test below. The filter answers with every message it keeps, so a
//! caller sees them; the variable lookup refuses a name that could mean more
//! than one variable, with the candidates.

use fieldglass::{Error, KeyCondition, MessageFilter, Session, variable_named};

const UV1: &[u8] = include_bytes!("fixtures/uv_mismatch.grib1");
const UV2: &[u8] = include_bytes!("fixtures/uv_mismatch.grib2");
const MEMBERS: &[u8] = include_bytes!("fixtures/uv_members.grib2");
const LEAD_HOURS: &[u8] = include_bytes!("fixtures/lead_hours.grib1");
const DERIVED: &[u8] = include_bytes!("fixtures/uv_derived.grib2");
const MN2T3: &[u8] = include_bytes!("fixtures/ecmwf_ifs_0p25_mn2t3.grib2");
const MX2T3: &[u8] = include_bytes!("fixtures/ecmwf_ifs_0p25_mx2t3.grib2");
const DERIVED_MAX: &[u8] =
    include_bytes!("../../fieldglass-grib2/tests/fixtures/derived_max_4_12.grib2");
const PERCENTILE_MIN: &[u8] =
    include_bytes!("../../fieldglass-grib2/tests/fixtures/percentile_min_4_10.grib2");
const APCP: &[u8] = include_bytes!("fixtures/nbm_core_co_apcp.grib2");
const APCP_PROB: &[u8] = include_bytes!("fixtures/nbm_core_co_apcp_prob.grib2");
const TPG100: &[u8] = include_bytes!("fixtures/ecmwf_ifs_0p25_tpg100.grib2");
const MONTHLY_ANALYSES: &[u8] = include_bytes!("fixtures/monthly_mean_of_analyses.grib2");
const MONTHLY_ACCUMS: &[u8] = include_bytes!("fixtures/monthly_mean_of_6h_accums.grib2");
const SAME_NAME: &[u8] = include_bytes!("fixtures/netcdf4_same_name_in_groups.nc");
const GROUPED: &[u8] = include_bytes!("../../fieldglass-netcdf/tests/fixtures/netcdf4_grouped.nc");
const ERSST: &[u8] =
    include_bytes!("../../fieldglass-netcdf/tests/fixtures/ersst_v5_187001_cdf1.nc");

fn open(parts: &[&[u8]]) -> Session {
    Session::open(parts.concat()).expect("the fixture opens")
}

fn one_of(values: &[&str]) -> KeyCondition {
    KeyCondition::one_of(values.iter().copied())
}

fn none_of(values: &[&str]) -> KeyCondition {
    KeyCondition::none_of(values.iter().copied())
}

fn found(session: &Session, filter: &MessageFilter) -> Vec<u32> {
    session
        .find_messages(filter)
        .expect("a filter over messages")
}

/// The same where-clauses as `grib_ls -w` on the same file, with eccodes'
/// answers. eccodes counts from 1 and this from 0. Recorded with eccodes
/// 2.34.1:
///
/// ```text
/// $ grib_ls -p count,shortName,typeOfLevel,level,step uv_mismatch.grib1
/// 1  10u  heightAboveGround  10   0
/// 2  10v  heightAboveGround  10   0
/// 3  10v  isobaricInhPa      850  0
/// 4  10v  heightAboveGround  10   6
/// 5  10v  isobaricInhPa      850  6
/// 6  10v  surface            0    0
/// 7  10v  surface            5    0
/// 8  10v  unknown            0    0
/// $ grib_ls -w '<clause>' -p count uv_mismatch.grib1
/// ```
///
/// Messages 6 to 8 are at a surface, or a level type no table names, whose
/// GRIB1 level octets are not a level: eccodes still computes a `level` of 0
/// or 5 for them, and [`fieldglass::MessageInfo::level`] is `null`. No clause
/// below names 0 or 5, so the two agree on every one.
#[test]
fn a_filter_keeps_what_grib_ls_keeps() {
    let session = open(&[UV1]);
    let cases: [(&str, MessageFilter, &[u32]); 9] = [
        (
            "shortName=10v",
            MessageFilter::new().short_name(one_of(&["10v"])),
            &[2, 3, 4, 5, 6, 7, 8],
        ),
        (
            "shortName=10v,level=850",
            MessageFilter::new()
                .short_name(one_of(&["10v"]))
                .level(one_of(&["850"])),
            &[3, 5],
        ),
        (
            "shortName=10v,level=850/10",
            MessageFilter::new()
                .short_name(one_of(&["10v"]))
                .level(one_of(&["850", "10"])),
            &[2, 3, 4, 5],
        ),
        (
            "shortName!=10v",
            MessageFilter::new().short_name(none_of(&["10v"])),
            &[1],
        ),
        (
            "level!=850/10",
            MessageFilter::new().level(none_of(&["850", "10"])),
            &[6, 7, 8],
        ),
        (
            "shortName=10v,step=6",
            MessageFilter::new()
                .short_name(one_of(&["10v"]))
                .step(one_of(&["6"])),
            &[4, 5],
        ),
        (
            "level=850,step!=6",
            MessageFilter::new()
                .level(one_of(&["850"]))
                .step(none_of(&["6"])),
            &[3],
        ),
        (
            "shortName=10u/10v,level!=10",
            MessageFilter::new()
                .short_name(one_of(&["10u", "10v"]))
                .level(none_of(&["10"])),
            &[3, 5, 6, 7, 8],
        ),
        // No clause: every message, as `grib_ls` without `-w`.
        ("", MessageFilter::new(), &[1, 2, 3, 4, 5, 6, 7, 8]),
    ];
    for (clause, filter, eccodes) in cases {
        let from_one: Vec<u32> = eccodes.iter().map(|count| count - 1).collect();
        assert_eq!(found(&session, &filter), from_one, "-w {clause}");
    }
}

/// Every key, and each way a value is compared, on GRIB2: text exactly, a
/// number numerically, and `missing` as the key stated as `null`.
#[test]
fn each_key_compares_text_numbers_and_missing() {
    let session = open(&[UV2]);
    // `level` as GRIB2 states it: pascals for an isobaric surface, so 85000
    // and not eccodes' 850.
    let level = |values: &[&str]| found(&session, &MessageFilter::new().level(one_of(values)));
    assert_eq!(level(&["85000"]), [2, 4]);
    assert_eq!(level(&["850"]), [] as [u32; 0]);
    // A number is compared as a number: `10.0` and `1e1` are the level `10`,
    // and `0.30` the level `0.3`.
    assert_eq!(level(&["10"]), [0, 1, 3, 5, 6, 12, 13]);
    assert_eq!(level(&["10.0"]), level(&["10"]));
    assert_eq!(level(&["1e1"]), level(&["10"]));
    assert_eq!(level(&["0.30"]), [7, 8]);
    // A surface that names a place is its name, as text.
    assert_eq!(level(&["Ground or water surface"]), [9]);
    assert_eq!(level(&["ground or water surface"]), [] as [u32; 0]);
    // `missing`: the message states no level (a surface coded missing).
    assert_eq!(level(&["missing"]), [10]);
    assert_eq!(level(&["MISSING"]), [10]);
    assert_eq!(level(&["Missing"]), [10]);
    assert_eq!(level(&["mIssing"]), [] as [u32; 0]);
    // `NaN` and `inf` read as no number, so they are text, which no level is.
    assert_eq!(level(&["NaN"]), [] as [u32; 0]);
    assert_eq!(level(&["inf"]), [] as [u32; 0]);

    let level_type =
        |values: &[&str]| found(&session, &MessageFilter::new().level_type(one_of(values)));
    assert_eq!(level_type(&["Isobaric surface (Pa)"]), [2, 4]);
    // Code Table 4.5 names 255 `Missing`: the text, which is also eccodes'
    // `missing` for a surface coded 255.
    assert_eq!(level_type(&["Missing"]), [10]);

    let step = |values: &[&str]| found(&session, &MessageFilter::new().step(one_of(values)));
    assert_eq!(step(&["210"]), [3, 4]);
    assert_eq!(step(&["198", "210"]), [3, 4, 6]);
    assert_eq!(step(&["210.0"]), [3, 4]);
    // Text is the forecast as a message list words it.
    assert_eq!(step(&["+198h"]), [6]);
    assert_eq!(step(&["missing"]), [] as [u32; 0]);

    let short_name =
        |values: &[&str]| found(&session, &MessageFilter::new().short_name(one_of(values)));
    assert_eq!(short_name(&["UGRD"]), [0, 7, 12]);
    // Exactly, case and all, as eccodes compares a string key.
    assert_eq!(short_name(&["ugrd"]), [] as [u32; 0]);
    assert_eq!(short_name(&["missing"]), [] as [u32; 0]);

    // Every condition at once, and a `noneOf` beside a `oneOf`.
    let all = MessageFilter::new()
        .short_name(one_of(&["VGRD"]))
        .level_type(one_of(&["Specified height above ground (m)"]))
        .level(none_of(&["0.3"]))
        .step(one_of(&["204"]));
    // 11 states no height, so its level is its surface's name, which is not
    // 0.3.
    assert_eq!(found(&session, &all), [1, 5, 11, 13]);
}

/// A message that states no value for a key never equals a value: `oneOf`
/// does not keep it and `noneOf` does, as `grib_ls -w` treats a string key it
/// cannot get. The GRIB1 file's surface messages state no level.
#[test]
fn a_key_a_message_does_not_state_equals_nothing() {
    let session = open(&[UV1]);
    let none_of_ten = found(&session, &MessageFilter::new().level(none_of(&["10"])));
    assert_eq!(none_of_ten, [2, 4, 5, 6, 7]);
    let missing = found(&session, &MessageFilter::new().level(one_of(&["missing"])));
    assert_eq!(missing, [5, 6, 7]);
    let stated = found(&session, &MessageFilter::new().level(none_of(&["missing"])));
    assert_eq!(stated, [0, 1, 2, 3, 4]);
}

/// A step is stated by its hours, not its text. The second message of
/// `lead_hours.grib1` has a time range (200) Fieldglass describes but
/// cannot put hours on, so its step is missing even though it has text,
/// and its text still matches as text.
#[test]
fn a_step_with_text_but_no_hours_is_missing() {
    let session = open(&[LEAD_HOURS]);
    let hours: Vec<Option<i32>> = (0..2)
        .map(|i| session.message(i).expect("a message").forecast_hours)
        .collect();
    assert_eq!(hours, [Some(0), None]);
    let missing = MessageFilter::new().step(one_of(&["missing"]));
    assert_eq!(found(&session, &missing), [1]);
    let stated = MessageFilter::new().step(none_of(&["missing"]));
    assert_eq!(found(&session, &stated), [0]);
    let text = MessageFilter::new().step(one_of(&["time range 200, P1 12h, P2 0h"]));
    assert_eq!(found(&session, &text), [1]);
}

/// RAP writes `WEASD:surface` under four step texts (#1071). The same shape
/// built from committed messages: temperature at 2 m as a 0–3h minimum and
/// maximum, a 0–6h maximum of an ensemble, and a 6–12h minimum of a
/// percentile. Name and level keep all four; the step tells them apart.
#[test]
fn one_name_and_level_under_four_step_texts_are_four_messages() {
    let session = open(&[MN2T3, MX2T3, DERIVED_MAX, PERCENTILE_MIN]);
    let texts: Vec<Option<String>> = (0..4)
        .map(|i| session.message(i).expect("a message").forecast)
        .collect();
    assert_eq!(
        texts,
        ["0–3h min", "0–3h max", "0–6h max", "6–12h min"].map(|t| Some(t.to_string()))
    );
    let name_and_level = MessageFilter::new()
        .short_name(one_of(&["TMP"]))
        .level(one_of(&["2"]));
    assert_eq!(found(&session, &name_and_level), [0, 1, 2, 3]);
    // A number is where each period ends, and `a-b` the period, as
    // `grib_ls -w` reads them on the same four messages (eccodes 2.34.1):
    //
    //   $ grib_ls -p shortName,startStep,endStep,step,stepRange four.grib2
    //   mn2t3  0  3   3   0-3
    //   mx2t3  0  3   3   0-3
    //   mx2t6  0  6   6   0-6
    //   mn2t6  6  12  12  6-12
    //   step=0: none   step=3: 1 2   step=6: 3   step=12: 4
    //   step=6/12: 3 4   step!=6: 1 2 4   stepRange=0-6: 3
    //
    // `step=0-6` keeps nothing in eccodes, whose `step` is a number; here
    // `a-b` is its `stepRange`.
    let step = |values: &[&str]| found(&session, &name_and_level.clone().step(one_of(values)));
    assert_eq!(step(&["0"]), [] as [u32; 0]);
    assert_eq!(step(&["3"]), [0, 1]);
    assert_eq!(step(&["6"]), [2]);
    assert_eq!(step(&["12"]), [3]);
    assert_eq!(step(&["6", "12"]), [2, 3]);
    assert_eq!(step(&["0-6"]), [2]);
    assert_eq!(step(&["0-3"]), [0, 1]);
    assert_eq!(step(&["6-12"]), [3]);
    assert_eq!(step(&["0-12", "3-6"]), [] as [u32; 0]);
    assert_eq!(
        found(&session, &name_and_level.clone().step(none_of(&["6"]))),
        [0, 1, 3]
    );
    // The text singles one out, as a message list words it.
    assert_eq!(
        found(
            &session,
            &name_and_level.clone().step(one_of(&["0–3h max"]))
        ),
        [1]
    );
    // An ASCII hyphen is not the en dash the text uses.
    assert_eq!(
        found(&session, &name_and_level.step(one_of(&["0-3h max"]))),
        [] as [u32; 0]
    );
}

/// An accumulation's step is where it ends, as `grib_ls -w` reads it: the
/// NBM's 0–1h precipitation and its probability at `1`, ECMWF's 12–36h
/// `tpg100` at `36` and not at `12`. Recorded with eccodes 2.34.1 on the three
/// messages concatenated:
///
/// ```text
/// $ grib_ls -p shortName,startStep,endStep,stepRange acc.grib2
/// tp      0   1   0-1
/// tp      0   1   0-1
/// tpg100  12  36  12-36
/// step=1: 1 2   step=0: none   step=36: 3   step=12: none
/// stepRange=0-1: 1 2   stepRange=12-36: 3   step!=1: 3   step=1/36: 1 2 3
/// ```
#[test]
fn an_accumulation_is_at_the_hour_it_ends() {
    let session = open(&[APCP, APCP_PROB, TPG100]);
    let step = |condition: KeyCondition| found(&session, &MessageFilter::new().step(condition));
    let cases: [(&str, KeyCondition, &[u32]); 8] = [
        ("step=1", one_of(&["1"]), &[1, 2]),
        ("step=0", one_of(&["0"]), &[]),
        ("step=36", one_of(&["36"]), &[3]),
        ("step=12", one_of(&["12"]), &[]),
        ("stepRange=0-1", one_of(&["0-1"]), &[1, 2]),
        ("stepRange=12-36", one_of(&["12-36"]), &[3]),
        ("step!=1", none_of(&["1"]), &[3]),
        ("step=1/36", one_of(&["1", "36"]), &[1, 2, 3]),
    ];
    for (clause, condition, eccodes) in cases {
        let from_one: Vec<u32> = eccodes.iter().map(|count| count - 1).collect();
        assert_eq!(step(condition), from_one, "-w {clause}");
    }
}

/// GRIB1's period is P1 to P2 of time-range indicators 2 to 5. Six messages
/// of `uv_mismatch.grib1` with PDS octets 19-21 rewritten, byte for byte what
/// `grib_set -s timeRangeIndicator=…,P1=…,P2=…` writes, and eccodes 2.34.1's
/// answers on them:
///
/// ```text
/// $ grib_ls -p timeRangeIndicator,P1,P2,startStep,endStep,stepRange g1.grib1
/// 4  0  6   0  6   0-6
/// 1  6  0   6  6   6
/// 3  6  12  6  12  6-12
/// 4  6  6   6  6   6
/// 2  0  12  0  12  0-12
/// 5  6  24  6  24  6-24
/// step=0: none   step=6: 1 2 4   step=12: 3 5   step=24: 6
/// stepRange=0-6: 1   stepRange=6-12: 3   stepRange=0-12: 5
/// stepRange=6-24: 6   step!=6: 3 5 6
/// ```
///
/// One difference, on purpose: an analysis (indicator 1) is at the
/// reference time whatever P1 holds (FM 92 Code Table 5), so the second
/// message is at `0` here, where eccodes puts it at P1.
#[test]
fn a_grib1_period_runs_from_p1_to_p2() {
    let session = Session::open(grib1_periods()).expect("the patched messages open");
    let step = |condition: KeyCondition| found(&session, &MessageFilter::new().step(condition));
    // `-0` is the number 0, at either end of a period too.
    assert_eq!(step(one_of(&["-0"])), step(one_of(&["0"])));
    assert_eq!(step(one_of(&["-0-6", "-0.0-12"])), [0, 4]);
    assert_eq!(
        step(one_of(&["0"])),
        [1],
        "the analysis, which eccodes puts at 6"
    );
    assert_eq!(step(one_of(&["6"])), [0, 3], "eccodes adds the analysis");
    assert_eq!(step(one_of(&["12"])), [2, 4]);
    assert_eq!(step(one_of(&["24"])), [5]);
    assert_eq!(step(one_of(&["0-6"])), [0]);
    assert_eq!(step(one_of(&["6-12"])), [2]);
    assert_eq!(step(one_of(&["0-12"])), [4]);
    assert_eq!(step(one_of(&["6-24"])), [5]);
    // A period that starts where it ends is written as one number.
    assert_eq!(step(one_of(&["6-6"])), [] as [u32; 0]);
    assert_eq!(step(none_of(&["6"])), [1, 2, 4, 5]);
}

/// A statistic over successive runs (Code Table 4.11 type 1) is at its
/// forecast time, and of two time ranges the one within a run (type 2) is
/// the period, as eccodes' `endStep` reads them. eccodes 2.34.1:
///
/// ```text
/// $ grib_ls -p stepType,startStep,endStep,step,stepRange <file>
/// monthly_mean_of_analyses.grib2   avgd   0  0  0  0
/// monthly_mean_of_6h_accums.grib2  accum  0  6  6  0-262800
/// ```
///
/// The first is a 720-hour mean of analyses at the reference time; the second
/// a month of 6-hour accumulations, whose `stepRange` eccodes writes from the
/// month (`0-262800`) while its `endStep` is 6. Here `0-6` is that period.
///
/// Two copies with section 4 rewritten, byte for byte what `grib_set` writes,
/// reach the two rules about units. With the mean's range made one within a
/// run and counted in months (`typeOfTimeIncrement=2,
/// indicatorOfUnitForTimeRange=3`), its end is 720 months on: eccodes counts
/// a month as 30 days and puts it at 518400; a month has no fixed length in
/// hours, so here it has no number. With the accumulations' forecast time
/// counted in months (`indicatorOfUnitOfTimeRange=3`), it is still 0, which
/// is no time in any unit, and eccodes and this both put the end at 6.
#[test]
fn a_statistic_over_runs_is_at_its_forecast_time() {
    let analyses = open(&[MONTHLY_ANALYSES]);
    let accums = open(&[MONTHLY_ACCUMS]);
    let step = |session: &Session, values: &[&str]| {
        found(session, &MessageFilter::new().step(one_of(values)))
    };
    assert_eq!(step(&analyses, &["0"]), [0]);
    assert_eq!(step(&analyses, &["720", "0-720"]), [] as [u32; 0]);
    assert_eq!(step(&accums, &["6"]), [0]);
    assert_eq!(step(&accums, &["0-6"]), [0]);
    assert_eq!(step(&accums, &["0"]), [] as [u32; 0]);

    // Section 4 starts at octet 127 in both files.
    let section_4 = 126;
    let rewrite = |bytes: &[u8], octets: &[(usize, u8, u8)]| {
        let mut bytes = bytes.to_vec();
        for &(octet, was, now) in octets {
            assert_eq!(bytes[section_4 + octet - 1], was, "octet {octet}");
            bytes[section_4 + octet - 1] = now;
        }
        Session::open(bytes).expect("the rewritten message opens")
    };
    let in_months = rewrite(MONTHLY_ANALYSES, &[(48, 1, 2), (49, 1, 3)]);
    for value in ["0", "720", "518400", "0-518400", "missing"] {
        assert_eq!(step(&in_months, &[value]), [] as [u32; 0], "step={value}");
    }
    let from_zero_months = rewrite(MONTHLY_ACCUMS, &[(18, 1, 3)]);
    assert_eq!(step(&from_zero_months, &["6"]), [0]);
}

/// Six messages of `uv_mismatch.grib1` with P1, P2 and the time-range
/// indicator (PDS octets 19-21) rewritten, as `a_grib1_period_runs_from_p1_to_p2`
/// describes: periods 0-6, an analysis, 6-12, 6-6, 0-12 and 6-24.
fn grib1_periods() -> Vec<u8> {
    let messages = grib1_messages(UV1);
    [
        (0, 0, 6, 4),
        (1, 6, 0, 1),
        (2, 6, 12, 3),
        (3, 6, 6, 4),
        (4, 0, 12, 2),
        (5, 6, 24, 5),
    ]
    .iter()
    .flat_map(|&(i, p1, p2, time_range)| {
        let mut message = messages[i].to_vec();
        // PDS octets 19, 20 and 21, after the 8-octet indicator section.
        message[8 + 18..8 + 21].copy_from_slice(&[p1, p2, time_range]);
        message
    })
    .collect()
}

/// The messages of a GRIB1 file, each by the length its indicator section
/// states (octets 5-7).
fn grib1_messages(bytes: &[u8]) -> Vec<&[u8]> {
    let mut messages = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let length = usize::from(rest[4]) << 16 | usize::from(rest[5]) << 8 | usize::from(rest[6]);
        let (message, after) = rest.split_at(length);
        messages.push(message);
        rest = after;
    }
    messages
}

/// RRFS writes `COLMD` four times under `anl`, once per aerosol (#1071), and
/// two members of an ensemble are the same shape: nothing a filter reads tells
/// them apart. Both are kept, never one of them.
#[test]
fn fields_a_filter_cannot_tell_apart_are_all_kept() {
    let session = open(&[MEMBERS]);
    let filter = MessageFilter::new()
        .short_name(one_of(&["VGRD"]))
        .level(one_of(&["2"]))
        .step(one_of(&["0"]));
    assert_eq!(found(&session, &filter), [1, 2]);
    let members: Vec<Option<u8>> = [1, 2]
        .iter()
        .map(|&i| session.message(i).expect("a message").ensemble_member)
        .collect();
    assert_eq!(members, [Some(1), Some(7)]);

    // An ensemble's member and its derived products (#1850) likewise.
    let session = open(&[DERIVED]);
    let at_analysis = MessageFilter::new()
        .short_name(one_of(&["VGRD"]))
        .level(one_of(&["2"]))
        .step(one_of(&["+0h"]));
    assert_eq!(found(&session, &at_analysis), [1, 2, 3, 4]);
}

/// An RRFS probability field has eight lines of one name and level (#1071).
/// The NBM's precipitation and its probability of exceeding a threshold are
/// the same: one name, level and step, two fields. Both are kept.
#[test]
fn a_field_and_its_probability_are_both_kept() {
    let session = open(&[APCP, APCP_PROB]);
    let filter = MessageFilter::new()
        .short_name(one_of(&["APCP"]))
        .level_type(one_of(&["Ground or water surface"]))
        .step(one_of(&["0–1h accum"]));
    assert_eq!(found(&session, &filter), [0, 1]);
    // They are two fields: their identities differ.
    let identity = |i| session.message(i).expect("a message").fingerprint;
    assert_ne!(identity(0), identity(1));
}

/// A condition with no values, or an empty one, is refused, as `grib_ls -w
/// level=` is: it could only ever keep nothing or everything.
#[test]
fn a_condition_with_nothing_to_compare_is_refused() {
    let session = open(&[UV1]);
    for filter in [
        MessageFilter::new().short_name(one_of(&[])),
        MessageFilter::new().level(none_of(&[])),
        MessageFilter::new().step(one_of(&["6", ""])),
        MessageFilter::new().level_type(none_of(&[""])),
    ] {
        let err = session.find_messages(&filter).expect_err("refused");
        assert_eq!(err.code(), "invalid_option", "{filter:?}: {err}");
    }
    // The refusal names the key.
    let err = session
        .find_messages(&MessageFilter::new().level(one_of(&[])))
        .expect_err("refused");
    assert!(err.to_string().contains("`level`"), "{err}");
}

/// On the wire: camelCase keys, a condition of one key, and an unknown or
/// misspelt key refused rather than dropped, which would keep every message.
#[test]
fn the_filter_reads_from_json_strictly() {
    let filter: MessageFilter = serde_json::from_str(
        r#"{"shortName":{"oneOf":["10v"]},"level":{"noneOf":["10"]},"step":{"oneOf":["0"]}}"#,
    )
    .expect("a filter");
    assert_eq!(
        filter,
        MessageFilter::new()
            .short_name(one_of(&["10v"]))
            .level(none_of(&["10"]))
            .step(one_of(&["0"]))
    );
    assert_eq!(
        serde_json::from_str::<MessageFilter>("{}").expect("empty"),
        MessageFilter::new()
    );
    for refused in [
        r#"{"shortname":{"oneOf":["10v"]}}"#,
        r#"{"shortName":{"oneof":["10v"]}}"#,
        r#"{"shortName":{"oneOf":["10v"],"noneOf":["10u"]}}"#,
        r#"{"shortName":["10v"]}"#,
        r#"{"shortName":{"oneOf":[10]}}"#,
    ] {
        assert!(
            serde_json::from_str::<MessageFilter>(refused).is_err(),
            "{refused} should be refused"
        );
    }
}

/// Each lookup belongs to one addressing mode, and the other one is refused
/// with the call to make instead.
#[test]
fn each_lookup_refuses_the_other_addressing() {
    let messages = open(&[UV1]);
    let err = messages.variable("10v").expect_err("a message stream");
    assert_eq!(err.code(), "wrong_addressing");
    assert!(err.to_string().contains("find_messages"), "{err}");

    let variables = Session::open(ERSST.to_vec()).expect("opens");
    let err = variables
        .find_messages(&MessageFilter::new())
        .expect_err("a variable dataset");
    assert_eq!(err.code(), "wrong_addressing");
    assert!(err.to_string().contains("`variable`"), "{err}");
}

/// Two variables of one name in two groups (#1071): the end of the name could
/// mean either, so it is refused with both, and each is found by its whole
/// name. A root variable whose whole name is also the end of a nested one's
/// is found by it.
#[test]
fn a_name_in_two_groups_is_refused_with_both() {
    let session = Session::open(SAME_NAME.to_vec()).expect("opens");
    let names: Vec<String> = session.variables().into_iter().map(|v| v.name).collect();
    assert_eq!(
        names,
        ["analysis/t2m", "forecast/msl", "forecast/t2m", "msl"]
    );

    let err = session.variable("t2m").expect_err("ambiguous");
    assert_eq!(err.code(), "ambiguous_variable");
    let Error::AmbiguousVariable {
        variable,
        candidates,
        ..
    } = &err
    else {
        panic!("expected ambiguous_variable, got {err:?}");
    };
    assert_eq!(variable, "t2m");
    assert_eq!(candidates, &["analysis/t2m", "forecast/t2m"]);
    assert!(err.help().is_some());
    // Each candidate is a name that finds its variable.
    for candidate in candidates {
        assert_eq!(
            &session.variable(candidate).expect("whole name").name,
            candidate
        );
    }
    // A leading `/` is the root: a whole path from it finds its variable,
    // and a name from it is never the end of a longer path.
    assert_eq!(
        session.variable("/forecast/t2m").expect("found").name,
        "forecast/t2m"
    );
    assert_eq!(session.variable("/msl").expect("at the root").name, "msl");
    let rooted = session.variable("/t2m").expect_err("no t2m at the root");
    assert_eq!(rooted.code(), "no_such_variable");
    assert_eq!(
        session.variable("/forecast/msl").expect("found").name,
        "forecast/msl"
    );
    assert_eq!(
        session.variable("/msl/x").expect_err("nothing").code(),
        "no_such_variable"
    );

    // `msl` is the root variable's whole name and the end of `forecast/msl`.
    assert_eq!(session.variable("msl").expect("whole name").name, "msl");
    assert_eq!(session.variable("forecast/msl").expect("found").index, 1);

    // On the wire, the candidates are data a host can offer.
    let wire = serde_json::to_value(&err).expect("serializes");
    assert_eq!(
        wire,
        serde_json::json!({
            "code": "ambiguous_variable",
            "variable": "t2m",
            "candidates": ["analysis/t2m", "forecast/t2m"],
        })
    );
}

/// The end of a nested name finds the one variable it ends: its last part or
/// any trailing run of its parts, compared part by part and exactly.
#[test]
fn the_end_of_a_name_finds_the_one_variable_it_ends() {
    let session = Session::open(GROUPED.to_vec()).expect("opens");
    let found = |name: &str| session.variable(name).map(|v| v.name);
    assert_eq!(found("qa_value").as_deref(), Ok("PRODUCT/qa_value"));
    assert_eq!(
        found("surface_altitude").as_deref(),
        Ok("PRODUCT/SUPPORT_DATA/surface_altitude")
    );
    assert_eq!(
        found("SUPPORT_DATA/surface_altitude").as_deref(),
        Ok("PRODUCT/SUPPORT_DATA/surface_altitude")
    );
    // Part by part: `altitude` is not a part of `surface_altitude`.
    for absent in [
        "altitude", "ALTITUDE", "Qa_value", "PRODUCT", "", "/", "time",
    ] {
        let err = session.variable(absent).expect_err(absent);
        assert_eq!(err.code(), "no_such_variable", "{absent:?}");
        let Error::NoSuchVariable { variable, .. } = &err else {
            panic!("{err:?}");
        };
        assert_eq!(variable, absent);
    }
}

/// `variable(v.name)` is `v`, for every variable of every array fixture here:
/// a whole name always finds its variable.
#[test]
fn every_variable_is_found_by_its_own_name() {
    for bytes in [SAME_NAME, GROUPED, ERSST] {
        let session = Session::open(bytes.to_vec()).expect("opens");
        let variables = session.variables();
        assert!(!variables.is_empty());
        for v in &variables {
            assert_eq!(&session.variable(&v.name).expect("its own name"), v);
            assert_eq!(
                &variable_named(&variables, &v.name).expect("its own name"),
                v
            );
        }
    }
}

/// The filter reads each message once and compares a handful of strings, so a
/// stream of thousands of messages is filtered in time linear in its length.
#[test]
fn a_long_stream_is_filtered_in_linear_time() {
    let copies = 2_000;
    let session = Session::open(UV1.repeat(copies)).expect("opens");
    let filter = MessageFilter::new()
        .short_name(one_of(&["10v"]))
        .level(one_of(&["850", "10"]));
    let started = std::time::Instant::now();
    let kept = found(&session, &filter);
    let took = started.elapsed();
    assert_eq!(kept.len(), 4 * copies);
    // Generous: about 0.1 s in a debug build here. A quadratic scan of 16,000
    // messages would take minutes.
    assert!(took < std::time::Duration::from_secs(30), "{took:?}");
}

/// A long list of values costs each message a lookup, not a pass over the
/// list (#1071 review: a million values over 16,000 messages took 78 s). Here
/// 16,200 messages, most with a period, against 600,000 values on each of two
/// keys, a third each text, numbers and periods. Testing every value against
/// every message is billions of comparisons, tens of seconds in a debug build
/// for any one of the three kinds; looked up in sets it is about two seconds
/// here, most of it reading the values.
#[test]
fn a_long_list_of_values_is_looked_up_not_scanned() {
    let copies = 2_700;
    let session = Session::open(grib1_periods().repeat(copies)).expect("opens");
    let many = |extra: &str| -> Vec<String> {
        (0..600_000)
            .map(|i| match i % 3 {
                0 => format!("{i}.5"),
                1 => format!("name{i}"),
                _ => format!("{}-{}", i + 100, i + 101),
            })
            .chain([extra.to_string()])
            .collect()
    };
    let filter = MessageFilter::new()
        .level(KeyCondition::one_of(many("850.0")))
        .step(KeyCondition::none_of(many("6")));
    let started = std::time::Instant::now();
    let kept = found(&session, &filter);
    let took = started.elapsed();
    // Level 850 and a step other than 6: the 6-12h and 0-12h periods, the
    // third and fifth message of each copy.
    assert_eq!(kept.len(), 2 * copies);
    assert!(
        kept.iter().all(|i| i % 6 == 2 || i % 6 == 4),
        "{:?}",
        &kept[..4]
    );
    assert!(took < std::time::Duration::from_secs(8), "{took:?}");
}
