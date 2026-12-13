//! End-to-end reference test against the official ELP2000-82B check values.
//!
//! The notice's Table H lists rectangular coordinates for the full series
//! (`TRUNK = 0`) at five epochs. They can only be reproduced when the raw data
//! are parsed in the documented argument order, the calibration partials use
//! the notice's Table G semantics, and the stored SoA arrays are read back
//! correctly. This test thus validates the whole converter, not just one
//! function.

use std::f64::consts::PI;
use std::path::Path;

use super::calibration;
use super::parse::parse_dataset;
use super::spec::{self, Group};

const DEG: f64 = PI / 180.0;
const RAD: f64 = 648_000.0 / PI;

struct Arguments {
    delaunay: [[f64; 5]; 4],
    zeta: [f64; 2],
    planetary: [[f64; 2]; 8],
    w1: [f64; 5],
}

fn arguments() -> Arguments {
    let mut w = [[0.0f64; 5]; 3];
    let mut eart = [0.0f64; 5];
    let mut peri = [0.0f64; 5];

    w[0][0] = (218.0 + 18.0 / 60.0 + 59.95571 / 3600.0) * DEG;
    w[1][0] = (83.0 + 21.0 / 60.0 + 11.67475 / 3600.0) * DEG;
    w[2][0] = (125.0 + 2.0 / 60.0 + 40.39816 / 3600.0) * DEG;
    eart[0] = (100.0 + 27.0 / 60.0 + 59.22059 / 3600.0) * DEG;
    peri[0] = (102.0 + 56.0 / 60.0 + 14.42753 / 3600.0) * DEG;

    w[0][1] = 1_732_559_343.736_04 / RAD;
    w[1][1] = 14_643_420.263_2 / RAD;
    w[2][1] = -6_967_919.362_2 / RAD;
    eart[1] = 129_597_742.275_8 / RAD;
    peri[1] = 1_161.228_3 / RAD;

    w[0][2] = -5.8883 / RAD;
    w[1][2] = -38.2776 / RAD;
    w[2][2] = 6.3622 / RAD;
    eart[2] = -0.0202 / RAD;
    peri[2] = 0.5327 / RAD;

    w[0][3] = 0.6604e-2 / RAD;
    w[1][3] = -0.45047e-1 / RAD;
    w[2][3] = 0.7625e-2 / RAD;
    eart[3] = 0.9e-5 / RAD;
    peri[3] = -0.138e-3 / RAD;

    w[0][4] = -0.3169e-4 / RAD;
    w[1][4] = 0.21301e-3 / RAD;
    w[2][4] = -0.3586e-4 / RAD;
    eart[4] = 0.15e-6 / RAD;
    peri[4] = 0.0;

    let mut delaunay = [[0.0f64; 5]; 4];
    for k in 0..5 {
        delaunay[0][k] = w[0][k] - eart[k];
        delaunay[1][k] = eart[k] - peri[k];
        delaunay[2][k] = w[0][k] - w[1][k];
        delaunay[3][k] = w[0][k] - w[2][k];
    }
    delaunay[0][0] += PI;

    let precession = 5029.0966 / RAD;
    let zeta = [w[0][0], w[0][1] + precession];

    let mut planetary = [[0.0f64; 2]; 8];
    planetary[0] = [
        (252.0 + 15.0 / 60.0 + 3.25986 / 3600.0) * DEG,
        538_101_628.688_98 / RAD,
    ];
    planetary[1] = [
        (181.0 + 58.0 / 60.0 + 47.28305 / 3600.0) * DEG,
        210_664_136.433_55 / RAD,
    ];
    planetary[2] = [eart[0], eart[1]];
    planetary[3] = [
        (355.0 + 25.0 / 60.0 + 59.78866 / 3600.0) * DEG,
        68_905_077.592_84 / RAD,
    ];
    planetary[4] = [
        (34.0 + 21.0 / 60.0 + 5.34212 / 3600.0) * DEG,
        10_925_660.428_61 / RAD,
    ];
    planetary[5] = [
        (50.0 + 4.0 / 60.0 + 38.89694 / 3600.0) * DEG,
        4_399_609.659_32 / RAD,
    ];
    planetary[6] = [
        (314.0 + 3.0 / 60.0 + 18.01841 / 3600.0) * DEG,
        1_542_481.193_93 / RAD,
    ];
    planetary[7] = [
        (304.0 + 20.0 / 60.0 + 55.19575 / 3600.0) * DEG,
        786_550.320_74 / RAD,
    ];

    Arguments {
        delaunay,
        zeta,
        planetary,
        w1: w[0],
    }
}

fn evaluate(dataset: &super::parse::Dataset, jd: f64) -> [f64; 3] {
    let args = arguments();
    let t1 = (jd - spec::JD_J2000) / 36_525.0;
    let t = [1.0, t1, t1 * t1, t1 * t1 * t1, t1 * t1 * t1 * t1];
    let mut r = [0.0f64; 3];

    for series in &dataset.series {
        let file = series.spec;
        let iv = usize::from((file.number - 1) % 3);
        let power = match file.t_power {
            0 => 1.0,
            1 => t[1],
            _ => t[2],
        };
        for term in &series.terms {
            let amplitude = if file.coef_count > 0 {
                let partials: [f64; 5] = term
                    .cal_partials
                    .as_slice()
                    .try_into()
                    .expect("five calibration partials");
                calibration::from_partials(term.amplitude, &partials)
            } else {
                term.amplitude
            };
            let angle = match file.group {
                Group::Main => {
                    let mut angle = 0.0;
                    for k in 0..5 {
                        for i in 0..4 {
                            angle += f64::from(term.multipliers[i]) * args.delaunay[i][k] * t[k];
                        }
                    }
                    if iv == 2 {
                        angle += PI / 2.0;
                    }
                    angle
                }
                Group::EarthFigure
                | Group::Tidal
                | Group::MoonFigure
                | Group::Relativity
                | Group::SolarEccentricity => {
                    let mut angle = term.phase;
                    for k in 0..2 {
                        angle += f64::from(term.multipliers[4]) * args.zeta[k] * t[k];
                        for i in 0..4 {
                            angle += f64::from(term.multipliers[i]) * args.delaunay[i][k] * t[k];
                        }
                    }
                    angle
                }
                Group::Planetary1 => {
                    let mut angle = term.phase;
                    for k in 0..2 {
                        angle += f64::from(term.multipliers[0]) * args.delaunay[0][k] * t[k];
                        angle += f64::from(term.multipliers[1]) * args.delaunay[2][k] * t[k];
                        angle += f64::from(term.multipliers[2]) * args.delaunay[3][k] * t[k];
                        for planet in 0..8 {
                            angle += f64::from(term.multipliers[3 + planet])
                                * args.planetary[planet][k]
                                * t[k];
                        }
                    }
                    angle
                }
                Group::Planetary2 => {
                    let mut angle = term.phase;
                    for k in 0..2 {
                        for i in 0..4 {
                            angle += f64::from(term.multipliers[i]) * args.delaunay[i][k] * t[k];
                        }
                        for planet in 0..7 {
                            angle += f64::from(term.multipliers[4 + planet])
                                * args.planetary[planet][k]
                                * t[k];
                        }
                    }
                    angle
                }
            };
            let scale = if file.group == Group::Main {
                1.0
            } else {
                power
            };
            r[iv] += amplitude * scale * angle.sin();
        }
    }

    r[0] = r[0] / RAD
        + args.w1[0]
        + args.w1[1] * t[1]
        + args.w1[2] * t[2]
        + args.w1[3] * t[3]
        + args.w1[4] * t[4];
    r[1] /= RAD;
    r[2] *= 384_747.980_644_895_4 / 384_747.980_674_316_5;

    let x1 = r[2] * r[1].cos();
    let x2 = x1 * r[0].sin();
    let x1 = x1 * r[0].cos();
    let x3 = r[2] * r[1].sin();

    let p1 = 0.10180391e-4;
    let p2 = 0.47020439e-6;
    let p3 = -0.5417367e-9;
    let p4 = -0.2507948e-11;
    let p5 = 0.463486e-14;
    let q1 = -0.113469002e-3;
    let q2 = 0.12372674e-6;
    let q3 = 0.1265417e-8;
    let q4 = -0.1371808e-11;
    let q5 = -0.320334e-14;
    let mut pw = (p1 + p2 * t[1] + p3 * t[2] + p4 * t[3] + p5 * t[4]) * t[1];
    let mut qw = (q1 + q2 * t[1] + q3 * t[2] + q4 * t[3] + q5 * t[4]) * t[1];
    let ra = 2.0 * (1.0 - pw * pw - qw * qw).sqrt();
    let pwqw = 2.0 * pw * qw;
    let pw2 = 1.0 - 2.0 * pw * pw;
    let qw2 = 1.0 - 2.0 * qw * qw;
    pw *= ra;
    qw *= ra;
    [
        pw2 * x1 + pwqw * x2 + pw * x3,
        pwqw * x1 + qw2 * x2 - qw * x3,
        -pw * x1 + qw * x2 + (pw2 + qw2 - 1.0) * x3,
    ]
}

#[test]
fn matches_the_official_check_values() {
    let raw = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/elp82b");
    if !raw.exists() {
        eprintln!(
            "skipping ELP2000-82B reference test: {} is not present",
            raw.display()
        );
        return;
    }
    let dataset = parse_dataset(&raw).expect("dataset parses");
    assert_eq!(dataset.term_count(), 37_872);

    let cases = [
        (
            2_469_000.5,
            [-361_602.985_36, 44_996.995_10, -30_696.653_16],
        ),
        (
            2_449_000.5,
            [-363_132.342_48, 35_863.653_78, -33_196.004_09],
        ),
        (
            2_429_000.5,
            [-371_577.581_61, 75_271.143_15, -32_227.946_18],
        ),
        (
            2_409_000.5,
            [-373_896.158_93, 127_406.791_29, -30_037.792_25],
        ),
        (
            2_389_000.5,
            [-346_331.773_61, 206_365.403_64, -28_502.117_32],
        ),
    ];
    for (jd, expected) in cases {
        let actual = evaluate(&dataset, jd);
        for (index, (got, want)) in actual.iter().zip(expected).enumerate() {
            assert!(
                (got - want).abs() < 1e-3,
                "JD {jd} component {index}: got {got}, want {want}"
            );
        }
    }
}
