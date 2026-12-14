//! Shared walking code for the cargo-fuzz targets.
//!
//! Every target funnels input through [`parse_and_walk`]; the property under
//! test is that no byte sequence makes the parser or its typed accessors panic,
//! read out of bounds or hang. Errors are fine, panics are not.

use octant_data::{Container, TermView, Verify};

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
        // A second, independent entry point into schema 3; a corrupt bank must
        // be rejected here too.
        let _ = section.term_bank();
    }
}

fn walk_terms(view: &TermView<'_>) {
    match view {
        TermView::Aos(bytes) => {
            let _ = bytes.len();
        }
        TermView::MultiArg(terms) => {
            let arg_count = usize::from(terms.arg_count());
            let coef_count = usize::from(terms.coefficient_count());
            let cal_count = usize::from(terms.calibration_count());
            for index in 0..=terms.len() {
                let _ = terms.amplitude(index);
                let _ = terms.phase(index);
                let _ = terms.calibration_bias(index);
                let _ = terms.period(index);
                for argument in 0..=arg_count {
                    let _ = terms.multiplier(index, argument);
                }
                for coef in 0..=coef_count {
                    let _ = terms.coefficient(index, coef);
                }
                for partial in 0..=cal_count {
                    let _ = terms.calibration_partial(index, partial);
                }
            }
        }
        TermView::Bank(bank) => {
            let arg_count = usize::from(bank.arg_count());
            let coef_count = usize::from(bank.coefficient_count());
            let cal_count = usize::from(bank.calibration_count());
            for plane in [
                bank.amplitudes(),
                bank.phases(),
                bank.linear_coefficients(),
                bank.coefficients(),
                bank.calibration_biases(),
                bank.calibration_partials(),
                bank.periods(),
            ]
            .into_iter()
            .flatten()
            {
                for index in 0..=plane.len() {
                    let _ = plane.get(index);
                }
                for value in plane {
                    let _ = value;
                }
            }
            for index in 0..=bank.len() {
                let _ = bank.amplitude(index);
                let _ = bank.phase(index);
                let _ = bank.linear_coefficient(index);
                let _ = bank.calibration_bias(index);
                let _ = bank.period(index);
                for argument in 0..=arg_count {
                    let _ = bank.multiplier(index, argument);
                }
                for coef in 0..=coef_count {
                    let _ = bank.coefficient(index, coef);
                }
                for partial in 0..=cal_count {
                    let _ = bank.calibration_partial(index, partial);
                }
            }
        }
        TermView::LinearPhase(bank) => {
            for plane in [
                bank.phase0_plane(),
                bank.phase1_plane(),
                bank.sine_plane(),
                bank.cosine_plane(),
            ] {
                for index in 0..=plane.len() {
                    let _ = plane.get(index);
                }
            }
            if let Some(plane) = bank.multiplier_plane() {
                for index in 0..=plane.len() {
                    let _ = plane.get(index);
                }
            }
            for index in 0..=bank.len() {
                let _ = bank.phase0(index);
                let _ = bank.phase1(index);
                let _ = bank.sine(index);
                let _ = bank.cosine(index);
                let _ = bank.term(index);
                for argument in 0..=17 {
                    let _ = bank.multiplier(index, argument);
                }
            }
        }
    }
}

/// Applies a compact edit script to a valid seed.
///
/// `data[0..2]` selects the truncation length; the remaining bytes are groups
/// of `(offset: u32, op: u8)` edits applied in order. This keeps the fuzzer on
/// structurally plausible inputs while still letting it corrupt any field,
/// including the bank offsets, section table and header counts.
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
