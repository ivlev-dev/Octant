//! Deterministic cargo-fuzz work-alike for the `.octant` parser.
//!
//! This binary exists because `cargo-fuzz` is not installed in every
//! environment. It is not a replacement for coverage-guided fuzzing: it
//! explores fixed seed corpora with a reproducible mutation schedule and
//! asserts only one property, which is the important one:
//!
//! > no input makes `octant_data::Container` panic, read out of bounds or
//! > return a container whose validated accessors misbehave.
//!
//! Usage:
//!
//! ```text
//! cargo run --release --manifest-path fuzz/fuzz_like/Cargo.toml -- \
//!     fuzz/corpus [iterations-per-seed]
//! ```
//!
//! Exit code 0 means every seed parsed with `Verify::Payload`, every truncation
//! produced `Ok` or a typed error, and every mutation survived. A panic aborts
//! the process with a non-zero status. The run is reproducible: the RNG seed is
//! derived from the file content, not from the clock.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use octant_data::{Container, Schema6View, TermView, Verify};

/// A seed file and its bytes.
struct Seed {
    path: PathBuf,
    bytes: Vec<u8>,
}

fn main() {
    let mut arguments = env::args().skip(1);
    let corpus = arguments
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("fuzz/corpus"));
    let iterations = arguments
        .next()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(200);
    let mut seeds = Vec::new();
    collect(&corpus, &mut seeds);
    if seeds.is_empty() {
        eprintln!(
            "error: no seeds under {}; run fuzz/scripts/make-corpus.py",
            corpus.display()
        );
        std::process::exit(2);
    }
    seeds.sort_by(|left, right| left.path.cmp(&right.path));

    let mut payload_parses = 0usize;
    let mut prefix_ok = 0usize;
    let mut prefix_err = 0usize;
    let mut mutations = 0usize;
    let mut mutation_ok = 0usize;
    let mut random_inputs = 0usize;
    let mut random_ok = 0usize;

    for seed in &seeds {
        let is_prefix_seed = seed
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains("-prefix-"));
        if is_prefix_seed {
            // Prefix seeds are intentionally truncated: they must be accepted
            // only when the truncation happens to land on a valid structure,
            // and must never panic.
            let _ = Container::parse(&seed.bytes, Verify::HeaderOnly);
        } else {
            match Container::parse(&seed.bytes, Verify::Payload) {
                Ok(container) => {
                    payload_parses += 1;
                    walk_container(&container);
                }
                Err(error) => panic!(
                    "seed {} failed Verify::Payload: {error:?}",
                    seed.path.display()
                ),
            }
        }

        for length in prefix_lengths(seed.bytes.len()) {
            let bytes = &seed.bytes[..length];
            match Container::parse(bytes, Verify::HeaderOnly) {
                Ok(container) => {
                    prefix_ok += 1;
                    walk_container(&container);
                }
                Err(_) => prefix_err += 1,
            }
        }

        if is_prefix_seed {
            // Prefix seeds already exercise truncation; mutating them again
            // would only multiply the same work by the corpus size.
            continue;
        }

        let mut random = XorShift::new(
            seed.bytes
                .iter()
                .fold(0x9e37_79b9_7f4a_7c15_u64, |hash, byte| {
                    hash.rotate_left(5) ^ u64::from(*byte)
                }),
        );
        for _ in 0..iterations {
            let mut bytes = seed.bytes.clone();
            mutate(&mut bytes, &mut random);
            mutations += 1;
            if let Ok(container) = Container::parse(&bytes, Verify::HeaderOnly) {
                mutation_ok += 1;
                walk_container(&container);
            }
        }
    }

    let mut random = XorShift::new(0x0ddc_0ffe_e1e1_5eed);
    for _ in 0..iterations {
        let length = (random.next() as usize) % 4096;
        let mut bytes = vec![0u8; length];
        for byte in &mut bytes {
            *byte = random.next() as u8;
        }
        random_inputs += 1;
        if let Ok(container) = Container::parse(&bytes, Verify::HeaderOnly) {
            random_ok += 1;
            walk_container(&container);
        }
    }

    println!(
        "ok: {} seeds, {} payload parses, {} prefixes ({} accepted, {} rejected)",
        seeds.len(),
        payload_parses,
        prefix_ok + prefix_err,
        prefix_ok,
        prefix_err
    );
    println!(
        "ok: {} mutations ({} still structurally valid), {} random buffers ({} valid), {} iterations/seed",
        mutations,
        mutation_ok,
        random_inputs,
        random_ok,
        iterations
    );
}

fn collect(directory: &Path, seeds: &mut Vec<Seed>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, seeds);
        } else if path.is_file() {
            if let Ok(bytes) = fs::read(&path) {
                seeds.push(Seed { path, bytes });
            }
        }
    }
}

/// Truncation lengths worth testing: every byte up to 4 KiB (headers, section
/// records, first terms), then a fixed stride and every structural tail.
fn prefix_lengths(length: usize) -> Vec<usize> {
    let mut lengths: Vec<usize> = (0..=length.min(4096)).collect();
    let mut offset = 8192;
    while offset < length {
        lengths.push(offset);
        offset += 8192;
    }
    for tail in [length.saturating_sub(2), length.saturating_sub(1), length] {
        lengths.push(tail);
    }
    lengths.sort_unstable();
    lengths.dedup();
    lengths
}

fn mutate(bytes: &mut Vec<u8>, random: &mut XorShift) {
    let operations = 1 + (random.next() as usize) % 6;
    for _ in 0..operations {
        if bytes.is_empty() {
            return;
        }
        let index = (random.next() as usize) % bytes.len();
        match random.next() % 6 {
            0 => bytes[index] ^= 1 << (random.next() % 8),
            1 => bytes[index] = random.next() as u8,
            2 => {
                let length = 1 + (random.next() as usize) % 8;
                let start = index.min(bytes.len().saturating_sub(1));
                for delta in 0..length {
                    let at = start + delta;
                    if at >= bytes.len() {
                        break;
                    }
                    bytes[at] = 0;
                }
            }
            3 => {
                // Truncate at a structural or arbitrary point.
                let cut = (random.next() as usize) % (bytes.len() + 1);
                bytes.truncate(cut);
            }
            4 => {
                let source = (random.next() as usize) % bytes.len();
                let length = 1 + (random.next() as usize) % 16;
                for delta in 0..length {
                    let to = index + delta;
                    let from = source + delta;
                    if to >= bytes.len() || from >= bytes.len() {
                        break;
                    }
                    bytes[to] = bytes[from];
                }
            }
            _ => {
                let value = random.next() as u8;
                let length = 1 + (random.next() as usize) % 4;
                for delta in 0..length {
                    let at = index + delta;
                    if at >= bytes.len() {
                        break;
                    }
                    bytes[at] = value;
                }
            }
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
        // The typed term-bank accessor is a second entry point into the same
        // bank; a corrupted offset must fail here as well, not panic.
        let _ = section.term_bank();
    }
}

fn walk_terms(view: &TermView<'_>) {
    match view {
        TermView::Aos(bytes) => {
            let _ = bytes.len();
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
        TermView::SharedLinearPhase(bank) => {
            let indices = bank.index_plane();
            for index in 0..=indices.len() {
                let _ = indices.get(index);
            }
            for plane in [bank.sine_plane(), bank.cosine_plane()] {
                for index in 0..=plane.len() {
                    let _ = plane.get(index);
                }
            }
            for index in 0..=bank.len() {
                let _ = bank.sine(index);
                let _ = bank.cosine(index);
                let _ = bank.argument_index(index);
                let _ = bank.term(index);
            }
            for argument in 0..=bank.argument_count() {
                let _ = bank.argument(argument);
            }
        }
        TermView::Schema6(bank) => {
            let _ = bank.revision();
            let _ = bank.is_multi_arg();
            match bank.view() {
                Schema6View::Linear(view) => {
                    for plane in [
                        view.sine_plane(),
                        view.cosine_plane(),
                        view.phase0_plane(),
                        view.phase1_plane(),
                    ] {
                        for index in 0..=plane.len() {
                            let _ = plane.get(index);
                        }
                    }
                    for index in 0..=view.len() {
                        let _ = view.sine(index);
                        let _ = view.cosine(index);
                        let _ = view.argument(index);
                        let _ = view.term(index);
                    }
                    for argument in 0..=view.argument_count() {
                        let _ = view.shared_argument(argument);
                    }
                }
                Schema6View::MultiArg(view) => {
                    let arg_count = usize::from(view.arg_count());
                    let coef_count = usize::from(view.coefficient_count());
                    let cal_count = usize::from(view.calibration_count());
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
                        for index in 0..=plane.len() {
                            let _ = plane.get(index);
                        }
                    }
                    for index in 0..=view.len() {
                        let _ = view.amplitude(index);
                        let _ = view.phase(index);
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
            }
        }
    }
}

/// Small deterministic xorshift64* generator. No external dependency, no
/// clock, no OS entropy: the same seed always produces the same schedule.
struct XorShift {
    state: u64,
}

impl XorShift {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 1 } else { seed },
        }
    }

    fn next(&mut self) -> u64 {
        let mut value = self.state;
        value ^= value >> 12;
        value ^= value << 25;
        value ^= value >> 27;
        self.state = value;
        value.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}
