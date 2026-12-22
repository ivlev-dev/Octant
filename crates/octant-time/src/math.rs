//! Deterministic `no_std` elementary mathematics.
//!
//! Only IEEE basic arithmetic, bit inspection and integer casts are used;
//! `libm`, `std` and `mul_add` are deliberately absent so results are
//! reproducible across platforms. Accuracy on working arguments is a few
//! ULP (well inside the ~10 ULP budget documented for the crate).
//!
//! The public facade is the doc-hidden `__math` module in `lib.rs`, used by
//! `octant-frames`.

use core::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

/// Cody–Waite chunks for `pi/2`, each with at most 21 significant bits so
/// that `q * chunk` is exact for integer quotients up to `2^32`.
const PIO2_CHUNKS: [f64; 5] = [
    1.570796012878418,
    3.139164164167596e-7,
    6.223371969669989e-14,
    2.0222659584103533e-21,
    2.903855540388854e-28,
];

/// Upper bound for the exact five-chunk Cody–Waite reduction: quotient
/// below `2^32`.
const EXACT_REDUCTION_LIMIT: f64 = 6.7e9;

/// Fixed-point fractional bits used by the Payne–Hanek reduction for large
/// arguments. The accumulator keeps `PH_MOD_BITS = PH_FRAC_BITS + 2` low
/// bits, enough for the quadrant modulo 4 plus the reduced phase.
const PH_FRAC_BITS: u32 = 124;
const PH_MOD_BITS: u32 = PH_FRAC_BITS + 2;

/// `(pi/2) * 2^-PH_FRAC_BITS`, generated with Python `decimal`/`math`.
const PH_SCALE: f64 = 7.385848833759203e-38;

/// Binary expansion of `2/pi`, from the first fractional bit (`b1`) to
/// `b1152`, packed most-significant-bit first in 18 `u64` words.
///
/// Generated from `pi` computed with Machin's formula in Python `decimal`
/// at 1600-digit precision (checked against a second 1800-digit run; the
/// first word `0xA2F9836E4E441529` matches the standard fdlibm/musl
/// `2/pi` table). Only bits up to `e_max + PH_FRAC_BITS = 971 + 124 = 1095`
/// are ever needed for finite `f64` arguments.
const TWO_OVER_PI_BITS: [u64; 18] = [
    0xA2F9_836E_4E44_1529,
    0xFC27_57D1_F534_DDC0,
    0xDB62_9599_3C43_9041,
    0xFE51_63AB_DEBB_C561,
    0xB724_6E3A_424D_D2E0,
    0x0649_2EEA_09D1_921C,
    0xFE1D_EB1C_B129_A73E,
    0xE882_35F5_2EBB_4484,
    0xE99C_7026_B45F_7E41,
    0x3991_D639_8353_39F4,
    0x9C84_5F8B_BDF9_283B,
    0x1FF8_97FF_DE05_980F,
    0xEF2F_118B_5A0A_6D1F,
    0x6D36_7ECF_27CB_09B7,
    0x4F46_3F66_9E5F_EA2D,
    0x7527_BAC7_EBE5_F17B,
    0x3D07_39F7_8A52_92EA,
    0x6BFB_5FB1_1F8D_5D08,
];

/// `sqrt(2) - 1 = tan(pi/8)`.
const TAN_PI_8: f64 = 0.41421356237309503;

/// Floors `x` toward negative infinity without platform math.
pub(crate) fn floor(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    let truncated = x as i64 as f64;
    if truncated > x {
        truncated - 1.0
    } else {
        truncated
    }
}

/// Rounds `x` to nearest, ties toward positive infinity.
pub(crate) fn round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if x >= 0.0 {
        floor(x + 0.5)
    } else {
        -floor(-x + 0.5)
    }
}

/// Square root (bit seed plus Newton iterations).
///
/// Returns `NaN` for negative inputs and preserves `0.0`, infinities and
/// NaN according to IEEE rules.
pub(crate) fn sqrt(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 || x.is_infinite() {
        return x;
    }
    // Scale subnormals into the normal range, then restore the exponent.
    const INV_TWO_POW_27: f64 = 7.450_580_596_923_828e-9;
    let (scaled, post_scale) = if x < f64::MIN_POSITIVE {
        (x * 18_014_398_509_481_984.0, INV_TWO_POW_27)
    } else {
        (x, 1.0)
    };
    let mut y = f64::from_bits((scaled.to_bits() >> 1) + (1023_u64 << 51));
    for _ in 0..6 {
        y = 0.5 * (y + scaled / y);
    }
    y * post_scale
}

/// Floating-point remainder with the sign of `x`, exact under IEEE-754.
///
/// Bit-for-bit equivalent to C `fmod` / musl `fmod.c`: the quotient is
/// never formed in floating point, so large exponents, subnormals and
/// huge `|x| / |y|` ratios reduce without cancellation. Returns `NaN` for
/// NaN operands, `x = ±Inf` or `y = 0`; returns `x` when `y = ±Inf`; and
/// preserves the sign of `x` (including signed zero) on exact division.
pub(crate) fn fmod(x: f64, y: f64) -> f64 {
    let ux = x.to_bits();
    let uy = y.to_bits();
    let ex = ((ux >> 52) & 0x7ff) as i32;
    let ey = ((uy >> 52) & 0x7ff) as i32;
    let sx = ux & (1_u64 << 63);
    let mut uxi = ux;

    // y == ±0, y is NaN, or x is ±Inf/NaN.
    if (uy << 1) == 0 || y.is_nan() || ex == 0x7ff {
        return f64::NAN;
    }
    // |x| <= |y|, including x == ±0 and y = ±Inf.
    if (uxi << 1) <= (uy << 1) {
        if (uxi << 1) == (uy << 1) {
            return f64::from_bits(sx);
        }
        return x;
    }

    let mut ex = ex;
    let mut ey = ey;
    // Normalize x: mantissa in [2^52, 2^53), exponent adjusted for subnormals.
    if ex == 0 {
        let mut probe = uxi << 12;
        while (probe >> 63) == 0 {
            ex -= 1;
            probe <<= 1;
        }
        let shift = (-ex + 1) as u32;
        if shift >= 64 {
            return x;
        }
        uxi <<= shift;
    } else {
        uxi &= (1_u64 << 52) - 1;
        uxi |= 1_u64 << 52;
    }
    // Normalize y.
    let mut uyi = uy;
    if ey == 0 {
        let mut probe = uyi << 12;
        while (probe >> 63) == 0 {
            ey -= 1;
            probe <<= 1;
        }
        let shift = (-ey + 1) as u32;
        if shift >= 64 {
            return f64::NAN;
        }
        uyi <<= shift;
    } else {
        uyi &= (1_u64 << 52) - 1;
        uyi |= 1_u64 << 52;
    }

    // Binary long division of significands, at most 2046 iterations.
    while ex > ey {
        let next = uxi.wrapping_sub(uyi);
        if (next >> 63) == 0 {
            if next == 0 {
                return f64::from_bits(sx);
            }
            uxi = next;
        }
        uxi <<= 1;
        ex -= 1;
    }
    let next = uxi.wrapping_sub(uyi);
    if (next >> 63) == 0 {
        if next == 0 {
            return f64::from_bits(sx);
        }
        uxi = next;
    }
    while (uxi >> 52) == 0 {
        uxi <<= 1;
        ex -= 1;
    }

    if ex > 0 {
        uxi -= 1_u64 << 52;
        uxi |= (ex as u64) << 52;
    } else {
        let shift = (-ex + 1) as u32;
        if shift >= 64 {
            return f64::from_bits(sx);
        }
        uxi >>= shift;
    }
    uxi |= sx;
    f64::from_bits(uxi)
}

/// Evaluates `sin` and `cos` together.
///
/// Arguments up to about `6.7e9` radians use an exact five-chunk Cody–Waite
/// reduction. Larger finite arguments use Payne–Hanek reduction against a
/// fixed 1152-bit expansion of `2/pi`, so every finite input yields finite
/// outputs. Non-finite inputs return `(NaN, NaN)` (fixed by tests).
pub(crate) fn sin_cos(x: f64) -> (f64, f64) {
    if !x.is_finite() {
        return (f64::NAN, f64::NAN);
    }
    if x == 0.0 {
        return (x, 1.0);
    }

    let ax = x.abs();
    let (r, q) = if ax > EXACT_REDUCTION_LIMIT {
        reduce_payne_hanek(ax)
    } else {
        reduce_cody_waite(ax)
    };
    let (s, c) = quadrant_sin_cos(r, q);
    if x.is_sign_negative() {
        (-s, c)
    } else {
        (s, c)
    }
}

/// Exact five-chunk Cody–Waite reduction to `r` in `[-pi/4, pi/4]`.
fn reduce_cody_waite(ax: f64) -> (f64, i64) {
    let qf = round(ax * core::f64::consts::FRAC_2_PI);
    let q = qf as i64;
    let mut r = ax;
    for chunk in PIO2_CHUNKS {
        r -= qf * chunk;
    }
    (r, q)
}

/// Returns fractional bit `index` (1-based) of `2/pi`.
fn two_over_pi_bit(index: i32) -> bool {
    if index <= 0 {
        return false;
    }
    let bit = (index - 1) as usize;
    let word = bit >> 6;
    let offset = bit & 63;
    match TWO_OVER_PI_BITS.get(word) {
        Some(value) => ((value >> (63 - offset)) & 1) != 0,
        None => false,
    }
}

/// Payne–Hanek reduction of a finite positive argument `ax > 6.7e9`.
///
/// Computes `ax * (2/pi)` modulo 4 using the fixed-point product `m * bits`
/// of `2/pi`, retains 124 fractional bits, and rounds to the nearest
/// quadrant. The quoted result `r` is in `[-pi/4, pi/4]` and `q` is the
/// quadrant modulo 4.
fn reduce_payne_hanek(ax: f64) -> (f64, i64) {
    let bits = ax.to_bits();
    let biased_exp = ((bits >> 52) & 0x7ff) as i32;
    let e = biased_exp - 1023 - 52;
    let m = (1_u64 << 52) | (bits & ((1_u64 << 52) - 1));

    let start = if e > 1 { e - 1 } else { 1 };
    let end = e + PH_FRAC_BITS as i32;
    let mask = (1_u128 << PH_MOD_BITS) - 1;
    let mut accumulator = 0_u128;
    let mut i = start;
    while i <= end {
        if two_over_pi_bit(i) {
            let shift = e - i + PH_FRAC_BITS as i32;
            if shift >= 0 && (shift as u32) < PH_MOD_BITS {
                // Masking the shifted term keeps the sum below 2^127.
                let term = ((m as u128) << (shift as u32)) & mask;
                accumulator = (accumulator + term) & mask;
            }
        }
        i += 1;
    }

    let frac_mask = (1_u128 << PH_FRAC_BITS) - 1;
    let integer_part = ((accumulator >> PH_FRAC_BITS) & 3) as i64;
    let frac = accumulator & frac_mask;
    let half = 1_u128 << (PH_FRAC_BITS - 1);
    if frac >= half {
        let signed = (frac as i128) - (1_i128 << PH_FRAC_BITS);
        let r = (signed as f64) * PH_SCALE;
        (r, (integer_part + 1) & 3)
    } else {
        let r = (frac as f64) * PH_SCALE;
        (r, integer_part)
    }
}

/// Applies the quadrant selection after reduction to `[-pi/4, pi/4]`.
fn quadrant_sin_cos(r: f64, q: i64) -> (f64, f64) {
    let (s, c) = sin_cos_kernel(r);
    match q & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

/// Polynomial kernel for reduced arguments in `[-pi/4, pi/4]`.
fn sin_cos_kernel(r: f64) -> (f64, f64) {
    let z = r * r;
    // fdlibm coefficients for `[-pi/4, pi/4]`.
    const S1: f64 = -0.166_666_666_666_666_32;
    const S2: f64 = 0.008_333_333_333_322_49;
    const S3: f64 = -0.000_198_412_698_298_579_5;
    const S4: f64 = 2.755_731_370_707_006_8e-6;
    const S5: f64 = -2.505_076_025_340_686_3e-8;
    const S6: f64 = 1.589_690_995_211_55e-10;
    const C1: f64 = 0.041_666_666_666_666_6;
    const C2: f64 = -0.001_388_888_888_887_411;
    const C3: f64 = 2.480_158_728_947_673e-5;
    const C4: f64 = -2.755_731_435_139_066_3e-7;
    const C5: f64 = 2.087_572_321_298_175e-9;
    const C6: f64 = -1.135_964_755_778_819_5e-11;

    let s_poly = S1 + z * (S2 + z * (S3 + z * (S4 + z * (S5 + z * S6))));
    let c_poly = C1 + z * (C2 + z * (C3 + z * (C4 + z * (C5 + z * C6))));
    let sin = r + (r * z) * s_poly;
    let cos = 1.0 - 0.5 * z + (z * z) * c_poly;
    (sin, cos)
}

/// Sine.
pub(crate) fn sin(x: f64) -> f64 {
    sin_cos(x).0
}

/// Cosine.
pub(crate) fn cos(x: f64) -> f64 {
    sin_cos(x).1
}

/// `atan(z)` for `0 <= z <= 1`.
fn atan_unit(z: f64) -> f64 {
    if z > TAN_PI_8 {
        FRAC_PI_4 + atan_small((z - 1.0) / (z + 1.0))
    } else {
        atan_small(z)
    }
}

/// `atan(x)` for `|x| <= tan(pi/8)`.
///
/// One half-angle step brings the argument below `0.2`; a 13-term Taylor
/// series in `u^2` then has a truncation error below `1e-19`.
fn atan_small(x: f64) -> f64 {
    let z = x * x;
    let u = x / (1.0 + sqrt(1.0 + z));
    let u2 = u * u;
    let mut acc = 1.0 / 51.0;
    let mut n = 25_u32;
    while n > 1 {
        n -= 2;
        let coeff = if (n / 2) & 1 == 0 {
            1.0 / n as f64
        } else {
            -1.0 / n as f64
        };
        acc = acc * u2 + coeff;
    }
    2.0 * u * acc
}

/// Two-argument arctangent `atan2(y, x)` in `(-pi, pi]`.
pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    if y.is_nan() || x.is_nan() {
        return f64::NAN;
    }
    let y_neg = y.is_sign_negative();
    let x_neg = x.is_sign_negative();

    if y == 0.0 {
        if x == 0.0 {
            if x_neg {
                return if y_neg { -PI } else { PI };
            }
            return y;
        }
        if x_neg {
            return if y_neg { -PI } else { PI };
        }
        return y;
    }
    if x == 0.0 {
        return if y_neg { -FRAC_PI_2 } else { FRAC_PI_2 };
    }
    if y.is_infinite() {
        if x.is_infinite() {
            let angle = if x_neg { 3.0 * FRAC_PI_4 } else { FRAC_PI_4 };
            return if y_neg { -angle } else { angle };
        }
        return if y_neg { -FRAC_PI_2 } else { FRAC_PI_2 };
    }
    if x.is_infinite() {
        if x_neg {
            return if y_neg { -PI } else { PI };
        }
        return if y_neg { -0.0 } else { 0.0 };
    }

    let ax = x.abs();
    let ay = y.abs();
    let angle = if ay > ax {
        FRAC_PI_2 - atan_unit(ax / ay)
    } else {
        atan_unit(ay / ax)
    };
    let result = if x_neg { PI - angle } else { angle };
    if y_neg { -result } else { result }
}

/// One-argument arctangent in `(-pi/2, pi/2)`.
pub(crate) fn atan(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 {
        return x;
    }
    if x.is_infinite() {
        return if x.is_sign_negative() {
            -FRAC_PI_2
        } else {
            FRAC_PI_2
        };
    }
    let ax = x.abs();
    let angle = if ax <= 1.0 {
        atan_unit(ax)
    } else {
        FRAC_PI_2 - atan_unit(1.0 / ax)
    };
    if x < 0.0 { -angle } else { angle }
}
