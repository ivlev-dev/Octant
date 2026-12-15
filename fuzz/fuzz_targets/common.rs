//! Shared walking code for the cargo-fuzz targets.
//!
//! Every target funnels input through [`parse_and_walk`]; the property under
//! test is that no byte sequence makes the parser or its typed accessors panic,
//! read out of bounds or hang. Errors are fine, panics are not.

use octant_data::{
    Container, F64Array, I16Array, Schema6View, TermView, U16Array, Verify, SCHEMA6_BANK_VERSION,
};

/// Parses `data`, then exercises every public accessor reachable from a
/// successfully validated container. `Verify::HeaderOnly` is used because a
/// fuzzer cannot maintain the payload digest; the digest path is exercised
/// separately for small inputs.
pub fn parse_and_walk(data: &[u8]) {
    if let Ok(container) = Container::parse(data, Verify::HeaderOnly) {
        walk_container(&container);
    }

    // The SHA-256 path allocates and scans the whole payload. Run it only for
    // inputs small enough that hashing does not dominate the fuzzing budget.
    if data.len() <= 128 * 1024 {
        if let Ok(container) = Container::parse(data, Verify::Payload) {
            walk_container(&container);
        }
    }
}

fn walk_container(container: &Container<'_>) {
    let _ = container.metadata();
    let _ = container.has_body(1);
    let _ = container.has_body(u16::MAX);
    for section in container.sections() {
        let _ = section.key();
        let _ = section.time_unit();
        let _ = section.bank_mode();
        let _ = container.body_validity(section.body_id);
        let _ = container.find(section.body_id, section.coordinate, section.alpha);
        let _ = container.find_series(
            section.body_id,
            section.coordinate,
            section.series_id,
            section.alpha,
        );
        if let Ok(view) = section.terms_view() {
            walk_terms(&view);
        }
        // A second, independent entry point into schema 6; a corrupt bank must
        // be rejected here too.
        let _ = section.schema6_bank();
    }
}

fn walk_f64_plane(plane: F64Array<'_>) {
    let _ = plane.is_zero();
    let _ = plane.is_empty();
    let _ = plane.as_bytes();
    let _ = plane.as_slice();
    let len = plane.len();
    for index in [0, len, len.saturating_add(1)] {
        let _ = plane.get(index);
    }
    let _ = plane.iter().next();
}

fn walk_i16_plane(plane: I16Array<'_>) {
    let _ = plane.is_empty();
    let _ = plane.as_bytes();
    let _ = plane.as_slice();
    let len = plane.len();
    for index in [0, len, len.saturating_add(1)] {
        let _ = plane.get(index);
    }
    let _ = plane.iter().next();
}

fn walk_u16_plane(plane: U16Array<'_>) {
    let _ = plane.is_empty();
    let _ = plane.as_bytes();
    let _ = plane.as_slice();
    let len = plane.len();
    for index in [0, len, len.saturating_add(1)] {
        let _ = plane.get(index);
    }
    let _ = plane.iter().next();
}

fn walk_terms(view: &TermView<'_>) {
    match view {
        TermView::Schema6(bank) => {
            let _ = bank.revision();
            let _ = bank.len();
            let _ = bank.bank_len();
            let _ = bank.is_multi_arg();
            debug_assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
            match bank.view() {
                Schema6View::Linear(view) => {
                    let _ = view.has_shared_table();
                    let _ = view.has_per_term_phases();
                    let _ = view.has_sine_plane();
                    let _ = view.has_cosine_plane();
                    let _ = view.is_interleaved_sc();
                    let _ = view.table_offset();
                    let _ = view.argument_count();
                    if let Some(pair) = view.pair_plane() {
                        walk_f64_plane(pair);
                    }
                    if let Some(indices) = view.index_plane() {
                        walk_u16_plane(indices);
                    }
                    for plane in [
                        view.sine_plane(),
                        view.cosine_plane(),
                        view.phase0_plane(),
                        view.phase1_plane(),
                    ] {
                        let _ = plane.is_zero();
                        let _ = plane.as_bytes();
                        let _ = plane.as_slice();
                        let _ = plane.iter().next();
                        for index in 0..=plane.len() {
                            let _ = plane.get(index);
                        }
                    }
                    for index in 0..=view.len() {
                        let _ = view.sine(index);
                        let _ = view.cosine(index);
                        let _ = view.argument_index(index);
                        let _ = view.phase0(index);
                        let _ = view.phase1(index);
                        let _ = view.argument(index);
                        let _ = view.term(index);
                    }
                    for argument in 0..=view.argument_count() {
                        let _ = view.shared_argument(argument);
                    }
                }
                Schema6View::MultiArg(view) => {
                    let _ = view.has_period();
                    walk_i16_plane(view.multiplier_plane());
                    for plane in [
                        Some(view.amplitude_plane()),
                        Some(view.phase_plane()),
                        view.coefficient_plane(),
                        view.calibration_bias_plane(),
                        view.calibration_partial_plane(),
                        view.period_plane(),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        let _ = plane.is_zero();
                        let _ = plane.as_bytes();
                        let _ = plane.as_slice();
                        let _ = plane.iter().next();
                        for index in 0..=plane.len() {
                            let _ = plane.get(index);
                        }
                    }
                    let arg_count = usize::from(view.arg_count());
                    let coef_count = usize::from(view.coefficient_count());
                    let cal_count = usize::from(view.calibration_count());
                    let _ = view.multiplier_plane().as_slice();
                    for index in 0..=view.len() {
                        let _ = view.amplitude(index);
                        let _ = view.phase(index);
                        let _ = view.calibration_bias(index);
                        let _ = view.term(index);
                        let _ = view.period(index);
                        for argument in 0..=arg_count {
                            let _ = view.multiplier(index, argument);
                        }
                        for coef in 0..=coef_count {
                            let _ = view.coefficient(index, coef);
                        }
                        for partial in 0..=cal_count {
                            let _ = view.calibration_partial(index, partial);
                        }
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
}

/// Applies a compact edit script to a valid seed.
///
/// `data[0..2]` selects the truncation length; the remaining bytes are groups
/// of `(offset: u32, op: u8)` edits applied in order. This keeps the fuzzer on
/// structurally plausible inputs while still letting it corrupt any field,
/// including the bank offsets, section table and header counts.
#[allow(dead_code)] // each bin compiles `common` separately; `container` has no seed
pub fn edit_seed(seed: &[u8], data: &[u8]) -> Vec<u8> {
    let mut output = seed.to_vec();
    if data.is_empty() {
        return output;
    }

    let low = u16::from(data[0]);
    let high = data.get(1).copied().map_or(0, u16::from);
    let cut = usize::from(low | (high << 8)) % (output.len() + 1);
    output.truncate(cut);

    let mut index = 2;
    while index + 4 < data.len() && !output.is_empty() {
        let offset = u32::from_le_bytes([
            data[index],
            data[index + 1],
            data[index + 2],
            data[index + 3],
        ]) as usize
            % output.len();
        let operation = data[index + 4] % 4;
        index += 5;
        match operation {
            0 => output[offset] ^= 1 << (data[index % data.len()] % 8),
            1 => output[offset] = data[(index + 1) % data.len()],
            2 => {
                let length = 1 + usize::from(data[(index + 2) % data.len()] % 16);
                let end = (offset + length).min(output.len());
                output[offset..end].fill(0);
            }
            _ => {
                let source = (offset + 8) % output.len();
                let length = 1 + usize::from(data[(index + 3) % data.len()] % 32);
                for delta in 0..length {
                    let to = offset + delta;
                    let from = source + delta;
                    if to >= output.len() || from >= output.len() {
                        break;
                    }
                    output[to] = output[from];
                }
            }
        }
    }
    output
}
