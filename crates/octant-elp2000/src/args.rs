//! Fundamental arguments and their time derivatives.
//!
//! ELP82B uses two argument truncations:
//!
//! * the main problem keeps the full degree-4 polynomials (`arg_max_power = 4`);
//! * every perturbation series keeps only the constant and linear terms
//!   (`arg_max_power = 1`) — the reference Fortran sums `k = 1..2` there.
//!
//! Both variants are precomputed once per date, together with their
//! derivatives, so that the term loop never evaluates a polynomial.
//!
//! Derivatives are taken with respect to Julian centuries; the conversion to
//! per-day rates happens once at the end of a state evaluation.

use crate::model::{ARG_COUNT, ARG_POLY};

/// Precomputed fundamental arguments for one date.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Args {
    /// Degree-4 arguments (main problem), radians.
    pub(crate) full: [f64; ARG_COUNT],
    /// First derivative of [`Args::full`] with respect to Julian centuries.
    pub(crate) full_rate: [f64; ARG_COUNT],
    /// Degree-1 arguments (all perturbation series), radians.
    pub(crate) lin: [f64; ARG_COUNT],
    /// First derivative of [`Args::lin`] (constant).
    pub(crate) lin_rate: [f64; ARG_COUNT],
}

impl Args {
    /// Evaluates all arguments and their derivatives at `t` Julian centuries.
    #[must_use]
    pub(crate) fn new(t: f64) -> Self {
        let mut full = [0.0; ARG_COUNT];
        let mut full_rate = [0.0; ARG_COUNT];
        let mut lin = [0.0; ARG_COUNT];
        let mut lin_rate = [0.0; ARG_COUNT];

        for (arg, poly) in ARG_POLY.iter().enumerate() {
            let [c0, c1, c2, c3, c4] = *poly;
            // Full polynomial, Horner form.
            full[arg] = c0 + t * (c1 + t * (c2 + t * (c3 + t * c4)));
            full_rate[arg] = c1 + t * (2.0 * c2 + t * (3.0 * c3 + t * 4.0 * c4));
            // Perturbation truncation: t^0 and t^1 only.
            lin[arg] = c0 + t * c1;
            lin_rate[arg] = c1;
        }

        Self {
            full,
            full_rate,
            lin,
            lin_rate,
        }
    }

    /// Selects the argument arrays implied by a section's `arg_max_power`.
    ///
    /// The container guarantees `arg_max_power <= 4`; anything above 1 uses the
    /// full degree-4 polynomials, matching the reference Fortran's `k = 1..5`.
    #[must_use]
    pub(crate) fn for_max_power(
        &self,
        arg_max_power: u8,
    ) -> (&[f64; ARG_COUNT], &[f64; ARG_COUNT]) {
        if arg_max_power <= 1 {
            (&self.lin, &self.lin_rate)
        } else {
            (&self.full, &self.full_rate)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DAYS_PER_JULIAN_CENTURY;

    #[test]
    fn full_and_linear_agree_on_planets() {
        let args = Args::new(1.7);
        for arg in 4..ARG_COUNT {
            assert_eq!(args.full[arg], args.lin[arg]);
            assert_eq!(args.full_rate[arg], args.lin_rate[arg]);
        }
    }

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
