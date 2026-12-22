// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! The IAU 2006/2000 CIO locator `s` (`eraS06`).

use octant_time::{Epoch, Tt};

use crate::consts::DAS2R;
use crate::fund_args::{fad03, fae03, faf03, fal03, falp03, faom03, fapa03, fave03};
use crate::math_bridge::sin_cos;
use crate::tables::{S06_S0, S06_S1, S06_S2, S06_S3, S06_S4, S06_SP, S06Term};

/// Adds one `S06` series group in the ERFA summation order.
fn add_group(mut w: f64, terms: &[S06Term], fa: &[f64; 8]) -> f64 {
    for term in terms.iter().rev() {
        let mut a = 0.0;
        for (j, &coefficient) in term.nfa.iter().enumerate() {
            a += f64::from(coefficient) * fa[j];
        }
        let (s, c) = sin_cos(a);
        w += term.s * s + term.c * c;
    }
    w
}

/// CIO locator `s` in radians (`eraS06`).
///
/// `x` and `y` are the CIP coordinates in the GCRS in radians, and `tt` is
/// the TT epoch. The polynomial and term tables come from ERFA v2.0.1
/// `s06.c` (IERS 2003 fundamental arguments).
#[must_use]
pub fn s06(tt: Epoch<Tt>, x: f64, y: f64) -> f64 {
    let t = tt.julian_centuries();
    let fa = [
        fal03(t),
        falp03(t),
        faf03(t),
        fad03(t),
        faom03(t),
        fave03(t),
        fae03(t),
        fapa03(t),
    ];

    let w0 = add_group(S06_SP[0], &S06_S0, &fa);
    let w1 = add_group(S06_SP[1], &S06_S1, &fa);
    let w2 = add_group(S06_SP[2], &S06_S2, &fa);
    let w3 = add_group(S06_SP[3], &S06_S3, &fa);
    let w4 = add_group(S06_SP[4], &S06_S4, &fa);
    let w5 = S06_SP[5];

    (w0 + (w1 + (w2 + (w3 + (w4 + w5 * t) * t) * t) * t) * t) * DAS2R - x * y / 2.0
}
