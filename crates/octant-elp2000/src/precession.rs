//! Precession from the mean ecliptic/equinox of date to J2000.
//!
//! ELP82B builds the date spherical coordinates `(lambda, beta, r)` and then
//! rotates them with the notice's `P/Q` matrix. The matrix is a rotation whose
//! two parameters `p(t)`, `q(t)` are quintic polynomials; the reference Fortran
//! evaluates
//!
//! ```text
//! pw = (p1 + p2 t + ... + p5 t^4) * t
//! qw = (q1 + q2 t + ... + q5 t^4) * t
//! ra = 2 sqrt(1 - pw^2 - qw^2)
//! M  = [1-2pw^2,   2pw qw,     2 pw ra    ]
//!      [2pw qw,     1-2qw^2,   -2 qw ra    ]
//!      [-2 pw ra,   2 qw ra,    1-2(pw^2+qw^2)]
//! ```
//!
//! For a state we also need `dM/dt`, derived analytically below from
//! `dpw/dt` and `dqw/dt`; `ra` is differentiated as `-(pw pw' + qw qw')/ra`.

/// Rotation matrix and its time derivative, both evaluated at one date.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Precession {
    /// Row-major rotation from the ecliptic/equinox of date to J2000.
    pub(crate) matrix: [[f64; 3]; 3],
    /// Derivative of [`Precession::matrix`] with respect to Julian centuries.
    pub(crate) rate: [[f64; 3]; 3],
}

// Notice coefficients, rad.
const P: [f64; 5] = [
    0.10180391e-4,
    0.47020439e-6,
    -0.5417367e-9,
    -0.2507948e-11,
    0.463486e-14,
];
const Q: [f64; 5] = [
    -0.113469002e-3,
    0.12372674e-6,
    0.1265417e-8,
    -0.1371808e-11,
    -0.320334e-14,
];

impl Precession {
    /// Evaluates the matrix and its derivative at `t` Julian centuries.
    #[must_use]
    pub(crate) fn new(t: f64) -> Self {
        // pw = P(t) * t and its derivative.
        let pw = (P[0] + t * (P[1] + t * (P[2] + t * (P[3] + t * P[4])))) * t;
        let pw_rate =
            P[0] + t * (2.0 * P[1] + t * (3.0 * P[2] + t * (4.0 * P[3] + t * 5.0 * P[4])));
        let qw = (Q[0] + t * (Q[1] + t * (Q[2] + t * (Q[3] + t * Q[4])))) * t;
        let qw_rate =
            Q[0] + t * (2.0 * Q[1] + t * (3.0 * Q[2] + t * (4.0 * Q[3] + t * 5.0 * Q[4])));

        let s = crate::sincos::sqrt(1.0 - pw * pw - qw * qw);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    fn det(m: &[[f64; 3]; 3]) -> f64 {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }

    #[test]
    fn matrix_is_orthogonal() {
        for t in [-4.0, -1.0, 0.0, 0.5, 3.0, 12.0] {
            let p = Precession::new(t);
            for i in 0..3 {
                for j in 0..3 {
                    let expect = if i == j { 1.0 } else { 0.0 };
                    assert!((dot(p.matrix[i], p.matrix[j]) - expect).abs() < 1e-14);
                }
            }
            assert!((det(&p.matrix) - 1.0).abs() < 1e-14);
        }
    }

    #[test]
    fn derivative_is_skew_symmetric_against_the_matrix() {
        // A rotation matrix satisfies dM/dt * M^T = -M * dM/dt^T, i.e. the
        // product is skew-symmetric. This checks the analytic derivative
        // without the cancellation of differencing entries close to 1.
        for t in [-3.0, -0.4, 0.0, 0.7, 2.5] {
            let p = Precession::new(t);
            let mut product = [[0.0; 3]; 3];
            for i in 0..3 {
                for j in 0..3 {
                    product[i][j] = (0..3).map(|k| p.rate[i][k] * p.matrix[j][k]).sum();
                }
            }
            for i in 0..3 {
                for j in 0..3 {
                    assert!(
                        (product[i][j] + product[j][i]).abs() < 1e-18,
                        "{t}: {i},{j}"
                    );
                }
            }
        }
    }

    #[test]
    fn rate_of_rotated_vector() {
        // d/dt (M(t) v(t)) = M v' + M' v, checked against a central difference
        // that also varies v(t).
        let t = -2.3;
        let v = [1.0, -2.0, 0.5];
        let v_rate = [0.1, 0.2, -0.3];
        let dt = 1e-4;
        let evaluate = |time: f64| -> [f64; 3] {
            let offset = time - t;
            let moved = [
                v[0] + v_rate[0] * offset,
                v[1] + v_rate[1] * offset,
                v[2] + v_rate[2] * offset,
            ];
            Precession::new(time).apply(moved)
        };
        let before = evaluate(t - dt);
        let after = evaluate(t + dt);
        let analytic = Precession::new(t).apply_rate(v, v_rate);
        for i in 0..3 {
            let numeric = (after[i] - before[i]) / (2.0 * dt);
            assert!(
                (numeric - analytic[i]).abs() < 1e-9,
                "component {i}: {numeric} vs {}",
                analytic[i]
            );
        }
    }
}
