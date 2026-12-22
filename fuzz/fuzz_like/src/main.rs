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
//! Exit code 0 means every v6 seed parsed with `Verify::Payload`, every v5
//! negative seed was rejected, every truncation produced `Ok` or a typed error,
//! and every mutation survived. A panic aborts the process with a non-zero
//! status. The run is reproducible: the RNG seed is derived from the file
//! content, not from the clock.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use octant_data::{
    AuxBank, CatalogBank, Container, F64Array, FORMAT_VERSION_V6, I16Array, NUMERIC_BANK_VERSION,
    NumericBank, PckBank, SCHEMA6_BANK_VERSION, Schema6View, TermView, U16Array, Verify,
};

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
    let mut negative_rejected = 0usize;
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
        let is_negative_seed = seed
            .path
            .components()
            .any(|component| component.as_os_str() == "negative");
        if is_prefix_seed {
            // Prefix seeds are intentionally truncated: they must be accepted
            // only when the truncation happens to land on a valid structure,
            // and must never panic.
            let _ = Container::parse(&seed.bytes, Verify::HeaderOnly);
        } else if is_negative_seed {
            match Container::parse(&seed.bytes, Verify::Payload) {
                Ok(_) => panic!(
                    "negative seed {} was accepted by the v6 parser",
                    seed.path.display()
                ),
                Err(_) => negative_rejected += 1,
            }
        } else {
            match Container::parse(&seed.bytes, Verify::Payload) {
                Ok(container) => {
                    assert_eq!(container.header().format_version, FORMAT_VERSION_V6);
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
        "ok: {} seeds, {} payload parses, {} v5 negatives rejected, {} prefixes ({} accepted, {} rejected)",
        seeds.len(),
        payload_parses,
        negative_rejected,
        prefix_ok + prefix_err,
        prefix_ok,
        prefix_err
    );
    println!(
        "ok: {} mutations ({} still structurally valid), {} random buffers ({} valid), {} iterations/seed",
        mutations, mutation_ok, random_inputs, random_ok, iterations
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
    let header = container.header();
    let _ = header.has_metadata();
    let _ = header.has_index();
    let _ = header.hashed_len();
    let _ = header.chunk_count();
    let _ = container.metadata();
    let _ = container.has_body(1);
    let _ = container.has_body(u16::MAX);
    let _ = container.index_bytes();
    for index in 0..=container.section_count() {
        if let Some(section) = container.section(index) {
            let _ = section.key();
            let _ = container.find_key(section.key());
            let _ = section.time_unit();
            let _ = section.time_unit_id();
            let _ = section.bank_mode();
            let _ = section.bank_mode_id();
            let _ = section.bank_kind();
            let _ = section.numeric_encoding();
            let _ = container.body_validity(section.body_id);
            let _ = container.sections_for_body(section.body_id).count();
            let _ = container.find(section.body_id, section.coordinate, section.alpha);
            let _ = container.find_series(
                section.body_id,
                section.coordinate,
                section.series_id,
                section.alpha,
            );
            let _ = container
                .sections_for_pair(section.target, section.center)
                .count();
            if let Ok(view) = section.terms_view() {
                walk_terms(&view);
            }
            let _ = section.schema6_bank();
            let _ = section.numeric_bank();
            let _ = section.try_numeric_bank();
            let _ = section.star_catalog();
        }
    }
    let _ = container.star_catalog();
    if let Some(index) = container.index() {
        let _ = index.pair_count();
        let _ = index.edge_count();
        let _ = index.is_empty();
        for pair in index.pairs() {
            let _ = index.find_pair(pair.target, pair.center);
            let _ = index.sections(pair).count();
        }
        for edge in index.edges() {
            let _ = index.pair(edge.pair_index as usize);
            let _ = index.edge(edge.pair_index as usize);
        }
        for probe in [0, index.pair_count(), index.pair_count().saturating_add(1)] {
            let _ = index.pair(probe);
        }
        for probe in [0, index.edge_count(), index.edge_count().saturating_add(1)] {
            let _ = index.edge(probe);
        }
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
            assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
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
        TermView::Numeric(bank) => walk_numeric_bank(bank),
        TermView::Catalog(bank) => walk_catalog_bank(bank),
        TermView::Aux(bank) => walk_aux_bank(bank),
        _ => {}
    }
}

fn walk_aux_bank(bank: &AuxBank<'_>) {
    let _ = bank.kind();
    let _ = bank.aux_kind();
    let _ = bank.schema();
    let _ = bank.flags();
    let _ = bank.row_count();
    let _ = bank.bank_len();
    let _ = bank.data().len();
    let _ = bank.aux_index().map(<[u8]>::len);
    let _ = bank.extension().map(<[u8]>::len);
    let _ = bank.raw_bytes().len();
    if let Ok(pck) = bank.pck_orientation() {
        walk_pck_bank(&pck);
    }
    if let Ok(stars) = bank.star_catalog() {
        walk_star_catalog(&stars);
    }
}

fn walk_star_catalog(bank: &octant_data::StarCatalogBank<'_>) {
    let _ = bank.len();
    let _ = bank.is_empty();
    let _ = bank.entry_count();
    let _ = bank.name_pool().len();
    let _ = bank.raw_bytes().len();
    let (min, max) = bank.epoch_bounds();
    let _ = min.jd_tdb();
    let _ = max.jd_tdb();
    let count = bank.len();
    for probe in [
        0,
        count / 2,
        count.saturating_sub(1),
        count,
        count.saturating_add(1),
        usize::MAX,
    ] {
        let _ = bank.source_id(probe);
        if let Some(record) = bank.get(probe) {
            let _ = record.index;
            let _ = record.source_id;
            let _ = record.ra_rad;
            let _ = record.dec_rad;
            let _ = record.pm_ra_cosdec_rad_per_year;
            let _ = record.pm_dec_rad_per_year;
            let _ = record.parallax_arcsec;
            let _ = record.radial_velocity_km_per_s;
            let _ = record.ref_epoch.day;
            let _ = record.ref_epoch.sec;
            let _ = record.flags;
            let _ = record.has_rv();
            let _ = record.has_name();
            let _ = record.catalog_kind();
            let _ = record.name.len();
        }
    }
    for record in bank.iter().take(8) {
        let _ = record.source_id;
        let _ = record.name.len();
    }
    for id in [0u64, 1, u64::from(u32::MAX), u64::MAX] {
        let _ = bank.find_index(id);
        if let Some(record) = bank.find_by_source_id(id) {
            let _ = record.index;
        }
    }
}

fn walk_pck_bank(bank: &PckBank<'_>) {
    let _ = bank.segment_count();
    let _ = bank.total_records();
    let _ = bank.coverage_et();
    let _ = bank.raw_bytes().len();
    let count = bank.segment_count();
    for probe in [
        0,
        count / 2,
        count.saturating_sub(1),
        count,
        count.saturating_add(1),
        usize::MAX,
    ] {
        if let Some(segment) = bank.segment(probe) {
            let _ = segment.body_id();
            let _ = segment.frame_class_id();
            let _ = segment.base_frame_id();
            let _ = segment.base_frame_scheme();
            let _ = segment.start_et();
            let _ = segment.end_et();
            let _ = segment.interval_et();
            let _ = segment.record_count();
            let _ = segment.degree();
            let _ = segment.records_bytes().len();
            let records = segment.record_count();
            let coefficients = usize::from(segment.degree()).saturating_add(1);
            for record in [
                0,
                records.saturating_sub(1),
                records,
                records.saturating_add(1),
                u32::MAX,
            ] {
                for angle in [0, 1, 2, 3, usize::MAX] {
                    let _ = segment.coefficients(record, angle).map(<[u8]>::len);
                    for k in [
                        0,
                        coefficients.saturating_sub(1),
                        coefficients,
                        coefficients.saturating_add(1),
                        usize::MAX,
                    ] {
                        let _ = segment.coefficient(record, angle, k);
                    }
                }
            }
        }
    }
    let _ = bank.segments().count();
}

fn walk_catalog_bank(bank: &CatalogBank<'_>) {
    let _ = bank.len();
    let _ = bank.is_empty();
    let _ = bank.entry_count();
    let _ = bank.key_count();
    let _ = bank.id_count();
    let _ = bank.has_elements();
    let _ = bank.flags();
    let _ = bank.elements_frame_scheme();
    let _ = bank.elements_time_scale();
    let _ = bank.elements_frame_id();
    let _ = bank.raw_bytes().len();
    let _ = bank.string_pool();
    let entry_probes = [
        0,
        bank.entry_count() / 2,
        bank.entry_count().saturating_sub(1),
        bank.entry_count(),
        bank.entry_count().saturating_add(1),
    ];
    for index in entry_probes {
        if let Some(entry) = bank.entry(index) {
            let _ = entry.index;
            let _ = entry.spk_id;
            let _ = entry.legacy_id;
            let _ = entry.orbit_class;
            let _ = entry.condition_code;
            let _ = entry.flags;
            let _ = entry.name;
            let _ = entry.elements;
        }
        let _ = bank.entry_by_index(index);
        let _ = bank.elements(index);
    }
    let key_probes = [
        0,
        bank.key_count() / 2,
        bank.key_count().saturating_sub(1),
        bank.key_count(),
        bank.key_count().saturating_add(1),
    ];
    for index in key_probes {
        if let Some(entry) = bank.raw_key_entry(index) {
            let _ = entry.key_off;
            let _ = entry.key_len;
            let _ = entry.key_kind;
            let _ = entry.priority;
            let _ = entry.body_index;
            let _ = entry.reserved;
            let _ = bank.key_str(&entry);
        }
        if let Some(raw) = bank.raw_key_bytes(index) {
            let _ = raw.len();
        }
        if let Some(key) = bank.key(index) {
            let _ = key.entry;
            let _ = key.key;
        }
    }
    let id_probes = [
        0,
        bank.id_count() / 2,
        bank.id_count().saturating_sub(1),
        bank.id_count(),
        bank.id_count().saturating_add(1),
    ];
    for index in id_probes {
        if let Some(id) = bank.raw_id_entry(index) {
            let _ = id.id;
            let _ = id.body_index;
            let _ = id.id_kind;
            let _ = id.priority;
            let _ = id.reserved;
        }
        let _ = bank.id(index);
    }
}

fn walk_numeric_bank(bank: &NumericBank<'_>) {
    assert_eq!(bank.revision(), NUMERIC_BANK_VERSION);
    let _ = bank.encoding();
    let _ = bank.flags();
    let _ = bank.has_flag(0);
    let _ = bank.target();
    let _ = bank.center();
    let _ = bank.priority();
    let _ = bank.record_count();
    let _ = bank.is_empty();
    let _ = bank.bank_len();
    let _ = bank.bank_bytes();
    let _ = bank.grid_init_sec();
    let _ = bank.grid_step_sec();
    let _ = bank.grid_inv_step_sec();
    let _ = bank.pos_coeffs();
    let _ = bank.vel_coeffs();
    let _ = bank.component_count();
    let _ = bank.degree_or_window();
    let _ = bank.record_stride();
    let _ = bank.descriptor_stride();
    let _ = bank.descriptor_offset();
    let _ = bank.time_tags_offset();
    let _ = bank.index_offset();
    let _ = bank.index_len();
    let _ = bank.aux_offset();
    let _ = bank.gm_km3_s2();
    let _ = bank.dscale();
    let _ = bank.tscale();
    for plane in [
        bank.time_tags(),
        bank.block_index(),
        bank.aux_params(),
        bank.elements(),
    ]
    .into_iter()
    .flatten()
    {
        walk_f64_plane(plane);
    }
    for seconds in [-1.0, 0.0, 1.0, f64::NAN, f64::INFINITY] {
        let _ = bank.uniform_record_index(seconds);
        let _ = bank.find_table_record(seconds);
    }
    let count = bank.record_count();
    for index in [0, count.saturating_sub(1), count, count.saturating_add(1)] {
        let _ = bank.record_epoch(index);
        if let Some(record) = bank.uniform_record(index) {
            let _ = record.position_coefficients();
            let _ = record.velocity_coefficients();
            let _ = record.has_stored_velocity();
            walk_f64_plane(record.position());
            if let Some(velocity) = record.velocity() {
                walk_f64_plane(velocity);
            }
        }
        if let Some(record) = bank.table_record(index) {
            let _ = record.midpoint_sec();
            let _ = record.radius_sec();
            let _ = record.start_seconds();
            let _ = record.end_seconds();
            let _ = record.position_coefficients();
            let _ = record.velocity_coefficients();
            let _ = record.has_stored_velocity();
            walk_f64_plane(record.position());
            if let Some(velocity) = record.velocity() {
                walk_f64_plane(velocity);
            }
        }
        if let Some(record) = bank.velocity_record(index) {
            walk_f64_plane(record);
        }
        if let Some(record) = bank.mda_record(index) {
            walk_f64_plane(record);
        }
    }
    if let Some(planes) = bank.state_planes() {
        let _ = planes.len();
        let _ = planes.is_empty();
        let _ = planes.component_count();
        let _ = planes.plane_size();
        for component in 0..=planes.component_count() {
            if let Some(plane) = planes.plane(component) {
                walk_f64_plane(plane);
            }
            let _ = planes.get(component, 0);
            let _ = planes.get(component, count);
        }
        for component in [
            0,
            planes.component_count(),
            planes.component_count().saturating_add(1),
        ] {
            let _ = planes.plane(component);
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
