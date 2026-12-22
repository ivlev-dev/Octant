//! 3×3 rotation matrices.

use crate::math_bridge::sin_cos;

/// A 3×3 matrix acting on column vectors: `v' = M v`.
///
/// The storage is row-major: `rows()[i][j]` is the element in row `i` and
/// column `j`. Values are not validated; callers are responsible for finite
/// inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat3(pub(crate) [[f64; 3]; 3]);

impl Mat3 {
    /// The 3×3 identity matrix.
    pub const IDENTITY: Self = Self([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    /// Creates a matrix from row-major rows.
    #[must_use]
    pub const fn new(rows: [[f64; 3]; 3]) -> Self {
        Self(rows)
    }

    /// Returns the matrix as row-major rows.
    #[must_use]
    pub const fn rows(self) -> [[f64; 3]; 3] {
        self.0
    }

    /// Returns the element at `row` and `column`.
    ///
    /// # Panics
    ///
    /// Panics when `row` or `column` is greater than or equal to 3.
    #[must_use]
    pub fn get(self, row: usize, column: usize) -> f64 {
        self.0[row][column]
    }

    /// Rotation about the X axis: `[[1, 0, 0], [0, c, s], [0, -s, c]]`.
    #[must_use]
    pub fn rx(phi: f64) -> Self {
        let (s, c) = sin_cos(phi);
        Self([[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]])
    }

    /// Rotation about the Y axis: `[[c, 0, -s], [0, 1, 0], [s, 0, c]]`.
    #[must_use]
    pub fn ry(phi: f64) -> Self {
        let (s, c) = sin_cos(phi);
        Self([[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]])
    }

    /// Rotation about the Z axis: `[[c, s, 0], [-s, c, 0], [0, 0, 1]]`.
    #[must_use]
    pub fn rz(phi: f64) -> Self {
        let (s, c) = sin_cos(phi);
        Self([[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]])
    }

    /// Matrix product `self * rhs`.
    #[must_use]
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, rhs: Self) -> Self {
        let a = self.0;
        let b = rhs.0;
        Self([
            [
                a[0][0] * b[0][0] + a[0][1] * b[1][0] + a[0][2] * b[2][0],
                a[0][0] * b[0][1] + a[0][1] * b[1][1] + a[0][2] * b[2][1],
                a[0][0] * b[0][2] + a[0][1] * b[1][2] + a[0][2] * b[2][2],
            ],
            [
                a[1][0] * b[0][0] + a[1][1] * b[1][0] + a[1][2] * b[2][0],
                a[1][0] * b[0][1] + a[1][1] * b[1][1] + a[1][2] * b[2][1],
                a[1][0] * b[0][2] + a[1][1] * b[1][2] + a[1][2] * b[2][2],
            ],
            [
                a[2][0] * b[0][0] + a[2][1] * b[1][0] + a[2][2] * b[2][0],
                a[2][0] * b[0][1] + a[2][1] * b[1][1] + a[2][2] * b[2][1],
                a[2][0] * b[0][2] + a[2][1] * b[1][2] + a[2][2] * b[2][2],
            ],
        ])
    }

    /// Matrix-vector product `self * v`.
    #[must_use]
    pub fn mat_vec(self, v: [f64; 3]) -> [f64; 3] {
        let m = self.0;
        [
            m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
            m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
            m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
        ]
    }

    /// Returns the transpose `Mᵀ`.
    #[must_use]
    pub fn transpose(self) -> Self {
        let m = self.0;
        Self([
            [m[0][0], m[1][0], m[2][0]],
            [m[0][1], m[1][1], m[2][1]],
            [m[0][2], m[1][2], m[2][2]],
        ])
    }

    /// Returns the determinant of the matrix.
    #[must_use]
    pub fn det(self) -> f64 {
        let m = self.0;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }

    /// Checks `M Mᵀ = I` to within the absolute tolerance `tol`.
    ///
    /// The tolerance must be finite and strictly positive (`<= 0`, `NaN` and
    /// infinities are rejected and return `false`). A non-finite matrix
    /// element also makes the check return `false`.
    #[must_use]
    pub fn is_orthonormal(self, tol: f64) -> bool {
        if !tol.is_finite() || tol <= 0.0 {
            return false;
        }
        let m = self.0;
        for row in m {
            for value in row {
                if !value.is_finite() {
                    return false;
                }
            }
        }
        for (i, row_i) in m.iter().enumerate() {
            for (j, row_j) in m.iter().enumerate() {
                let dot = row_i[0] * row_j[0] + row_i[1] * row_j[1] + row_i[2] * row_j[2];
                let expected = if i == j { 1.0 } else { 0.0 };
                let error = (dot - expected).abs();
                if !error.is_finite() || error > tol {
                    return false;
                }
            }
        }
        true
    }

    /// Adds two matrices.
    pub(crate) fn add(self, rhs: Self) -> Self {
        let a = self.0;
        let b = rhs.0;
        Self([
            [a[0][0] + b[0][0], a[0][1] + b[0][1], a[0][2] + b[0][2]],
            [a[1][0] + b[1][0], a[1][1] + b[1][1], a[1][2] + b[1][2]],
            [a[2][0] + b[2][0], a[2][1] + b[2][1], a[2][2] + b[2][2]],
        ])
    }

    /// Negates every element.
    pub(crate) fn negate(self) -> Self {
        let a = self.0;
        Self([
            [-a[0][0], -a[0][1], -a[0][2]],
            [-a[1][0], -a[1][1], -a[1][2]],
            [-a[2][0], -a[2][1], -a[2][2]],
        ])
    }
}
