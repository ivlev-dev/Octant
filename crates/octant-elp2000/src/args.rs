//! Fundamental arguments and their time derivatives.
//!
//! The main problem keeps the full degree-4 polynomials (`arg_max_power = 4`);
//! the perturbations are stored as linear phases (`phi0 + phi1*t`) by the
//! converter, so evaluation only needs this one argument vector.
//!
//! The arguments are precomputed once per date, together with their
//! derivatives, so that the main-problem term loop never evaluates a
//! polynomial. Derivatives are taken with respect to Julian centuries; the
//! conversion to per-day rates happens once at the end of a state evaluation.

use crate::model::{ARG_COUNT, ARG_POLY};

/// Precomputed fundamental arguments for one date.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Args {
    /// Degree-4 arguments, radians.
    pub(crate) full: [f64; ARG_COUNT],
    /// First derivative of [`Args::full`] with respect to Julian centuries.
    pub(crate) full_rate: [f64; ARG_COUNT],
}

impl Args {
    /// Evaluates all arguments and their derivatives at `t` Julian centuries.
    #[must_use]
    pub(crate) fn new(t: f64) -> Self {
        let mut full = [0.0; ARG_COUNT];
        let mut full_rate = [0.0; ARG_COUNT];

        for (arg, poly) in ARG_POLY.iter().enumerate() {
            let [c0, c1, c2, c3, c4] = *poly;
            // Full polynomial, Horner form.
            full[arg] = c0 + t * (c1 + t * (c2 + t * (c3 + t * c4)));
            full_rate[arg] = c1 + t * (2.0 * c2 + t * (3.0 * c3 + t * 4.0 * c4));
        }

        Self { full, full_rate }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DAYS_PER_JULIAN_CENTURY;

    #[test]
    fn derivative_matches_finite_difference() {
        let t = 0.37;
        let args = Args::new(t);
        let dt = 1.0 / DAYS_PER_JULIAN_CENTURY; // one day in centuries
        let before = Args::new(t - dt);
        let after = Args::new(t + dt);
        for arg in 0..ARG_COUNT {
            let numeric = (after.full[arg] - before.full[arg]) / (2.0 * dt);
            let analytic = args.full_rate[arg];
            let scale = analytic.abs().max(1.0);
            assert!(
                (numeric - analytic).abs() <= 1e-8 * scale,
                "arg {arg}: {numeric} vs {analytic}"
            );
        }
    }
}
