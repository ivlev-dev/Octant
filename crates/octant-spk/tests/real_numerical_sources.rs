//! Optional real-kernel checks for INPOP21a and EPM2021 v6 containers.
//!
//! These tests never download or ship external ephemerides. Convert a kernel
//! with `scripts/convert-numerical-sources.sh` and point the matching variable
//! at the resulting `.octant` file:
//!
//! * `OCTANT_INPOP_SPK` — converted INPOP21a (`inpop21a_m100_p100.octant` or
//!   `inpop21a_m1000_p1000.octant`; either span covers J2000 and 2025);
//! * `OCTANT_EPM_SPK` — converted EPM2021 (`epm2021.octant`).
//!
//! Without the variables the tests print a skip note and pass. The hard-coded
//! reference is the DE440s geocentric Moon state (`Target(301)`, `Center(399)`)
//! read from the official NAIF kernel; the tolerance is 10 m, while the
//! inter-model difference is about 1–3 m.
#![allow(clippy::excessive_precision)]

use std::path::Path;

use octant_data::{Container, Verify};
use octant_spk::{Center, Ephemeris, Target, Workspace};

const JD_2025_01_01: f64 = 2_460_676.5;
const ET_2025_01_01: f64 = (JD_2025_01_01 - 2_451_545.0) * 86_400.0;

// DE440s geocentric Moon, Target(301) - Center(399), TDB.
const DE440S_MOON_GEOCENTRIC_J2000_KM: [f64; 3] = [
    -2.916_083_846_334e5,
    -2.667_168_333_942e5,
    -7.610_248_709_990e4,
];
const DE440S_MOON_GEOCENTRIC_2025_KM: [f64; 3] = [
    1.520_523_585_442e5,
    -3.078_236_322_899e5,
    -1.668_798_863_339e5,
];

const LUNAR_POSITION_TOLERANCE_KM: f64 = 0.010; // 10 m

fn load(path: &Path) -> (usize, Ephemeris<'static>) {
    let bytes =
        std::fs::read(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let len = bytes.len();
    // Leak only in this test process so the returned ephemeris can borrow the
    // bytes without self-referential plumbing.
    let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    let container = Container::parse(leaked, Verify::Payload).expect("v6 container parse/verify");
    let ephemeris = Ephemeris::from_bytes(leaked).expect("v6 SPK ephemeris");
    assert_eq!(ephemeris.segment_count(), container.sections().count());
    assert!(ephemeris.payload_verified());
    (len, ephemeris)
}

fn assert_moon_state(
    ephemeris: &Ephemeris<'_>,
    et: f64,
    reference_geocentric_km: [f64; 3],
    label: &str,
) {
    let mut workspace = Workspace::new();
    let geocentric = ephemeris
        .state_km_et_with(Target(301), Center(399), et, &mut workspace)
        .unwrap_or_else(|error| panic!("{label}: geocentric Moon state: {error:?}"));
    let got = [
        geocentric.position.x,
        geocentric.position.y,
        geocentric.position.z,
    ];
    let worst = (0..3)
        .map(|axis| (got[axis] - reference_geocentric_km[axis]).abs())
        .fold(0.0_f64, f64::max);
    assert!(
        worst < LUNAR_POSITION_TOLERANCE_KM,
        "{label}: geocentric Moon differs from DE440s by {worst} km (> {LUNAR_POSITION_TOLERANCE_KM} km)"
    );
    assert!(geocentric.velocity.x.is_finite());
    assert!(geocentric.velocity.y.is_finite());
    assert!(geocentric.velocity.z.is_finite());

    // The containers store Moon relative to Earth (301<-399), not directly
    // relative to the Solar System barycentre or EMB. The resolver must build
    // those paths for both `state_km(301, 0)` and `state_km(301, 3)`.
    for (target, center, what) in [
        (Target(301), Center(0), "Moon/SSB"),
        (Target(301), Center(3), "Moon/EMB"),
    ] {
        let state = ephemeris
            .state_km_et_with(target, center, et, &mut workspace)
            .unwrap_or_else(|error| panic!("{label}: {what} state: {error:?}"));
        let radius = (state.position.x * state.position.x
            + state.position.y * state.position.y
            + state.position.z * state.position.z)
            .sqrt();
        assert!(
            radius.is_finite() && radius > 1.0e5,
            "{label}: {what} radius {radius}"
        );
        assert!(state.velocity.x.is_finite() && state.velocity.y.is_finite());
    }
}

fn assert_main_bodies(ephemeris: &Ephemeris<'_>, label: &str) {
    let mut workspace = Workspace::new();
    for et in [0.0, ET_2025_01_01] {
        for target in 1..=10_i32 {
            let state = ephemeris
                .state_km_et_with(Target(target), Center(0), et, &mut workspace)
                .unwrap_or_else(|error| panic!("{label}: body {target} at et={et}: {error:?}"));
            assert!(state.position.x.is_finite() && state.position.y.is_finite());
            assert!(state.velocity.x.is_finite() && state.velocity.y.is_finite());
        }
        // Optional TT-TDB conversion included by the helper script.
        if ephemeris
            .coverage(Target(1_000_000_001), Center(1_000_000_000))
            .is_some()
        {
            let state = ephemeris
                .state_km_et_with(
                    Target(1_000_000_001),
                    Center(1_000_000_000),
                    et,
                    &mut workspace,
                )
                .unwrap_or_else(|error| panic!("{label}: TT-TDB at et={et}: {error:?}"));
            assert!(state.position.x.is_finite());
            assert!(state.position.x.abs() < 1.0, "{label}: TT-TDB in seconds");
        }
    }
}

#[test]
fn optional_inpop21a_moon_matches_de440s() {
    let Some(path) = std::env::var_os("OCTANT_INPOP_SPK") else {
        eprintln!("skipping: set OCTANT_INPOP_SPK to a converted INPOP21a v6 container");
        return;
    };
    let (len, ephemeris) = load(Path::new(&path));
    // `coverage` reports directly stored banks; the Moon is stored as
    // 301<-399, and the 301<-0 / 301<-3 paths are resolved from the graph.
    let (start, end) = ephemeris
        .coverage(Target(301), Center(399))
        .expect("INPOP21a stores Moon relative to Earth");
    assert!(start <= 2_451_545.0 && end >= JD_2025_01_01);
    assert_main_bodies(&ephemeris, "INPOP21a");
    assert_moon_state(
        &ephemeris,
        0.0,
        DE440S_MOON_GEOCENTRIC_J2000_KM,
        "INPOP21a J2000",
    );
    assert_moon_state(
        &ephemeris,
        ET_2025_01_01,
        DE440S_MOON_GEOCENTRIC_2025_KM,
        "INPOP21a 2025",
    );
    eprintln!(
        "INPOP21a v6 container: {} bytes, {} sections, J2000+2025 Moon within {} m of DE440s",
        len,
        ephemeris.segment_count(),
        LUNAR_POSITION_TOLERANCE_KM * 1000.0
    );
}

#[test]
fn optional_epm2021_moon_matches_de440s() {
    let Some(path) = std::env::var_os("OCTANT_EPM_SPK") else {
        eprintln!("skipping: set OCTANT_EPM_SPK to a converted EPM2021 v6 container");
        return;
    };
    let (len, ephemeris) = load(Path::new(&path));
    // `coverage` reports directly stored banks; the Moon is stored as
    // 301<-399, and the 301<-0 / 301<-3 paths are resolved from the graph.
    let (start, end) = ephemeris
        .coverage(Target(301), Center(399))
        .expect("EPM2021 stores Moon relative to Earth");
    // EPM2021 spans JD 2374000.5..=2530000.5 (1787..2214).
    assert!(start <= 2_374_001.0 && end >= 2_529_999.0);
    assert_main_bodies(&ephemeris, "EPM2021");
    assert_moon_state(
        &ephemeris,
        0.0,
        DE440S_MOON_GEOCENTRIC_J2000_KM,
        "EPM2021 J2000",
    );
    assert_moon_state(
        &ephemeris,
        ET_2025_01_01,
        DE440S_MOON_GEOCENTRIC_2025_KM,
        "EPM2021 2025",
    );
    eprintln!(
        "EPM2021 v6 container: {} bytes, {} sections, J2000+2025 Moon within {} m of DE440s",
        len,
        ephemeris.segment_count(),
        LUNAR_POSITION_TOLERANCE_KM * 1000.0
    );
}
