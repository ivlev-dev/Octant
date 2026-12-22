#![no_main]
//! Theory-level parser targets for the three evaluators.
//!
//! The generic `container` target stops at `octant_data::Container`; this one
//! continues through the theory caches that turn a validated container into a
//! usable dataset. A container can be structurally valid and still make
//! `Planetary::from_bytes`, `Elp82b::from_bytes` or `Dataset::from_bytes`
//! panic while decoding sections, tables or kernel bounds.
//!
//! The generated corpus contains the committed v6 VSOP87A/ELP82B containers,
//! a synthetic v6 shared-table planetary container with interleaved S/C pairs,
//! `u16` indices, zero planes and an `OCTIDX1` index, plus synthetic `OCTNUM5`
//! numerical seeds for every encoding (including SPK type 1/21 MDA layouts;
//! see `scripts/make-corpus.py`). Legacy v5 seeds live in the negative group.
//! LibFuzzer mutates those seeds, so every accepted mutation is walked here
//! without evaluating a date.

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(dataset) = octant_vsop87::vsop87::a::Dataset::from_bytes(data) {
        let _ = dataset.container();
        let _ = dataset.kernel_name();
        let _ = dataset.extrapolate();
    }

    if let Ok(dataset) = octant_elp2000::Elp82b::from_bytes(data) {
        let _ = dataset.container();
        let _ = dataset.validity();
        let _ = dataset.series_count();
        let _ = dataset.term_count();
        let _ = dataset.linear_terms();
        let _ = dataset.kernel_name();
        let _ = dataset.kernel_width();
        for series_id in 1..=36 {
            if let Some(series) = dataset.series(series_id) {
                let _ = series.len();
                let _ = series.coordinate();
                let _ = series.t_power();
                let _ = series.arg_max_power();
                let _ = series.arg_names();
            }
        }
    }

    if let Ok(dataset) = octant_elpmpp02::Elpmpp02::from_bytes(data) {
        let _ = dataset.container();
        let _ = dataset.variant();
        let _ = dataset.variant_name();
        let _ = dataset.validity();
        let _ = dataset.series_count();
        let _ = dataset.term_count();
        let _ = dataset.main_terms();
        let _ = dataset.perturbation_terms();
        let _ = dataset.kernel_name();
        let _ = dataset.kernel_width();
        let _ = dataset.extrapolate();
    }

    if let Ok(dataset) = octant_planetary::Planetary::from_bytes(data) {
        let _ = dataset.theory();
        let _ = dataset.time_unit();
        let _ = dataset.container();
        let _ = dataset.term_count();
        let _ = dataset.argument_count();
        let _ = dataset.kernel_name();
        let _ = dataset.kernel_width();
        for body in dataset.bodies() {
            let _ = dataset.validity(body);
            let _ = dataset.term_count_of(body);
        }
        let _ = dataset.extrapolate();
    }
});
