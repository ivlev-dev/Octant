//! Optional real-kernel check: a converted `de440s.bsp` compared with JPL
//! Horizons (DE441) geometric ICRF states.
//!
//! Set `OCTANT_JPL_DE440S` to a converted `de440s.octant` to run; otherwise the
//! test reports a skip and passes so CI does not need the 40 MB fetch-only file.
#![allow(clippy::excessive_precision, clippy::inconsistent_digit_grouping)]

use octant_core::{JulianDate, Tdb};
use octant_jpl::{Body, Ephemeris};

// JDTDB 2451545.0 (2000-01-01 12:00 TDB), JPL Horizons DE441, AU and AU/day.
// Giant planets and Pluto use the DE barycentre targets (5..9) that DE440s
// stores; Horizons planet-centre targets (599..999) differ by the satellite
// system barycentre offset (up to ~1750 km for Pluto/Charon).
const J2000: &[(Body, [f64; 6])] = &[
    (
        Body::Mercury,
        [
            -1.372307845370601e-1,
            -4.032410600231647e-1,
            -2.014122107696437e-1,
            2.137177412835578e-2,
            -4.933057878167397e-3,
            -4.850465937786223e-3,
        ],
    ),
    (
        Body::Venus,
        [
            -7.254394755069969e-1,
            -4.892158508295266e-2,
            2.371772970251091e-2,
            8.034959761149407e-4,
            -1.849859566635438e-2,
            -8.372768198033481e-3,
        ],
    ),
    (
        Body::Earth,
        [
            -1.842722784343177e-1,
            8.847811839446797e-1,
            3.838199903352893e-1,
            -1.720224660838933e-2,
            -2.904925902864380e-3,
            -1.259427912196141e-3,
        ],
    ),
    (
        Body::Moon,
        [
            -1.862215600840044e-1,
            8.829982920318067e-1,
            3.833112766286670e-1,
            -1.683057613107253e-2,
            -3.289623730033676e-3,
            -1.433458068914932e-3,
        ],
    ),
    (
        Body::Mars,
        [
            1.383578742584744e0,
            -1.246120752821222e-3,
            -3.788307594836782e-2,
            6.768779624069969e-4,
            1.380727932963956e-2,
            6.314867583262296e-3,
        ],
    ),
    (
        Body::Jupiter,
        [
            3.994039981964449e0,
            2.733931385640763e0,
            1.074589372071324e0,
            -4.562935066413099e-3,
            5.874703944687599e-3,
            2.629270155912163e-3,
        ],
    ),
    (
        Body::Saturn,
        [
            6.399271680371201e0,
            6.172010454270399e0,
            2.273847874952510e0,
            -4.286973413503631e-3,
            3.521586380679584e-3,
            1.638898659172438e-3,
        ],
    ),
    (
        Body::Uranus,
        [
            1.442471943522018e1,
            -1.250891359738825e1,
            -5.682612968041947e0,
            2.683484051759769e-3,
            2.455246117377838e-3,
            1.037376588101937e-3,
        ],
    ),
    (
        Body::Neptune,
        [
            1.680490978889128e1,
            -2.298274784412996e1,
            -9.825350562365720e0,
            2.584652719387356e-3,
            1.661667097024470e-3,
            6.157823432162039e-4,
        ],
    ),
    (
        Body::Pluto,
        [
            -9.882489409085188e0,
            -2.798151545754434e1,
            -5.754614330515408e0,
            3.034129306353885e-3,
            -1.134351464228281e-3,
            -1.268162224689881e-3,
        ],
    ),
    (
        Body::Sun,
        [
            -7.137179161607904e-3,
            -2.647338380839309e-3,
            -9.229087529177040e-4,
            5.378460339618783e-6,
            -6.758185291968559e-6,
            -3.032860013356533e-6,
        ],
    ),
    (
        Body::Emb,
        [
            -1.842959633455135e-1,
            8.847595207660238e-1,
            3.838138091664636e-1,
            -1.719773059488726e-2,
            -2.909600206280292e-3,
            -1.261542480302772e-3,
        ],
    ),
];

// JDTDB 2460676.5 (2025-01-01 00:00 TDB).
const Y2025: &[(Body, [f64; 6])] = &[
    (
        Body::Mercury,
        [
            -3.930336148500469e-1,
            -1.618293039446722e-1,
            -4.565186300870311e-2,
            5.031590985068973e-3,
            -2.171734134754302e-2,
            -1.212198504344544e-2,
        ],
    ),
    (
        Body::Venus,
        [
            4.476881591494200e-1,
            5.185819667939302e-1,
            2.049284850868830e-1,
            -1.579911349143828e-2,
            1.113451421915626e-2,
            6.010096341482151e-3,
        ],
    ),
    (
        Body::Earth,
        [
            -1.844140472974828e-1,
            8.826329404096721e-1,
            3.828081774095036e-1,
            -1.719757779305811e-2,
            -2.933328759720702e-3,
            -1.271875995993624e-3,
        ],
    ),
    (
        Body::Moon,
        [
            -1.833976400460970e-1,
            8.805752665270780e-1,
            3.816926542734197e-1,
            -1.665894263813620e-2,
            -2.705543930285286e-3,
            -1.148986880338014e-3,
        ],
    ),
    (
        Body::Mars,
        [
            -5.274164728925163e-1,
            1.376995857364710e0,
            6.459773197432460e-1,
            -1.270467411479119e-2,
            -3.162816692234347e-3,
            -1.107852840109519e-3,
        ],
    ),
    (
        Body::Jupiter,
        [
            1.050302937550673e0,
            4.574254388879927e0,
            1.935117235719913e0,
            -7.468790435345816e-3,
            1.699070101014232e-3,
            9.100999135533862e-4,
        ],
    ),
    (
        Body::Saturn,
        [
            9.455338401692412e0,
            -1.485996764888103e0,
            -1.021047639599337e0,
            7.162725619116729e-4,
            5.069754309656315e-3,
            2.063209438550825e-3,
        ],
    ),
    (
        Body::Uranus,
        [
            1.109790456270433e1,
            1.479531856069693e1,
            6.322980001525178e0,
            -3.266566866097509e-3,
            1.860846353239976e-3,
            8.611963633651441e-4,
        ],
    ),
    (
        Body::Neptune,
        [
            2.987419635116681e1,
            -3.177347651881753e-1,
            -8.738131016803807e-1,
            4.642568025709074e-5,
            2.922806825531424e-3,
            1.195165060562840e-3,
        ],
    ),
    (
        Body::Pluto,
        [
            1.822309610897269e1,
            -2.671703293467889e1,
            -1.382813433710009e1,
            2.767433185219602e-3,
            1.216751787947416e-3,
            -4.541078743429100e-4,
        ],
    ),
    (
        Body::Sun,
        [
            -5.730606324378153e-3,
            -4.576752799791064e-3,
            -1.788610722936142e-3,
            7.160788611314778e-6,
            -3.317173169573392e-6,
            -1.566453436145336e-6,
        ],
    ),
    (
        Body::Emb,
        [
            -1.844016973553943e-1,
            8.826079384695026e-1,
            3.827946231514932e-1,
            -1.719103306114967e-2,
            -2.930561040926557e-3,
            -1.270382821422522e-3,
        ],
    ),
];

fn run_case(ephemeris: &Ephemeris<'_>, jd: f64, reference: &[(Body, [f64; 6])]) {
    let time = JulianDate::<Tdb>::from_jd(jd).unwrap();
    let mut worst_position = 0.0_f64;
    let mut worst_velocity = 0.0_f64;
    for &(body, expected) in reference {
        let state = ephemeris.state(body, time).unwrap();
        let got = [
            state.position.x,
            state.position.y,
            state.position.z,
            state.velocity.x,
            state.velocity.y,
            state.velocity.z,
        ];
        let dp = (0..3)
            .map(|i| (got[i] - expected[i]).abs())
            .fold(0.0_f64, f64::max);
        let dv = (3..6)
            .map(|i| (got[i] - expected[i]).abs())
            .fold(0.0_f64, f64::max);
        eprintln!(
            "JD {jd} {:<8} dpos={:.3e} au ({:.3} m) dvel={:.3e} au/d ({:.3} mm/s)",
            body.name(),
            dp,
            dp * 149_597_870_700.0,
            dv,
            dv * 149_597_870_700.0 / 86_400.0 * 1000.0
        );
        worst_position = worst_position.max(dp);
        worst_velocity = worst_velocity.max(dv);
    }
    // DE440s and Horizons' DE441 share the same fit over this span; allow a
    // generous 1 km / 0.1 mm/s so the test checks the evaluator, not tiny DE
    // revision differences or the ~30 µs JD rounding.
    assert!(
        worst_position * 149_597_870_700.0 < 1000.0,
        "worst position {worst_position} au"
    );
    assert!(
        worst_velocity * 149_597_870_700.0 / 86_400.0 * 1000.0 < 0.1,
        "worst velocity {worst_velocity}"
    );
}

#[test]
fn real_de440s_matches_horizons() {
    let Some(path) = std::env::var_os("OCTANT_JPL_DE440S") else {
        eprintln!("skipping: set OCTANT_JPL_DE440S to a converted de440s.octant");
        return;
    };
    let bytes = std::fs::read(&path).expect("read OCTANT_JPL_DE440S");
    let ephemeris = Ephemeris::from_bytes(&bytes).expect("valid de440s container");
    run_case(&ephemeris, 2_451_545.0, J2000);
    run_case(&ephemeris, 2_460_676.5, Y2025);

    // Derived states: geocentric Moon is roughly 0.00257 au from Earth,
    // heliocentric Earth roughly 1 au from the Sun.
    let time = JulianDate::<Tdb>::J2000;
    let moon_geo = ephemeris.state_geo(Body::Moon, time).unwrap();
    let dist =
        (moon_geo.position.x.powi(2) + moon_geo.position.y.powi(2) + moon_geo.position.z.powi(2))
            .sqrt();
    assert!(
        (0.0024..0.0028).contains(&dist),
        "geocentric Moon distance {dist} au"
    );
    let earth_helio = ephemeris.state_helio(Body::Earth, time).unwrap();
    let dist = (earth_helio.position.x.powi(2)
        + earth_helio.position.y.powi(2)
        + earth_helio.position.z.powi(2))
    .sqrt();
    assert!(
        (0.98..1.02).contains(&dist),
        "heliocentric Earth distance {dist} au"
    );

    // Batch agrees with scalar evaluation.
    let dates = [time, JulianDate::from_jd(2_460_676.5).unwrap()];
    let mut batch = [octant_core::State::new(
        octant_core::Cartesian::new(0.0, 0.0, 0.0),
        octant_core::Cartesian::new(0.0, 0.0, 0.0),
    ); 2];
    ephemeris
        .state_batch(Body::Earth, &dates, &mut batch)
        .unwrap();
    for (slot, date) in batch.iter().zip(dates) {
        let scalar = ephemeris.state(Body::Earth, date).unwrap();
        assert!((slot.position.x - scalar.position.x).abs() < 1e-14);
        assert!((slot.velocity.x - scalar.velocity.x).abs() < 1e-14);
    }
}
