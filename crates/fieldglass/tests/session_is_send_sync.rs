//! `Session` is `Send` and `Sync` (#1527).
//!
//! A host can open a file on one thread and decode it on another, and read one
//! session from two threads at once: the VS Code extension lists a file on the
//! host's thread while a render runs on a worker thread. The first test holds
//! for every feature set, so a field that is not thread-safe fails this file's
//! build. The second reads one session from several threads through the state
//! it keeps between calls, and checks every thread gets the answer a lone
//! thread gets.

use fieldglass::Session;

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn session_is_send_and_sync() {
    assert_send_sync::<Session>();
}

/// Probes of two reduced grids through one session, from several threads at
/// once, agree with each grid probed alone through a session of its own.
///
/// A probe on a reduced grid keeps the nearest-point index it built for the
/// next probe of that grid (#1796), so threads alternating between two grids
/// keep replacing each other's index. Each must still get its own grid's
/// answer. Not on wasm32-wasip1, which has no threads.
#[cfg(all(feature = "grib1", feature = "grib2", not(target_family = "wasm")))]
#[test]
fn threads_probing_one_session_agree_with_a_session_per_grid() {
    use fieldglass::DecodeOptions;

    const N32: &[u8] =
        include_bytes!("../../fieldglass-grib1/tests/fixtures/reduced_gg_n32_smooth.grib1");
    const O32: &[u8] =
        include_bytes!("../../fieldglass-grib2/tests/fixtures/octahedral_gaussian_o32.grib2");

    let n32 = Session::open(N32.to_vec()).expect("N32 opens");
    let o32 = Session::open(O32.to_vec()).expect("O32 opens");
    let fields = [
        n32.decode(0, &DecodeOptions::default())
            .expect("N32 decodes"),
        o32.decode(0, &DecodeOptions::default())
            .expect("O32 decodes"),
    ];
    // Both probed through a third session: a probe reads only the field it is
    // given and the index the session keeps.
    let shared = Session::open(N32.to_vec()).expect("N32 opens");
    let points: Vec<(f64, f64)> = (0..200)
        .map(|k| {
            let k = f64::from(k);
            (-87.0 + (k * 7.3) % 174.0, (k * 13.7) % 360.0 - 180.0)
        })
        .collect();
    let probe_all = |session: &Session, field: usize| -> Vec<String> {
        points
            .iter()
            .map(|&(lat, lon)| format!("{:?}", session.probe(&fields[field], lat, lon)))
            .collect()
    };
    // Each grid alone, so no index of the other grid is ever kept.
    let alone = [probe_all(&n32, 0), probe_all(&o32, 1)];
    assert!(
        alone[0] != alone[1],
        "the two grids answer differently, or the test proves nothing"
    );

    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let probe_all = &probe_all;
                let shared = &shared;
                scope.spawn(move || {
                    (
                        t % 2,
                        (0..5).map(|_| probe_all(shared, t % 2)).collect::<Vec<_>>(),
                    )
                })
            })
            .collect();
        for thread in threads {
            let (field, rounds) = thread.join().expect("no thread panicked");
            for round in rounds {
                assert_eq!(round, alone[field], "grid {field} probed from a thread");
            }
        }
    });
}
