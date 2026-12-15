//! The examples run (#1077).
//!
//! An example is the first code a new user copies, so one that stops building
//! or stops answering is a broken front door. Each is run here as a user would
//! run it, `cargo run --example`, over its committed fixture with no network,
//! and its output is checked for what it is meant to say. None needs eccodes.
//!
//! Each runs only when the features it is declared to need are on, as in
//! `Cargo.toml`'s `required-features`.

use std::process::{Command, Output};

/// Runs `name` from `dir` (so a file it writes lands there) and returns its
/// output, failing the test when it exits with an error.
fn run_example(name: &str, dir: &std::path::Path, env: &[(&str, &str)]) -> String {
    let output: Output = Command::new(env!("CARGO"))
        .args([
            "run",
            "--quiet",
            "--manifest-path",
            concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
            "--example",
            name,
        ])
        .args(features())
        .current_dir(dir)
        .envs(env.iter().copied())
        .output()
        .expect("cargo runs");
    assert!(
        output.status.success(),
        "{name} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf-8 output")
}

/// The feature flags this test binary was built with, forwarded so a nested
/// `cargo run` builds the example under the same set and does not rebuild the
/// crate under another.
fn features() -> Vec<String> {
    let mut on = Vec::new();
    for (name, enabled) in [
        ("grib2", cfg!(feature = "grib2")),
        ("zarr", cfg!(feature = "zarr")),
        ("render", cfg!(feature = "render")),
        ("analysis", cfg!(feature = "analysis")),
    ] {
        if enabled {
            on.push(name);
        }
    }
    if on.is_empty() {
        return Vec::new();
    }
    // `--features` takes one comma-separated value.
    vec!["--features".into(), on.join(",")]
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("fieldglass-examples-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

#[cfg(feature = "grib2")]
#[test]
fn inventory_lists_the_field() {
    let dir = scratch("inventory");
    let out = run_example("what_is_in_this_file", &dir, &[]);
    assert!(out.contains("field 0:"), "{out}");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(feature = "grib2")]
#[test]
fn probe_reads_a_value_in_london() {
    let dir = scratch("probe");
    let out = run_example("what_was_the_value_here", &dir, &[]);
    assert!(out.contains("nearest grid point"), "{out}");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(all(feature = "grib2", feature = "render"))]
#[test]
fn render_saves_a_picture() {
    let dir = scratch("render");
    run_example("draw_it_as_a_picture", &dir, &[]);
    let picture = std::fs::read(dir.join("field.bmp")).expect("the picture was saved");
    assert_eq!(&picture[..2], b"BM", "a BMP file");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(all(feature = "grib2", feature = "analysis"))]
#[test]
fn compare_runs() {
    let dir = scratch("compare");
    let out = run_example("how_do_two_fields_compare", &dir, &[]);
    assert!(!out.trim().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(feature = "grib2")]
#[test]
fn find_by_name_keeps_the_named_field_and_refuses_an_unnamed_one() {
    let dir = scratch("by-name");
    let out = run_example("find_it_by_name", &dir, &[]);
    assert!(out.contains("field(s) named"), "{out}");
    assert!(
        out.contains("field 0:"),
        "the first field is found by its own name: {out}"
    );
    let none = run_example(
        "find_it_by_name",
        &dir,
        &[("FIELDGLASS_NAME", "no_such_name")],
    );
    assert!(none.contains("0 field(s) named no_such_name"), "{none}");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(feature = "zarr")]
#[test]
fn zarr_directory_opens_and_reads() {
    let dir = scratch("zarr");
    let out = run_example("open_a_zarr_directory", &dir, &[]);
    assert!(
        out.contains("v3_bytes"),
        "the store is named for its folder: {out}"
    );
    assert!(out.contains("24 values"), "a 4 by 6 array: {out}");
    let _ = std::fs::remove_dir_all(dir);
}
