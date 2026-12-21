//! Check values from Table 8 of `elpmpp02.pdf` and the evaluator used by
//! `xtask elpmpp02 check`.
//!
//! The table prints geocentric J2000 ecliptic rectangular coordinates in km and
//! km/day with five decimals for the five epochs of each variant. They are the
//! same values the official `ELPMPP02.for` test driver emits.

use crate::elpmpp02::model::{DAYS_PER_JULIAN_CENTURY, Variant};
use crate::elpmpp02::parse::{self, Dataset};

/// One control record: JD (TDB), position km, velocity km/day.
pub struct Control {
    /// Julian date.
    pub jd: f64,
    /// `x, y, z` in km.
    pub position: [f64; 3],
    /// `vx, vy, vz` in km/day.
    pub velocity: [f64; 3],
}

/// LLR control epochs (`icor = 0`).
pub const LLR: [Control; 5] = [
    Control {
        jd: 2_444_239.5,
        position: [43_890.282_40, 381_188.727_45, -31_633.381_65],
        velocity: [-87_516.197_48, 13_707.664_44, 2_754.221_24],
    },
    Control {
        jd: 2_446_239.5,
        position: [-313_664.596_45, 212_007.266_74, 33_744.751_20],
        velocity: [-47_315.912_81, -75_710.875_01, -1_475.628_69],
    },
    Control {
        jd: 2_448_239.5,
        position: [-273_220.060_67, -296_859.768_22, -34_604.357_00],
        velocity: [60_542.327_59, -58_162.316_74, 2_270.886_91],
    },
    Control {
        jd: 2_450_239.5,
        position: [171_613.142_80, -318_097.337_50, 31_293.548_24],
        velocity: [83_266.779_90, 42_585.830_28, -1_695.826_11],
    },
    Control {
        jd: 2_452_239.5,
        position: [396_530.006_35, 47_487.922_49, -36_085.309_03],
        velocity: [-12_664.286_94, 83_512.757_19, 1_507.367_56],
    },
];

/// DE405 control epochs (`icor = 1`).
pub const DE405: [Control; 5] = [
    Control {
        jd: 2_500_000.5,
        position: [274_034.591_03, 252_067.536_89, -18_998.755_19],
        velocity: [-62_463.613_38, 65_693.963_92, 6_595.328_90],
    },
    Control {
        jd: 2_300_000.5,
        position: [353_104.313_59, -195_254.118_08, 34_943.545_92],
        velocity: [39_543.136_78, 74_373.180_70, -700.653_51],
    },
    Control {
        jd: 2_100_000.5,
        position: [-19_851.276_74, -385_646.177_17, -27_597.661_34],
        velocity: [87_539.407_44, -7_599.684_84, -4_960.443_60],
    },
    Control {
        jd: 1_900_000.5,
        position: [-370_342.792_54, -37_574.255_33, -4_527.918_40],
        velocity: [12_255.287_46, -89_710.975_08, 7_649.442_85],
    },
    Control {
        jd: 1_700_000.5,
        position: [-164_673.047_20, 367_791.713_29, 31_603.980_27],
        velocity: [-75_884.688_15, -35_802.265_58, -4_239.598_95],
    },
];

/// Compares the parsed raw dataset against the Table 8 controls.
///
/// Returns `(worst position error km, worst velocity error km/day)`.
pub fn check_controls(dataset: &Dataset, variant: Variant) -> Result<(f64, f64), String> {
    let controls = match variant {
        Variant::Llr => &LLR[..],
        Variant::De405 => &DE405[..],
    };
    let mut worst_position = 0.0_f64;
    let mut worst_velocity = 0.0_f64;
    for control in controls {
        let t = (control.jd - 2_451_545.0) / DAYS_PER_JULIAN_CENTURY;
        let (position, velocity) = parse::evaluate(dataset, variant, t);
        for component in 0..3 {
            let dp = (position[component] - control.position[component]).abs();
            let dv = (velocity[component] - control.velocity[component]).abs();
            worst_position = worst_position.max(dp);
            worst_velocity = worst_velocity.max(dv);
        }
    }
    Ok((worst_position, worst_velocity))
}

/// Tolerance for the printed Table 8 controls (km and km/day).
pub const TOLERANCE_KM: f64 = 0.01;
/// Tolerance for the velocity columns.
pub const TOLERANCE_KM_PER_DAY: f64 = 0.01;

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_cache() -> Option<std::path::PathBuf> {
        if let Some(path) = std::env::var_os("OCTANT_ELPMPP02_RAW") {
            let path = std::path::PathBuf::from(path);
            return path.is_dir().then_some(path);
        }
        if let Some(home) = std::env::var_os("HOME") {
            let path = std::path::PathBuf::from(home).join(".cache/elpmpp02");
            return path.is_dir().then_some(path);
        }
        None
    }

    #[test]
    fn table8_controls_match_official_raw_files() {
        let Some(raw) = raw_cache() else {
            eprintln!("skipping: set OCTANT_ELPMPP02_RAW or populate ~/.cache/elpmpp02");
            return;
        };
        let dataset = parse::parse_dataset(&raw).expect("raw ELP/MPP02 files");
        for variant in Variant::ALL {
            let (worst_p, worst_v) = check_controls(&dataset, variant).expect("controls");
            println!(
                "{} Table 8 worst: {worst_p:.3e} km, {worst_v:.3e} km/day",
                variant.name()
            );
            assert!(worst_p <= TOLERANCE_KM, "{variant:?} position {worst_p}");
            assert!(
                worst_v <= TOLERANCE_KM_PER_DAY,
                "{variant:?} velocity {worst_v}"
            );
        }
    }
}
