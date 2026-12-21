//! Official Table 8 control values and variant agreement.

use octant_core::{JulianDate, Tdb};
use octant_elpmpp02::{Elpmpp02, Variant};

mod support;

struct Control {
    jd: f64,
    position: [f64; 3],
    velocity: [f64; 3],
}

const LLR: [Control; 5] = [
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
const DE405: [Control; 5] = [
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

fn check_variant(variant: Variant, controls: &[Control]) -> bool {
    let Some(path) = support::data_path(variant) else {
        support::skip_or_fail(format!("{} container is not present", variant.file_name()));
        return false;
    };
    let Ok(bytes) = std::fs::read(&path) else {
        support::skip_or_fail(format!("{} is not readable", path.display()));
        return false;
    };
    let dataset = Elpmpp02::from_bytes(&bytes).expect("valid container");
    let mut worst_p = 0.0_f64;
    let mut worst_v = 0.0_f64;
    for control in controls {
        let date = JulianDate::<Tdb>::from_jd(control.jd).expect("finite date");
        let state = dataset.state_cartesian(date).expect("in range");
        for i in 0..3 {
            worst_p = worst_p.max((state.position()[i] - control.position[i]).abs());
            worst_v = worst_v.max((state.velocity()[i] - control.velocity[i]).abs());
        }
    }
    println!(
        "{} Table 8 worst: {worst_p:.3e} km, {worst_v:.3e} km/day",
        variant.name()
    );
    assert!(worst_p < 1.0e-3, "position mismatch {worst_p:e} km");
    assert!(worst_v < 1.0e-3, "velocity mismatch {worst_v:e} km/day");
    true
}

#[test]
fn matches_table8_llr() {
    check_variant(Variant::Llr, &LLR);
}

#[test]
fn matches_table8_de405() {
    check_variant(Variant::De405, &DE405);
}

#[test]
fn variants_differ_by_several_arcseconds() {
    let Some(llr_path) = support::data_path(Variant::Llr) else {
        return;
    };
    let Some(de_path) = support::data_path(Variant::De405) else {
        return;
    };
    let (Ok(llr_bytes), Ok(de_bytes)) = (std::fs::read(llr_path), std::fs::read(de_path)) else {
        return;
    };
    let llr = Elpmpp02::from_bytes(&llr_bytes).expect("llr");
    let de = Elpmpp02::from_bytes(&de_bytes).expect("de405");
    let time = JulianDate::<Tdb>::J2000;
    let a = llr.state(time).expect("llr state");
    let b = de.state(time).expect("de state");
    let delta = (a.distance_km - b.distance_km).abs()
        + (a.longitude_arcsec - b.longitude_arcsec).abs()
        + (a.latitude_arcsec - b.latitude_arcsec).abs();
    assert!(
        delta > 1e-3,
        "variants unexpectedly agree at J2000: {delta}"
    );
}
