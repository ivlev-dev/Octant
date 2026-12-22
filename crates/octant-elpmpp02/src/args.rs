//! Fundamental arguments and their time derivatives for ELP/MPP02.

use crate::model::{ARG_COUNT, Model};

/// Precomputed fundamental arguments for one date.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Args {
    /// Degree-4 arguments in canonical order, radians.
    pub(crate) full: [f64; ARG_COUNT],
    /// First derivative of [`Args::full`] with respect to Julian centuries.
    pub(crate) rate: [f64; ARG_COUNT],
}

impl Args {
    /// Evaluates all arguments and their derivatives at `t` Julian centuries.
    #[must_use]
    pub(crate) fn new(t: f64, model: &Model) -> Self {
        let mut full = [0.0; ARG_COUNT];
        let mut rate = [0.0; ARG_COUNT];
        for (arg, poly) in model.argument_poly.iter().enumerate() {
            let [c0, c1, c2, c3, c4] = *poly;
            full[arg] = c0 + t * (c1 + t * (c2 + t * (c3 + t * c4)));
            rate[arg] = c1 + t * (2.0 * c2 + t * (3.0 * c3 + t * 4.0 * c4));
        }
        Self { full, rate }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DAYS_PER_JULIAN_CENTURY, Variant};

    #[test]
    fn derivative_matches_finite_difference() {
        let model = Model::new(Variant::Llr);
        let t = 0.37;
        let args = Args::new(t, &model);
        let dt = 1.0 / DAYS_PER_JULIAN_CENTURY;
        let before = Args::new(t - dt, &model);
        let after = Args::new(t + dt, &model);
        for arg in 0..ARG_COUNT {
            let numeric = (after.full[arg] - before.full[arg]) / (2.0 * dt);
            let analytic = args.rate[arg];
            let scale = analytic.abs().max(1.0);
            assert!(
                (numeric - analytic).abs() <= 1e-8 * scale,
                "arg {arg}: {numeric} vs {analytic}"
            );
        }
    }
}
