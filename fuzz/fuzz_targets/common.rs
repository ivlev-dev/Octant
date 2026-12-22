//! Shared walking code for the cargo-fuzz targets.
//!
//! Every target funnels input through [`parse_and_walk`]; the property under
//! test is that no byte sequence makes the v6 parser or its typed accessors
//! panic, read out of bounds or hang. Errors are fine, panics are not; v5 and
//! older bytes must be rejected by the single v6 parser, never partially
//! accepted.

use octant_data::{
    AuxBank, CatalogBank, Container, F64Array, I16Array, NUMERIC_BANK_VERSION, NumericBank,
    PckBank, SCHEMA6_BANK_VERSION, Schema6View, TermView, U16Array, Verify,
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
            // Independent entry points into both bank kinds; a corrupt bank
            // must be rejected here too.
            let _ = section.schema6_bank();
            let _ = section.numeric_bank();
            let _ = section.try_numeric_bank();
            let _ = section.star_catalog();
        }
    }
    let _ = container.star_catalog();
    // `fuzz_targets/common.rs` shares this file between bins.
    #[allow(unused)]
    {
        let bytes = container.bytes();
        let _ = bytes.len();
    }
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
            ] {
                for angle in [0, 1, 2, 3] {
                    let _ = segment.coefficients(record, angle).map(<[u8]>::len);
                    for k in [
                        0,
                        coefficients.saturating_sub(1),
                        coefficients,
                        coefficients.saturating_add(1),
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
    debug_assert_eq!(bank.revision(), NUMERIC_BANK_VERSION);
    let _ = bank.revision();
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
    let candidates = [0, count.saturating_sub(1), count, count.saturating_add(1)];
    for index in candidates {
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
