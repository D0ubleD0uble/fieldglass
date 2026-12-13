//! The meter over hand-written guests, and the tables over hand-written docs.

use super::*;

/// A guest that marks, counts its argument down to zero, and marks again,
/// with work on both sides of the marks that must not be counted.
const LOOP_GUEST: &str = r#"
    (module
      (import "fieldglass_perf" "mark" (func $mark))
      (memory (export "memory") 1)
      (func (export "run") (param $n i32) (result i64)
        i32.const 1
        i32.const 2
        i32.add
        drop
        call $mark
        (block $done
          (loop $again
            local.get $n
            i32.eqz
            br_if $done
            local.get $n
            i32.const 1
            i32.sub
            local.set $n
            br $again))
        call $mark
        i32.const 3
        drop
        i64.const 0))
"#;

fn loop_fuel(n: u32) -> Result<u64, String> {
    Meter::from_module(LOOP_GUEST.as_bytes())?.run(Path::new("."), b"{}", n)
}

#[test]
fn only_the_work_between_the_marks_is_counted() {
    let zero = loop_fuel(0).expect("the loop guest runs");
    let ten = loop_fuel(10).expect("the loop guest runs");
    // A pass is eight instructions that cost fuel: the exit test (`local.get`,
    // `i32.eqz`, `br_if`), the decrement (`local.get`, `i32.const`, `i32.sub`,
    // `local.set`) and `br`. `loop` and `block` cost none.
    assert_eq!(ten - zero, 80);
    // No passes is the exit test and the second `call $mark`, and nothing of
    // the three fuelled instructions before the first mark or the two after
    // the second.
    assert_eq!(zero, 4);
    assert_eq!(loop_fuel(10), Ok(ten), "the same run, the same fuel");
}

#[test]
fn a_guest_that_does_not_mark_twice_is_refused() {
    let once = r#"
        (module
          (import "fieldglass_perf" "mark" (func $mark))
          (memory (export "memory") 1)
          (func (export "run") (param i32) (result i64)
            call $mark
            i64.const 0))
    "#;
    let meter = Meter::from_module(once.as_bytes()).expect("the guest compiles");
    let refused = meter.run(Path::new("."), b"{}", 0).unwrap_err();
    assert!(refused.contains("marked the fuel"), "{refused}");
}

#[test]
fn a_trap_reports_the_guest_panic_message() {
    let panics = r#"
        (module
          (import "fieldglass_perf" "fail" (func $fail (param i32 i32)))
          (memory (export "memory") 1)
          (data (i32.const 16) "the corpus is gone")
          (func (export "run") (param i32) (result i64)
            i32.const 16
            i32.const 18
            call $fail
            unreachable))
    "#;
    let meter = Meter::from_module(panics.as_bytes()).expect("the guest compiles");
    let refused = meter.run(Path::new("."), b"{}", 0).unwrap_err();
    assert!(refused.contains("the corpus is gone"), "{refused}");
}

#[test]
fn the_guest_reads_corpus_files_through_the_host() {
    // Reads `corpus.json` into memory at 64 and returns its length, or the
    // status as a negative number when a call fails.
    let reads = r#"
        (module
          (import "fieldglass_perf" "file_len" (func $len (param i32 i32) (result i64)))
          (import "fieldglass_perf" "file_read" (func $read (param i32 i32 i32 i32) (result i32)))
          (import "fieldglass_perf" "mark" (func $mark))
          (memory (export "memory") 1)
          (data (i32.const 0) "corpus.json../x")
          (func (export "run") (param $which i32) (result i64)
            (local $n i64)
            call $mark
            call $mark
            ;; 0: corpus.json; 1: a path outside the corpus.
            (if (result i64) (i32.eqz (local.get $which))
              (then
                (local.set $n (call $len (i32.const 0) (i32.const 11)))
                (if (i32.ne (call $read (i32.const 0) (i32.const 11) (i32.const 64)
                                        (i32.wrap_i64 (local.get $n))) (i32.const 0))
                  (then (local.set $n (i64.const -2))))
                (local.get $n))
              (else (call $len (i32.const 11) (i32.const 4))))))
    "#;
    let meter = Meter::from_module(reads.as_bytes()).expect("the guest compiles");
    let index = br#"{"inputs": {}}"#;
    let mut store = Store::new(
        &meter.engine,
        Host {
            dir: PathBuf::from("."),
            index: index.to_vec(),
            last: None,
            marks: Vec::new(),
            panic: None,
        },
    );
    store.set_fuel(START_FUEL).expect("fuel is on");
    let instance = meter
        .linker
        .instantiate(&mut store, &meter.module)
        .expect("the guest instantiates");
    let run = instance
        .get_typed_func::<u32, i64>(&mut store, "run")
        .expect("run");
    assert_eq!(run.call(&mut store, 0).expect("runs"), index.len() as i64);
    let memory = instance.get_memory(&mut store, "memory").expect("memory");
    assert_eq!(&memory.data(&store)[64..64 + index.len()], index);
    assert_eq!(run.call(&mut store, 1).expect("runs"), -1);
}

#[test]
fn the_host_serves_only_files_inside_the_corpus() {
    let mut host = Host {
        dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        index: b"{}".to_vec(),
        last: None,
        marks: Vec::new(),
        panic: None,
    };
    assert_eq!(host.file("corpus.json"), Some(&b"{}"[..]));
    assert!(host.file("Cargo.toml").is_some());
    assert!(host.file("src/lib.rs").is_some());
    assert_eq!(host.file("../Cargo.toml"), None);
    assert_eq!(host.file("src/../Cargo.toml"), None);
    assert_eq!(host.file("/etc/hostname"), None);
    assert_eq!(host.file(""), None);
    assert_eq!(host.file("no-such-file"), None);
}

const DIGEST: &str = "abc123";

fn doc(fuel_table: &str) -> String {
    format!(
        "Corpus digest: `{DIGEST}`\n\n\
         <!-- perf-gate:table:begin — regenerate with tools/check_perf_gate.py --write -->\n\
         | Scenario | Cells | Instructions | Est. cycles |\n\
         |---|---:|---:|---:|\n\
         | `grib2-5.42-L/decode` | 65,160 | 9,742,453 | 1 |\n\
         | `grib2-5.42-L/open` | 0 | 4,960 | 1 |\n\
         | `grib2-5.3-L/decode` | 65,160 | 14,738,700 | 1 |\n\
         | `grib2-5.40-L/decode` | 65,160 | 30,606,733 | 1 |\n\
         | `netcdf4-zlib-L/slice` | 65,160 | 16,876,883 | 1 |\n\
         <!-- perf-gate:table:end -->\n\n\
         {TABLE_BEGIN}\n{fuel_table}{TABLE_END}\n"
    )
}

fn readme(table: &str) -> String {
    format!("# wasm\n\n{README_BEGIN}\n{table}{README_END}\n\nAfter.\n")
}

fn measured(scale: f64) -> Measured {
    let rows: [(&str, u32); 4] = [
        ("grib2-5.3-L/decode", 20_000_000),
        ("grib2-5.40-L/decode", 40_000_000),
        ("grib2-5.42-L/decode", 10_000_000),
        ("netcdf4-zlib-L/slice", 30_000_000),
    ];
    Measured {
        digest: DIGEST.to_string(),
        rows: rows
            .iter()
            .map(|&(id, fuel)| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "test counts scaled by a few percent, far inside u64"
                )]
                let fuel = (f64::from(fuel) * scale).round() as u64;
                (id.to_string(), fuel)
            })
            .collect(),
    }
}

/// The doc and README as `--write` records them from `measured(1.0)`.
fn recorded() -> (String, String) {
    write(&doc(""), &readme(""), &measured(1.0)).expect("the tables render")
}

#[test]
fn a_written_table_checks_clean_and_shows_every_column() {
    let (doc, readme) = recorded();
    assert_eq!(check(&doc, &readme, &measured(1.0)), Ok(vec![]));
    assert!(
        doc.contains("| `grib2-5.42-L/decode` | 10,000,000 | 9,742,453 | 1.03 |"),
        "{doc}"
    );
    assert!(
        readme.contains("(`grib2-5.40-L/decode`) | 65,160 | 30,606,733 | 40,000,000 | 1.31× |"),
        "{readme}"
    );
    assert!(readme.starts_with("# wasm\n\n"), "{readme}");
    assert!(
        readme.ends_with(&format!("{README_END}\n\nAfter.\n")),
        "{readme}"
    );
    // Writing again over a written doc changes nothing.
    assert_eq!(
        write(&doc, &readme, &measured(1.0)),
        Ok((doc.clone(), readme.clone()))
    );
}

#[test]
fn a_count_may_move_two_percent_either_way_and_no_more() {
    let (doc, readme) = recorded();
    assert_eq!(check(&doc, &readme, &measured(1.02)), Ok(vec![]));
    assert_eq!(check(&doc, &readme, &measured(0.98)), Ok(vec![]));
    let up = check(&doc, &readme, &measured(1.021)).expect("the doc parses");
    assert_eq!(up.len(), 4, "{up:?}");
    assert!(up[0].ends_with("(+2.1%)"), "{up:?}");
    let down = check(&doc, &readme, &measured(0.979)).expect("the doc parses");
    assert_eq!(down.len(), 4, "{down:?}");
    assert!(down[0].ends_with("(-2.1%)"), "{down:?}");
}

#[test]
fn a_scenario_added_or_gone_fails() {
    let (doc, readme) = recorded();
    let mut more = measured(1.0);
    more.rows.push(("grib2-5.42-L/open".to_string(), 5));
    let failures = check(&doc, &readme, &more).expect("the doc parses");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("grib2-5.42-L/open: measured 5 fuel"),
        "{failures:?}"
    );

    let mut fewer = measured(1.0);
    fewer.rows.retain(|(id, _)| id != "grib2-5.3-L/decode");
    let failures = check(&doc, &readme, &fewer).expect("the doc parses");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("grib2-5.3-L/decode: in the fuel table but not measured"),
        "{failures:?}"
    );
}

#[test]
fn a_hand_edit_or_a_readme_left_behind_fails() {
    let (doc, readme) = recorded();
    let edited = doc.replace("| 1.03 |", "| 1.10 |");
    assert_ne!(edited, doc);
    let failures = check(&edited, &readme, &measured(1.0)).expect("the doc parses");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("the fuel table is not"),
        "{failures:?}"
    );

    let edited = readme.replace("40,000,000", "41,000,000");
    let failures = check(&doc, &edited, &measured(1.0)).expect("the doc parses");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("the wasm README's decode table"),
        "{failures:?}"
    );

    // The instruction table re-recorded and the fuel tables not.
    let moved = doc.replace("9,742,453", "9,000,000");
    let failures = check(&moved, &readme, &measured(1.0)).expect("the doc parses");
    assert_eq!(failures.len(), 2, "{failures:?}");
}

#[test]
fn another_corpus_fails() {
    let (doc, readme) = recorded();
    let mut other = measured(1.0);
    other.digest = "def456".to_string();
    let failures = check(&doc, &readme, &other).expect("the doc parses");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("the corpus digest is def456"),
        "{failures:?}"
    );
}

#[test]
fn missing_markers_or_rows_are_errors() {
    let (doc, readme) = recorded();
    assert!(check(&doc.replace(TABLE_END, ""), &readme, &measured(1.0)).is_err());
    assert!(check(&doc, &readme.replace(README_BEGIN, ""), &measured(1.0)).is_err());
    assert!(write(&doc, "no markers", &measured(1.0)).is_err());

    let mut unknown = measured(1.0);
    unknown.rows.push(("grib1-simple-L/decode".to_string(), 1));
    let refused = write(&doc, &readme, &unknown).unwrap_err();
    assert!(
        refused.contains("no row in the instruction table"),
        "{refused}"
    );

    let mut short = measured(1.0);
    short.rows.retain(|(id, _)| id != "grib2-5.40-L/decode");
    let refused = write(&doc, &readme, &short).unwrap_err();
    assert!(refused.contains("which has no fuel row"), "{refused}");

    let twice = doc.replace(
        "| `grib2-5.3-L/decode` | 65,160",
        "| `grib2-5.42-L/decode` | 65,160 | 1 | 1 |\n| `grib2-5.3-L/decode` | 65,160",
    );
    assert!(check(&twice, &readme, &measured(1.0)).is_err());
}

#[test]
fn json_round_trips() {
    let measured = measured(1.0);
    assert_eq!(from_json(&to_json(&measured)), Ok(measured));
    assert!(from_json("{}").is_err());
    assert!(from_json(r#"{"digest": "x", "order": ["a"], "fuel": {}}"#).is_err());
}

#[test]
fn counts_are_grouped_by_thousands() {
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(999), "999");
    assert_eq!(grouped(1_000), "1,000");
    assert_eq!(grouped(12_345_678), "12,345,678");
}

#[test]
fn only_the_decoding_operations_are_fuelled() {
    use crate::Codec;
    for op in [Op::Decode, Op::Slice, Op::Scrub, Op::Codec(Codec::Jpeg2000)] {
        assert!(fueled(op), "{op:?}");
    }
    for op in [
        Op::Open,
        Op::Place,
        Op::Variables,
        Op::PlaceSlice,
        Op::Warp,
        Op::Palette,
        Op::Render,
        Op::Contours,
    ] {
        assert!(!fueled(op), "{op:?}");
    }
}
