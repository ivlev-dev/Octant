//! Precession from the mean ecliptic/equinox of date to J2000.
//!
//! ELP/MPP02 builds date-frame spherical coordinates and rotates them with the
//! same Laskar (1986) `P/Q` matrix as ELP2000-82B.

/// Rotation matrix and its time derivative, both evaluated at one date.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Precession {
    /// Row-major rotation from the ecliptic/equinox of date to J2000.
    pub(crate) matrix: [[f64; 3]; 3],
    /// Derivative of [`Precession::matrix`] with respect to Julian centuries.
    pub(crate) rate: [[f64; 3]; 3],
}

const P: [f64; 5] = [
    0.101_803_91e-4,
    0.470_204_39e-6,
    -0.541_736_7e-9,
    -0.250_794_8e-11,
    0.463_486e-14,
];
const Q: [f64; 5] = [
    -0.113_469_002e-3,
    0.123_726_74e-6,
    0.126_541_7e-8,
    -0.137_180_8e-11,
    -0.320_334e-14,
];

impl Precession {
    /// Evaluates the matrix and its derivative at `t` Julian centuries.
    #[must_use]
    pub(crate) fn new(t: f64) -> Self {
        let pw = (P[0] + t * (P[1] + t * (P[2] + t * (P[3] + t * P[4])))) * t;
        let pw_rate =
            P[0] + t * (2.0 * P[1] + t * (3.0 * P[2] + t * (4.0 * P[3] + t * 5.0 * P[4])));
        let qw = (Q[0] + t * (Q[1] + t * (Q[2] + t * (Q[3] + t * Q[4])))) * t;
        let qw_rate =
            Q[0] + t * (2.0 * Q[1] + t * (3.0 * Q[2] + t * (4.0 * Q[3] + t * 5.0 * Q[4])));

        let s = crate::math::sqrt(1.0 - pw * pw - qw * qw);
        let s_rate = -(pw * pw_rate + qw * qw_rate) / s;

        let pw2 = 1.0 - 2.0 * pw * pw;
        let qw2 = 1.0 - 2.0 * qw * qw;
        let pwqw = 2.0 * pw * qw;
        let pa = 2.0 * pw * s;
        let qa = 2.0 * qw * s;

        let pw2_rate = -4.0 * pw * pw_rate;
        let qw2_rate = -4.0 * qw * qw_rate;
        let pwqw_rate = 2.0 * (pw_rate * qw + pw * qw_rate);
        let pa_rate = 2.0 * (pw_rate * s + pw * s_rate);
        let qa_rate = 2.0 * (qw_rate * s + qw * s_rate);

        Self {
            matrix: [
                [pw2, pwqw, pa],
                [pwqw, qw2, -qa],
                [-pa, qa, pw2 + qw2 - 1.0],
            ],
            rate: [
                [pw2_rate, pwqw_rate, pa_rate],
                [pwqw_rate, qw2_rate, -qa_rate],
                [-pa_rate, qa_rate, pw2_rate + qw2_rate],
            ],
        }
    }

    /// Applies the rotation to a date-frame vector, returning J2000 coordinates.
    #[must_use]
    pub(crate) fn apply(&self, v: [f64; 3]) -> [f64; 3] {
        mat_vec(&self.matrix, v)
    }

    /// Applies `M v' + M' v`, the derivative of the rotated vector.
    #[must_use]
    pub(crate) fn apply_rate(&self, v: [f64; 3], v_rate: [f64; 3]) -> [f64; 3] {
        let a = mat_vec(&self.matrix, v_rate);
        let b = mat_vec(&self.rate, v);
        [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
    }
}

#[inline]
fn mat_vec(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}
