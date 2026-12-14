//! A view as a document (#1528, ADR-0023): read, written, checked, and carried
//! inside a PNG.
//!
//! The documents and PNGs are `tests/fixtures/views/`, built by
//! `tools/build_view_fixtures.py`. The PNG with a view in it was written there
//! by Python and checked with Pillow, so `png_with_view` is compared with a
//! second writer, not with itself.

use std::collections::BTreeSet;

use fieldglass::{
    Error, IDENTITY_KEYS, Session, VIEW_PNG_KEYWORD, VIEW_VERSION, ViewSelection, ViewSource,
    ViewSpec, png_with_view, read_view, view_in_png, write_view,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("tests/fixtures/views/{name}");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn text(name: &str) -> String {
    String::from_utf8(fixture(name)).expect("a view document is UTF-8")
}

/// The refusal `read_view` gives `doc`, as its code and its text.
fn refusal(doc: &str) -> (String, String) {
    let e = read_view(doc).expect_err("the view is refused");
    (e.code().to_string(), e.message())
}

fn refused_with(doc: &str, says: &str) {
    let (code, message) = refusal(doc);
    assert_eq!(code, "invalid_view", "{doc}: {message}");
    assert!(
        message.contains(says),
        "{doc}: `{message}` does not say `{says}`"
    );
}

/// A whole view, with every group set: a document of every key.
fn whole() -> ViewSpec {
    read_view(&text("message.fgview.json")).expect("the fixture reads")
}

#[test]
fn a_view_reads_and_writes_back_to_the_same_document() {
    for name in ["message.fgview.json", "variable.fgview.json"] {
        let doc = text(name);
        let view = read_view(&doc).unwrap_or_else(|e| panic!("{name}: {}", e.message()));
        assert_eq!(write_view(&view).expect("it writes"), doc, "{name}");
        assert_eq!(
            read_view(&write_view(&view).unwrap()).unwrap(),
            view,
            "{name}"
        );
    }
}

#[test]
fn every_group_is_read_into_its_type() {
    let view = whole();
    assert_eq!(view.version, VIEW_VERSION);
    assert_eq!(view.fieldglass.as_deref(), Some("0.7.0"));
    let ViewSelection::Message { index, identity } = view.selection.clone().unwrap() else {
        panic!("a message selection");
    };
    assert_eq!(index, 0);
    assert_eq!(identity["parameterNumber"], 1);
    let value = serde_json::to_value(&view).unwrap();
    assert_eq!(value["scaleMode"], "log10");
    assert_eq!(value["projection"]["target"], "polar_stereographic");
    assert_eq!(value["projection"]["preset"], "south");
    assert_eq!(value["projection"]["orientation"], "flipped");
    assert_eq!(value["projection"]["resampling"], "bilinear");
    assert_eq!(value["range"]["mode"], "manual");
    assert_eq!(value["range"]["max"], 100.0);
    assert_eq!(value["overlays"]["layers"]["coastline"]["color"], "#ff8800");
    assert_eq!(value["compare"]["fieldB"]["identity"]["edition"], "grib1");

    let variable = read_view(&text("variable.fgview.json")).unwrap();
    let value = serde_json::to_value(&variable).unwrap();
    assert_eq!(value["selection"]["indices"]["time"], 3);
    assert_eq!(value["camera"]["lonMax"], 250.0);
    assert_eq!(value["animation"]["loop"], true);
}

#[test]
fn a_view_names_only_what_it_sets() {
    let view = read_view(&text("minimal.fgview.json")).expect("a minimal view reads");
    assert!(view.colormap.is_none() && view.range.is_none() && view.projection.is_none());
    // Written whole: a group left out is written as null.
    let written: serde_json::Value = serde_json::from_str(&write_view(&view).unwrap()).unwrap();
    assert_eq!(written["camera"], serde_json::Value::Null);
}

#[test]
fn a_key_no_reader_knows_is_ignored() {
    let view = read_view(&text("extra_keys.fgview.json")).expect("unknown keys are ignored");
    assert_eq!(view, whole());
}

#[test]
fn a_newer_view_is_refused_with_its_version() {
    let e = read_view(&text("newer.fgview.json")).unwrap_err();
    assert_eq!(e.code(), "invalid_view");
    match &e {
        Error::InvalidView { newer_version, .. } => assert_eq!(*newer_version, Some(3)),
        other => panic!("{other:?}"),
    }
    assert!(e.help().is_some_and(|h| h.contains("update")));
    // Refused as newer before any key is read: version 3 names a selection
    // of a kind this build does not know.
    let wire = serde_json::to_value(&e).unwrap();
    assert_eq!(wire["newerVersion"], 3);
}

#[test]
fn a_version_one_record_is_left_to_the_extension() {
    refused_with(
        &text("record_v1.fgview.json"),
        "VS Code extension's own record",
    );
    // Version 2 is the one this build reads, and nothing newer is "older".
    assert_eq!(VIEW_VERSION, 2);
}

#[test]
fn what_is_not_a_view_is_refused() {
    refused_with("", "not JSON");
    refused_with("{\"version\": 2", "not JSON");
    refused_with("[2]", "not a JSON object");
    refused_with("{}", "states no version");
    refused_with("{\"version\": \"2\"}", "is not a version");
    refused_with("{\"version\": 2.5}", "is not a version");
    refused_with("{\"version\": 0}", "is not a version");
    refused_with("{\"version\": -1}", "is not a version");
    refused_with("{\"version\": 4294967296}", "is not a version");
    // A newer version is told apart from one that is not a version.
    let e = read_view("{\"version\": 4294967295}").unwrap_err();
    assert!(matches!(
        e,
        Error::InvalidView {
            newer_version: Some(4_294_967_295),
            ..
        }
    ));
    let e = read_view("{\"version\": 3}").unwrap_err();
    assert!(matches!(
        e,
        Error::InvalidView {
            newer_version: Some(3),
            ..
        }
    ));
    let e = read_view("{\"version\": 2, \"colormap\": 7}").unwrap_err();
    assert!(matches!(
        e,
        Error::InvalidView {
            newer_version: None,
            ..
        }
    ));
}

#[test]
fn a_name_no_list_holds_is_refused_with_the_nearest() {
    refused_with(&text("unknown_target.fgview.json"), "lambert_conformal");
    let doc = |scale: &str| format!("{{\"version\": 2, \"scaleMode\": \"{scale}\"}}");
    refused_with(&doc("log"), "log10");
    let doc = |source: &str| format!("{{\"version\": 2, \"source\": {source}}}");
    refused_with(&doc("{\"kind\": \"url\", \"uri\": \"https://x\"}"), "url");
    refused_with(
        &doc("{\"kind\": \"file\", \"uri\": \"\"}"),
        "source.uri is empty",
    );
    let doc = |orientation: &str| {
        format!("{{\"version\": 2, \"projection\": {{\"orientation\": \"{orientation}\"}}}}")
    };
    refused_with(&doc("upside_down"), "upside_down");
    refused_with(
        "{\"version\": 2, \"compare\": {\"op\": \"a_times_b\"}}",
        "compare.op",
    );
}

#[test]
fn an_identity_has_to_say_which_parameter_level_and_time() {
    refused_with(&text("short_identity.fgview.json"), "leaves out discipline");
    let with = |identity: &str| {
        format!(
            "{{\"version\": 2, \"selection\": {{\"kind\": \"message\", \"index\": 0, \"identity\": {identity}}}}}"
        )
    };
    refused_with(&with("{}"), "states no edition");
    refused_with(&with("{\"edition\": \"bufr\"}"), "edition \"bufr\"");
    // Each key, left out alone, is refused by its name.
    for (edition, keys) in IDENTITY_KEYS {
        for left_out in *keys {
            let mut identity = serde_json::Map::new();
            identity.insert("edition".into(), (*edition).into());
            for k in *keys {
                if k != left_out {
                    identity.insert((*k).into(), serde_json::Value::Null);
                }
            }
            refused_with(
                &with(&serde_json::Value::Object(identity).to_string()),
                &format!("leaves out {left_out}"),
            );
        }
    }
    // The same rule holds for Field B and the v component.
    let mut view = whole();
    let field_b = |view: &mut ViewSpec| view.compare.as_mut().unwrap().field_b.clone();
    assert!(field_b(&mut view).is_some());
    let doc = write_view(&view)
        .unwrap()
        .replace("\"tableVersion\": 2,\n", "");
    refused_with(
        &doc,
        "compare.fieldB names a message whose identity leaves out tableVersion",
    );
}

/// Every key `IDENTITY_KEYS` names is a key of a real message's fingerprint, so
/// a rename of one in `MessageFingerprint` fails here rather than refusing
/// every view. The full key list of each edition is pinned as well: a key
/// renamed or removed from the fingerprint is a key of version 2 of the view,
/// and that takes a new view version (ADR-0023).
#[test]
fn identity_keys_are_fingerprint_keys() {
    let pinned: &[(&str, &str, &[&str])] = &[
        (
            "grib2",
            "tests/fixtures/gfs_0p25_rh_2mb.grib2",
            &[
                "edition",
                "discipline",
                "productTemplate",
                "productOctets",
                "ensembleType",
                "ensembleMember",
                "derivedForecast",
                "localCentre",
                "parameterCategory",
                "parameterNumber",
                "firstSurface",
                "secondSurface",
                "referenceTime",
                "forecastTimeUnit",
                "forecastTime",
                "rangeEnd",
                "statistics",
                "gridTemplate",
                "dimensions",
                "dataPoints",
            ],
        ),
        (
            "grib1",
            "../fieldglass-grib1/tests/fixtures/cmc_wind_300_2010052400_p012.grib",
            &[
                "edition",
                "tableVersion",
                "parameter",
                "localCentre",
                "levelType",
                "levelOctets",
                "referenceTime",
                "timeUnit",
                "p1",
                "p2",
                "timeRange",
                "extensionOctets",
                "gridType",
                "gridNumber",
                "dimensions",
            ],
        ),
    ];
    for (edition, file, all) in pinned {
        let session = Session::open(std::fs::read(file).unwrap()).unwrap();
        let fingerprint = serde_json::to_value(session.message(0).unwrap().fingerprint).unwrap();
        let keys: BTreeSet<&str> = fingerprint
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(fingerprint["edition"], *edition);
        assert_eq!(
            keys,
            all.iter().copied().collect::<BTreeSet<_>>(),
            "the {edition} fingerprint's keys changed: a view saves them, so a key renamed or \
             removed takes a new view version (ADR-0023); a key added needs only this list"
        );
        let required = IDENTITY_KEYS
            .iter()
            .find(|(e, _)| e == edition)
            .map(|(_, k)| *k)
            .unwrap();
        for k in required {
            assert!(
                keys.contains(k),
                "{edition}: IDENTITY_KEYS names {k}, which the fingerprint lacks"
            );
        }
    }
    assert_eq!(IDENTITY_KEYS.len(), pinned.len(), "every edition is pinned");
}

#[test]
fn values_a_reader_refuses() {
    let set = |path: &str, value: &str| {
        let mut v: serde_json::Value = serde_json::from_str(&text("message.fgview.json")).unwrap();
        let mut at = &mut v;
        let keys: Vec<&str> = path.split('.').collect();
        for k in &keys[..keys.len() - 1] {
            at = &mut at[*k];
        }
        at[keys[keys.len() - 1]] = serde_json::from_str(value).unwrap();
        v.to_string()
    };
    // Each is read when it is in range, so the refusal is the check's.
    assert!(read_view(&set("projection.centerLat", "90.0")).is_ok());
    refused_with(
        &set("projection.centerLat", "90.5"),
        "projection.centerLat is 90.5",
    );
    refused_with(&set("projection.centerLat", "-91"), "past a pole");
    assert!(read_view(&set("camera.latMin", "-90")).is_ok());
    refused_with(&set("camera.latMin", "-90.01"), "camera.latMin");
    refused_with(&set("camera.latMax", "100"), "camera.latMax");
    refused_with(
        &set("overlays.layers.coastline.color", "\"orange\""),
        "not a color written #rrggbb",
    );
    refused_with(
        &set("overlays.layers.coastline.color", "\"#ff880\""),
        "#rrggbb",
    );
    refused_with(
        &set("overlays.layers.coastline.color", "\"#ff880g\""),
        "#rrggbb",
    );
    // One hex digit too many is not a color either.
    refused_with(
        &set("overlays.layers.coastline.color", "\"#ff88000\""),
        "#rrggbb",
    );
    refused_with(
        &set("overlays.layers.coastline.color", "\"ff8800f\""),
        "#rrggbb",
    );
    refused_with(
        &set("overlays.layers.coastline.width", "0"),
        "must be above 0",
    );
    refused_with(
        &set("overlays.graticuleSpacing", "-5"),
        "overlays.graticuleSpacing",
    );
    refused_with(
        &set("overlays.contours.interval", "0"),
        "overlays.contours.interval",
    );
    refused_with(
        &set("overlays.contours.width", "0"),
        "overlays.contours.width",
    );
    refused_with(
        &set("overlays.contours.color", "\"red\""),
        "overlays.contours.color",
    );
    refused_with(
        &set("overlays.vectors", "{\"on\": true, \"spacing\": 0}"),
        "overlays.vectors.spacing",
    );
    refused_with(
        &set("overlays.vectors", "{\"on\": true, \"width\": -1}"),
        "overlays.vectors.width",
    );
    refused_with(
        &set("overlays.vectors", "{\"on\": true, \"color\": \"#12\"}"),
        "overlays.vectors.color",
    );
    refused_with(
        &set(
            "overlays.vectors",
            "{\"on\": true, \"v\": {\"kind\": \"message\", \"index\": 1, \"identity\": {}}}",
        ),
        "overlays.vectors.v",
    );
    refused_with(&set("animation", "{\"speed\": 0}"), "animation.speed");
    refused_with(
        &set(
            "selection",
            "{\"kind\": \"variable\", \"variable\": \"t\", \"y\": \"lat\", \"x\": \"lat\", \"indices\": {}}",
        ),
        "twice",
    );
    refused_with(
        &set(
            "selection",
            "{\"kind\": \"variable\", \"variable\": \"\", \"y\": \"lat\", \"x\": \"lon\", \"indices\": {}}",
        ),
        "no name",
    );
    refused_with(
        &set(
            "selection",
            "{\"kind\": \"variable\", \"variable\": \"t\", \"y\": \"lat\", \"x\": \"lon\", \"indices\": {\"time\": -1}}",
        ),
        "invalid value",
    );
}

#[test]
fn a_view_built_in_rust_is_checked_before_it_is_written() {
    let mut view = ViewSpec::new(
        ViewSource::File { uri: "t.nc".into() },
        ViewSelection::Variable {
            variable: "t".into(),
            y: "lat".into(),
            x: "lon".into(),
            indices: Default::default(),
        },
    );
    assert_eq!(view.version, VIEW_VERSION);
    assert_eq!(view.fieldglass.as_deref(), Some(env!("CARGO_PKG_VERSION")));
    assert!(write_view(&view).is_ok());
    let mut range = fieldglass::ViewRange::default();
    range.min = Some(f64::NAN);
    view.range = Some(range);
    let e = write_view(&view).unwrap_err();
    assert!(e.message().contains("range.min is NaN"), "{}", e.message());
    let e = png_with_view(&fixture("no_view.png"), &view).unwrap_err();
    assert_eq!(e.code(), "invalid_view");
    view.range = None;
    view.version = 1;
    assert_eq!(write_view(&view).unwrap_err().code(), "invalid_view");
    // Nor a version this build does not write: a view it wrote as 3 would
    // claim rules it does not keep.
    view.version = VIEW_VERSION + 1;
    assert_eq!(write_view(&view).unwrap_err().code(), "invalid_view");
}

// ---------------------------------------------------------------------------
// In a PNG
// ---------------------------------------------------------------------------

#[test]
fn a_png_carries_its_view_as_the_second_writer_wrote_it() {
    let view = whole();
    let written = png_with_view(&fixture("no_view.png"), &view).unwrap();
    assert_eq!(
        written,
        fixture("with_view.png"),
        "the same bytes the Python writer produced and Pillow read"
    );
    assert_eq!(view_in_png(&written).unwrap(), Some(view));
    assert_eq!(view_in_png(&fixture("no_view.png")).unwrap(), None);
}

#[test]
fn a_png_exported_again_names_one_view() {
    let first = png_with_view(&fixture("no_view.png"), &whole()).unwrap();
    let other = read_view(&text("variable.fgview.json")).unwrap();
    let again = png_with_view(&first, &other).unwrap();
    assert_eq!(view_in_png(&again).unwrap(), Some(other.clone()));
    // The old chunk went: written onto the plain picture, it is the same.
    assert_eq!(
        again,
        png_with_view(&fixture("no_view.png"), &other).unwrap()
    );
}

/// `png` with `extra` appended as one more chunk just before IEND.
fn with_chunk(png: &[u8], kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let iend = png.len() - 12;
    let mut out = png[..iend].to_vec();
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = kind.to_vec();
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc(&crc_input).to_be_bytes());
    out.extend_from_slice(&png[iend..]);
    out
}

/// An independent CRC-32, bit by bit, for building damaged chunks.
fn crc(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in bytes {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn view_chunk(flag: u8, text: &[u8]) -> Vec<u8> {
    let mut data = VIEW_PNG_KEYWORD.as_bytes().to_vec();
    data.extend_from_slice(&[0, flag, 0, 0, 0]);
    data.extend_from_slice(text);
    data
}

#[test]
fn a_damaged_or_doubled_view_chunk_is_refused() {
    let plain = fixture("no_view.png");
    let doc = serde_json::to_string(&whole()).unwrap();

    // Two view chunks: nothing says which one is the view.
    let two = with_chunk(
        &fixture("with_view.png"),
        b"iTXt",
        &view_chunk(0, doc.as_bytes()),
    );
    let e = view_in_png(&two).unwrap_err();
    assert_eq!(e.code(), "invalid_view");
    assert!(e.message().contains("two view chunks"));
    // Writing over it keeps one.
    let one = png_with_view(&two, &whole()).unwrap();
    assert_eq!(one, fixture("with_view.png"));

    // Compressed, which Fieldglass does not write.
    let e = view_in_png(&with_chunk(&plain, b"iTXt", &view_chunk(1, b"x"))).unwrap_err();
    assert_eq!(e.code(), "unsupported");

    // A view that is not one.
    let e = view_in_png(&with_chunk(
        &plain,
        b"iTXt",
        &view_chunk(0, b"{\"version\":3}"),
    ))
    .unwrap_err();
    assert!(matches!(
        e,
        Error::InvalidView {
            newer_version: Some(3),
            ..
        }
    ));
    let e = view_in_png(&with_chunk(&plain, b"iTXt", &view_chunk(0, &[0xFF, 0xFE]))).unwrap_err();
    assert!(e.message().contains("not UTF-8"), "{}", e.message());

    // Cut before its text.
    let mut short = VIEW_PNG_KEYWORD.as_bytes().to_vec();
    short.extend_from_slice(&[0, 0, 0, 0]);
    let e = view_in_png(&with_chunk(&plain, b"iTXt", &short)).unwrap_err();
    assert_eq!(e.code(), "decode");
    let mut shorter = VIEW_PNG_KEYWORD.as_bytes().to_vec();
    shorter.push(0);
    let e = view_in_png(&with_chunk(&plain, b"iTXt", &shorter)).unwrap_err();
    assert_eq!(e.code(), "decode");

    // A text chunk of another keyword, and a tEXt of ours, are not views.
    let mut other = b"Comment".to_vec();
    other.extend_from_slice(&[0, 0, 0, 0, 0]);
    other.extend_from_slice(doc.as_bytes());
    assert_eq!(
        view_in_png(&with_chunk(&plain, b"iTXt", &other)).unwrap(),
        None
    );
    let mut text_chunk = VIEW_PNG_KEYWORD.as_bytes().to_vec();
    text_chunk.push(0);
    text_chunk.extend_from_slice(doc.as_bytes());
    assert_eq!(
        view_in_png(&with_chunk(&plain, b"tEXt", &text_chunk)).unwrap(),
        None
    );

    // A view chunk whose CRC does not match is damaged.
    let mut damaged = fixture("with_view.png");
    let crc_at = damaged.len() - 12 - 4;
    damaged[crc_at] ^= 0x01;
    let e = view_in_png(&damaged).unwrap_err();
    assert_eq!(e.code(), "decode");
    assert!(e.message().contains("CRC"));
    // Exported again, the damaged view is replaced, not refused: the new one
    // is the only view the PNG names.
    let other = read_view(&text("variable.fgview.json")).unwrap();
    let again = png_with_view(&damaged, &other).unwrap();
    assert_eq!(
        again,
        png_with_view(&fixture("no_view.png"), &other).unwrap()
    );
}

#[test]
fn what_is_not_a_png_is_refused() {
    let view = whole();
    for bytes in [&b""[..], b"GIF89a", &b"\x89PNG\r\n\x1a"[..]] {
        assert_eq!(
            png_with_view(bytes, &view).unwrap_err().code(),
            "unsupported_format"
        );
        assert_eq!(view_in_png(bytes).unwrap_err().code(), "unsupported_format");
    }
    let png = fixture("no_view.png");
    // Cut anywhere before IEND's end, the chunks run past the end.
    for cut in [9, 16, 20, 40, png.len() - 1] {
        let e = view_in_png(&png[..cut]).unwrap_err();
        assert_eq!(e.code(), "decode", "cut at {cut}: {}", e.message());
        assert_eq!(
            png_with_view(&png[..cut], &view).unwrap_err().code(),
            "decode"
        );
    }
    // A chunk stating more than a chunk may hold, or more than is there.
    let mut huge = png.clone();
    huge[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(
        view_in_png(&huge)
            .unwrap_err()
            .message()
            .contains("more than a chunk may hold")
    );
    huge[8..12].copy_from_slice(&0x7FFF_FFFFu32.to_be_bytes());
    assert!(
        view_in_png(&huge)
            .unwrap_err()
            .message()
            .contains("the file ends first")
    );
    // The first chunk has to be IHDR.
    let mut wrong = png.clone();
    wrong[12..16].copy_from_slice(b"IDAT");
    assert!(
        view_in_png(&wrong)
            .unwrap_err()
            .message()
            .contains("not IHDR")
    );
}

#[test]
fn bytes_after_iend_are_kept() {
    let mut png = fixture("no_view.png");
    png.extend_from_slice(b"trailing");
    let out = png_with_view(&png, &whole()).unwrap();
    assert!(out.ends_with(b"IEND\xAE\x42\x60\x82trailing"));
    assert_eq!(view_in_png(&out).unwrap(), Some(whole()));
}

/// The checked-in schema describes the keys a written view has, at the top
/// and in every group.
#[test]
fn the_schema_names_every_key_a_view_is_written_with() {
    let schema: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string("schema/api.schema.json").unwrap()).unwrap();
    let defs = &schema["$defs"];
    let written: serde_json::Value = serde_json::to_value(whole()).unwrap();
    let keys = |v: &serde_json::Value| -> BTreeSet<String> {
        v.as_object().unwrap().keys().cloned().collect()
    };
    let props = |name: &str| keys(&defs[name]["properties"]);
    assert_eq!(keys(&written), props("ViewSpec"));
    assert_eq!(keys(&written["colormap"]), props("ViewColormap"));
    assert_eq!(keys(&written["range"]), props("ViewRange"));
    assert_eq!(keys(&written["projection"]), props("ViewProjection"));
    assert_eq!(keys(&written["camera"]), props("ViewCamera"));
    assert_eq!(keys(&written["overlays"]), props("ViewOverlays"));
    assert_eq!(
        keys(&written["overlays"]["contours"]),
        props("ViewContours")
    );
    assert_eq!(
        keys(&written["overlays"]["layers"]["coastline"]),
        props("ViewLayer")
    );
    assert_eq!(keys(&written["compare"]), props("ViewCompare"));
    assert_eq!(keys(&written["plots"]), props("ViewPlots"));
    let variable = serde_json::to_value(read_view(&text("variable.fgview.json")).unwrap()).unwrap();
    assert_eq!(keys(&variable["animation"]), props("ViewAnimation"));
    // A sent type: no key is required but the version.
    assert_eq!(
        defs["ViewSpec"]["required"]
            .as_array()
            .map(Vec::len)
            .unwrap_or(0),
        0,
        "every key of a view may be left out; read_view requires the version itself"
    );
}
