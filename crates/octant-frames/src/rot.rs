//! Rotation matrices with analytic time derivatives.

use crate::mat::Mat3;
use crate::math_bridge::sin_cos;

/// A rotation and its derivative with respect to TT days.
///
/// `matrix` maps a vector from the source frame to the target frame.
/// `rate` is `d(matrix)/d(TT day)` in the same coordinate units. All rates in
/// this crate are stored strictly per TT day; use
/// [`Rot3::apply_state_per_second`] for velocities in units per second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rot3 {
    /// Rotation matrix.
    pub matrix: Mat3,
    /// Derivative of `matrix` with respect to TT days.
    pub rate: Mat3,
}

impl Rot3 {
    /// The identity rotation with zero rate.
    pub const IDENTITY: Self = Self {
        matrix: Mat3::IDENTITY,
        rate: Mat3([[0.0; 3]; 3]),
    };

    /// Creates a rotation with zero rate.
    #[must_use]
    pub const fn from_matrix(matrix: Mat3) -> Self {
        Self {
            matrix,
            rate: Mat3([[0.0; 3]; 3]),
        }
    }

    /// Rotation about X by `phi`, with `phi_rate_per_day` in radians per TT day.
    #[must_use]
    pub fn rx(phi: f64, phi_rate_per_day: f64) -> Self {
        let (s, c) = sin_cos(phi);
        let d = phi_rate_per_day;
        Self {
            matrix: Mat3::new([[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]]),
            rate: Mat3::new([[0.0, 0.0, 0.0], [0.0, -s * d, c * d], [0.0, -c * d, -s * d]]),
        }
    }

    /// Rotation about Y by `phi`, with `phi_rate_per_day` in radians per TT day.
    #[must_use]
    pub fn ry(phi: f64, phi_rate_per_day: f64) -> Self {
        let (s, c) = sin_cos(phi);
        let d = phi_rate_per_day;
        Self {
            matrix: Mat3::new([[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]]),
            rate: Mat3::new([[-s * d, 0.0, -c * d], [0.0, 0.0, 0.0], [c * d, 0.0, -s * d]]),
        }
    }

    /// Rotation about Z by `phi`, with `phi_rate_per_day` in radians per TT day.
    #[must_use]
    pub fn rz(phi: f64, phi_rate_per_day: f64) -> Self {
        let (s, c) = sin_cos(phi);
        let d = phi_rate_per_day;
        Self {
            matrix: Mat3::new([[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]]),
            rate: Mat3::new([[-s * d, c * d, 0.0], [-c * d, -s * d, 0.0], [0.0, 0.0, 0.0]]),
        }
    }

    /// Composes two rotations: the result applies `self`, then `next`.
    ///
    /// `matrix = next.matrix * self.matrix` and
    /// `rate = next.rate * self.matrix + next.matrix * self.rate`.
    #[must_use]
    pub fn then(self, next: Self) -> Self {
        let matrix = next.matrix.mul(self.matrix);
        let rate = next.rate.mul(self.matrix).add(next.matrix.mul(self.rate));
        Self { matrix, rate }
    }

    /// Inverts the rotation.
    ///
    /// `matrix_inv = Mᵀ` and `rate_inv = -Mᵀ M' Mᵀ`.
    #[must_use]
    pub fn inverse(self) -> Self {
        let transpose = self.matrix.transpose();
        let rate = transpose.mul(self.rate).mul(transpose).negate();
        Self {
            matrix: transpose,
            rate,
        }
    }

    /// Rotates a position vector.
    #[must_use]
    pub fn apply_position(self, p: [f64; 3]) -> [f64; 3] {
        self.matrix.mat_vec(p)
    }

    /// Rotates a position and a velocity given in length units per day.
    ///
    /// Returns `(M p, M v + M' p)`.
    #[must_use]
    pub fn apply_state_per_day(self, p: [f64; 3], v_per_day: [f64; 3]) -> ([f64; 3], [f64; 3]) {
        let position = self.matrix.mat_vec(p);
        let mv = self.matrix.mat_vec(v_per_day);
        let mp = self.rate.mat_vec(p);
        let velocity = [mv[0] + mp[0], mv[1] + mp[1], mv[2] + mp[2]];
        (position, velocity)
    }

    /// Rotates a position and a velocity given in length units per second.
    ///
    /// The internal rate is per day, so the result is
    /// `(M p, M v + (M' p) / 86400)`.
    #[must_use]
    pub fn apply_state_per_second(
        self,
        p: [f64; 3],
        v_per_second: [f64; 3],
    ) -> ([f64; 3], [f64; 3]) {
        let position = self.matrix.mat_vec(p);
        let mv = self.matrix.mat_vec(v_per_second);
        let mp = self.rate.mat_vec(p);
        let velocity = [
            mv[0] + mp[0] / 86_400.0,
            mv[1] + mp[1] / 86_400.0,
            mv[2] + mp[2] / 86_400.0,
        ];
        (position, velocity)
    }
}
