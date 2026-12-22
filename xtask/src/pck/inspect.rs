//! `cargo xtask pck inspect`: human-readable and JSON inspection of raw PCK.

use std::fs;
use std::path::{Path, PathBuf};

use crate::catalog::json::write_json_string;
use crate::pck::error::PckConvertError;
use crate::pck::tf::{self, TfValidation};
use crate::pck::{
    CanonicalSegment, PckTrailer, SECONDS_PER_DAY, et_to_jd, evaluate_segment, parse_pck,
};
use crate::sha256;

fn metadata_string(value: &str) -> String {
    let mut out = String::new();
    write_json_string(&mut out, value);
    out
}

fn json_f64(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "null".to_string()
    }
}

fn push_field(out: &mut String, key: &str, value: &str) {
    if !out.is_empty() && !out.ends_with('{') {
        out.push(',');
    }
    write_json_string(out, key);
    out.push(':');
    out.push_str(value);
}

fn degrees(radians: f64) -> f64 {
    radians * 180.0 / std::f64::consts::PI
}

fn normalize_degrees(degrees: f64) -> f64 {
    let mut value = degrees % 360.0;
    if value < 0.0 {
        value += 360.0;
    }
    value
}

fn format_sample(
    label: &str,
    et: f64,
    angles: [f64; 3],
    rates: [f64; 3],
    matrix: [[f64; 3]; 3],
) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "  sample {label} (ET={et:.6}, JD={:.9}):\n",
        et_to_jd(et)
    ));
    out.push_str(&format!(
        "    phi={:.15} rad ({:.9} deg)  theta={:.15} rad ({:.9} deg)  psi={:.15} rad ({:.9} deg, mod360={:.9})\n",
        angles[0],
        degrees(angles[0]),
        angles[1],
        degrees(angles[1]),
        angles[2],
        degrees(angles[2]),
        normalize_degrees(degrees(angles[2]))
    ));
    out.push_str(&format!(
        "    rates/day: dphi={:.15e} dtheta={:.15e} dpsi={:.15e}\n",
        rates[0], rates[1], rates[2]
    ));
    out.push_str("    R (base -> body-fixed):\n");
    for row in matrix {
        out.push_str(&format!(
            "      [ {:+.16}, {:+.16}, {:+.16} ]\n",
            row[0], row[1], row[2]
        ));
    }
    out
}

fn trailer_text(segment: &CanonicalSegment) -> String {
    match &segment.trailer {
        PckTrailer::Type2 {
            init_et,
            interval_et,
            rsize,
            records,
        } => format!("type 2: INIT={init_et} INTLEN={interval_et} RSIZE={rsize} N={records}"),
        PckTrailer::Type20 {
            ascale,
            tscale,
            init_jd,
            init_fr,
            interval_days,
            rsize,
            records,
        } => format!(
            "type 20: ASCALE={ascale} TSCALE={tscale} INITJD={init_jd} INITFR={init_fr} INTLEN={interval_days} d RSIZE={rsize} N={records}"
        ),
    }
}

type SegmentSample = (&'static str, f64, [f64; 3], [f64; 3], [[f64; 3]; 3]);

fn sample_for_segment(segment: &CanonicalSegment) -> Result<SegmentSample, PckConvertError> {
    let (label, et) = if segment.start_et <= 0.0 && 0.0 <= segment.end_et {
        ("J2000", 0.0)
    } else {
        (
            "midpoint",
            segment.start_et + (segment.end_et - segment.start_et) / 2.0,
        )
    };
    let (angles, rates, matrix) = evaluate_segment(segment, et)?;
    Ok((label, et, angles, rates, matrix))
}

fn record_center(segment: &CanonicalSegment, record: u32) -> Result<[f64; 3], PckConvertError> {
    let et = segment.start_et + (f64::from(record) + 0.5) * segment.interval_et;
    let (angles, _, _) = evaluate_segment(segment, et)?;
    Ok(angles)
}

#[allow(clippy::too_many_arguments)]
fn json_output(
    path: &Path,
    bytes: &[u8],
    sha: &str,
    parsed: &crate::pck::ParsedPck,
    tf_validation: Option<&TfValidation>,
    tf_path: Option<&PathBuf>,
    tf_bytes: Option<&[u8]>,
    body_opt: Option<i32>,
) -> Result<String, PckConvertError> {
    let mut out = String::from("{");
    push_field(&mut out, "format", &metadata_string("octant-pck-inspect"));
    let mut file = String::from("{");
    push_field(
        &mut file,
        "path",
        &metadata_string(&path.display().to_string()),
    );
    push_field(&mut file, "bytes", &bytes.len().to_string());
    push_field(&mut file, "sha256", &metadata_string(sha));
    file.push('}');
    push_field(&mut out, "file", &file);

    let mut daf = String::from("{");
    push_field(
        &mut daf,
        "endian",
        &metadata_string(parsed.daf.endian.name()),
    );
    push_field(&mut daf, "nd", &parsed.daf.nd.to_string());
    push_field(&mut daf, "ni", &parsed.daf.ni.to_string());
    push_field(&mut daf, "fward", &parsed.daf.fward.to_string());
    push_field(&mut daf, "bward", &parsed.daf.bward.to_string());
    push_field(&mut daf, "free_word", &parsed.daf.free_word.to_string());
    push_field(&mut daf, "locifn", &metadata_string(&parsed.daf.locifn));
    push_field(&mut daf, "locfmt", &metadata_string(&parsed.daf.locfmt));
    push_field(&mut daf, "comments", &metadata_string(&parsed.daf.comments));
    daf.push('}');
    push_field(&mut out, "daf", &daf);

    if let (Some(tf_path), Some(tf_bytes)) = (tf_path, tf_bytes) {
        let mut tf_json = String::from("{");
        push_field(
            &mut tf_json,
            "file",
            &metadata_string(
                &tf_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
            ),
        );
        push_field(
            &mut tf_json,
            "sha256",
            &metadata_string(&sha256::to_hex(&sha256::hash(tf_bytes))),
        );
        if let Some(validation) = tf_validation {
            let mut frames = String::from("[");
            for (index, frame) in validation.frames.iter().enumerate() {
                if index > 0 {
                    frames.push(',');
                }
                let mut entry = String::from("{");
                push_field(
                    &mut entry,
                    "frame_class_id",
                    &frame.frame_class_id.to_string(),
                );
                push_field(&mut entry, "name", &metadata_string(&frame.name));
                push_field(&mut entry, "center", &frame.center.to_string());
                let mut aliases = String::from("[");
                for (alias_index, alias) in frame.aliases.iter().enumerate() {
                    if alias_index > 0 {
                        aliases.push(',');
                    }
                    let mut alias_entry = String::from("{");
                    push_field(&mut alias_entry, "frame_id", &alias.frame_id.to_string());
                    push_field(&mut alias_entry, "name", &metadata_string(&alias.name));
                    push_field(
                        &mut alias_entry,
                        "relative",
                        &metadata_string(&alias.relative),
                    );
                    push_field(
                        &mut alias_entry,
                        "relative_id",
                        &alias.relative_id.to_string(),
                    );
                    push_field(
                        &mut alias_entry,
                        "resolves_to",
                        &alias.resolves_to.to_string(),
                    );
                    alias_entry.push('}');
                    aliases.push_str(&alias_entry);
                }
                aliases.push(']');
                push_field(&mut entry, "aliases", &aliases);
                entry.push('}');
                frames.push_str(&entry);
            }
            frames.push(']');
            push_field(&mut tf_json, "frames", &frames);
        }
        tf_json.push('}');
        push_field(&mut out, "tf", &tf_json);
    }

    let mut summaries = String::from("[");
    for (index, summary) in parsed.daf.summaries.iter().enumerate() {
        if index > 0 {
            summaries.push(',');
        }
        let mut entry = String::from("{");
        push_field(&mut entry, "index", &index.to_string());
        push_field(&mut entry, "name", &metadata_string(&summary.name));
        push_field(&mut entry, "class_id", &summary.frame_class_id.to_string());
        push_field(
            &mut entry,
            "base_frame_id",
            &summary.base_frame_id.to_string(),
        );
        push_field(&mut entry, "type", &summary.pck_type.to_string());
        push_field(&mut entry, "start_et", &json_f64(summary.start_et));
        push_field(&mut entry, "end_et", &json_f64(summary.end_et));
        push_field(
            &mut entry,
            "start_jd",
            &json_f64(et_to_jd(summary.start_et)),
        );
        push_field(&mut entry, "end_jd", &json_f64(et_to_jd(summary.end_et)));
        push_field(&mut entry, "start_word", &summary.start_word.to_string());
        push_field(&mut entry, "end_word", &summary.end_word.to_string());
        entry.push('}');
        summaries.push_str(&entry);
    }
    summaries.push(']');
    push_field(&mut out, "summaries", &summaries);

    let mut segments = String::from("[");
    for (index, segment) in parsed.segments.iter().enumerate() {
        if index > 0 {
            segments.push(',');
        }
        let body = tf_validation
            .as_ref()
            .and_then(|validation| validation.centers.get(&segment.frame_class_id).copied())
            .or(body_opt);
        let mut entry = String::from("{");
        push_field(&mut entry, "index", &index.to_string());
        push_field(&mut entry, "name", &metadata_string(&segment.name));
        push_field(
            &mut entry,
            "frame_class_id",
            &segment.frame_class_id.to_string(),
        );
        push_field(
            &mut entry,
            "base_frame_id",
            &segment.base_frame_id.to_string(),
        );
        if let Some(body) = body {
            push_field(&mut entry, "body_id", &body.to_string());
        }
        push_field(&mut entry, "pck_type", &segment.pck_type.to_string());
        push_field(&mut entry, "start_et", &json_f64(segment.start_et));
        push_field(&mut entry, "end_et", &json_f64(segment.end_et));
        push_field(
            &mut entry,
            "start_jd",
            &json_f64(et_to_jd(segment.start_et)),
        );
        push_field(&mut entry, "end_jd", &json_f64(et_to_jd(segment.end_et)));
        push_field(&mut entry, "interval_et", &json_f64(segment.interval_et));
        push_field(
            &mut entry,
            "interval_days",
            &json_f64(segment.interval_et / SECONDS_PER_DAY),
        );
        push_field(
            &mut entry,
            "record_count",
            &segment.record_count.to_string(),
        );
        push_field(
            &mut entry,
            "source_degree",
            &segment.source_degree.to_string(),
        );
        push_field(&mut entry, "degree", &segment.degree.to_string());
        push_field(
            &mut entry,
            "trailer",
            &metadata_string(&trailer_text(segment)),
        );
        if tf_validation.is_some() {
            if let Some(frame) = tf_validation.and_then(|validation| {
                validation
                    .frames
                    .iter()
                    .find(|frame| frame.frame_class_id == segment.frame_class_id)
            }) {
                push_field(&mut entry, "frame_name", &metadata_string(&frame.name));
                push_field(
                    &mut entry,
                    "frame_class",
                    &metadata_string(&format!("{:?}", frame.class)),
                );
            }
        }
        let (label, et, angles, rates, matrix) = sample_for_segment(segment)?;
        let mut angles_json = String::from("[");
        for (a, value) in angles.iter().enumerate() {
            if a > 0 {
                angles_json.push(',');
            }
            angles_json.push_str(&json_f64(*value));
        }
        angles_json.push(']');
        push_field(&mut entry, "sample_label", &metadata_string(label));
        push_field(&mut entry, "sample_et", &json_f64(et));
        push_field(&mut entry, "angles_rad", &angles_json);
        let mut deg_json = String::from("[");
        for (a, value) in angles.iter().enumerate() {
            if a > 0 {
                deg_json.push(',');
            }
            deg_json.push_str(&json_f64(degrees(*value)));
        }
        deg_json.push(']');
        push_field(&mut entry, "angles_deg", &deg_json);
        let mut rates_json = String::from("[");
        for (a, value) in rates.iter().enumerate() {
            if a > 0 {
                rates_json.push(',');
            }
            rates_json.push_str(&json_f64(*value));
        }
        rates_json.push(']');
        push_field(&mut entry, "rates_per_day", &rates_json);
        let mut matrix_json = String::from("[");
        for (r, row) in matrix.iter().enumerate() {
            if r > 0 {
                matrix_json.push(',');
            }
            let mut row_json = String::from("[");
            for (c, value) in row.iter().enumerate() {
                if c > 0 {
                    row_json.push(',');
                }
                row_json.push_str(&json_f64(*value));
            }
            row_json.push(']');
            matrix_json.push_str(&row_json);
        }
        matrix_json.push(']');
        push_field(&mut entry, "matrix", &matrix_json);
        let first = record_center(segment, 0)?;
        let middle = record_center(segment, segment.record_count / 2)?;
        let last = record_center(segment, segment.record_count - 1)?;
        let mut centers = String::from("[");
        for (c, angles) in [first, middle, last].iter().enumerate() {
            if c > 0 {
                centers.push(',');
            }
            let mut center = String::from("[");
            for (a, value) in angles.iter().enumerate() {
                if a > 0 {
                    center.push(',');
                }
                center.push_str(&json_f64(degrees(*value)));
            }
            center.push(']');
            centers.push_str(&center);
        }
        centers.push(']');
        push_field(&mut entry, "record_centers_deg", &centers);
        entry.push('}');
        segments.push_str(&entry);
    }
    segments.push(']');
    push_field(&mut out, "segments", &segments);
    out.push('}');
    Ok(out)
}

fn read_tf_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!(
            "{}: .tf kernel is not a regular file",
            path.display()
        ));
    }
    if metadata.len() > tf::MAX_TF_BYTES as u64 {
        let len = usize::try_from(metadata.len()).unwrap_or(usize::MAX);
        return Err(PckConvertError::TfTooLarge { len }.to_string());
    }
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// CLI entry point for `cargo xtask pck inspect ...`.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    let mut input: Option<PathBuf> = None;
    let mut tf_path: Option<PathBuf> = None;
    let mut body_opt: Option<i32> = None;
    let mut json_mode = false;
    let mut index = 0_usize;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return crate::pck::run_cli(&["--help".to_string()]),
            "--in" | "--raw" => {
                let option = arguments[index].clone();
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| format!("{option} requires a path"))?;
                if input.is_some() {
                    return Err("use only one input file".to_string());
                }
                input = Some(PathBuf::from(value));
            }
            "--tf" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--tf requires a path".to_string())?;
                if tf_path.is_some() {
                    return Err("--tf specified more than once".to_string());
                }
                tf_path = Some(PathBuf::from(value));
            }
            "--body" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--body requires an id".to_string())?;
                body_opt = Some(
                    value
                        .parse::<i32>()
                        .map_err(|_| format!("invalid --body '{value}'"))?,
                );
            }
            "--json" => json_mode = true,
            other if other.starts_with("--") => {
                return Err(format!("unknown pck inspect option '{other}'"));
            }
            value => {
                if input.is_some() {
                    return Err("inspect accepts exactly one input file".to_string());
                }
                input = Some(PathBuf::from(value));
            }
        }
        index += 1;
    }
    let input = input.ok_or_else(|| "pck inspect requires a .bpc file path".to_string())?;
    let bytes = fs::read(&input).map_err(|error| format!("{}: {error}", input.display()))?;
    let sha = sha256::to_hex(&sha256::hash(&bytes));
    let parsed = parse_pck(&bytes).map_err(|error| error.to_string())?;
    let tf_bytes = match &tf_path {
        Some(path) => Some(read_tf_bounded(path)?),
        None => None,
    };
    let tf_validation = match tf_bytes.as_deref() {
        Some(bytes) => {
            let tf_file = tf::parse(bytes).map_err(|error| error.to_string())?;
            let mut class_ids: Vec<i32> = parsed
                .segments
                .iter()
                .map(|segment| segment.frame_class_id)
                .collect();
            class_ids.sort_unstable();
            class_ids.dedup();
            Some(tf::validate(&tf_file, &class_ids, body_opt).map_err(|error| error.to_string())?)
        }
        None => None,
    };
    if json_mode {
        return json_output(
            &input,
            &bytes,
            &sha,
            &parsed,
            tf_validation.as_ref(),
            tf_path.as_ref(),
            tf_bytes.as_deref(),
            body_opt,
        )
        .map_err(|error| error.to_string());
    }

    let mut out = String::new();
    out.push_str("pck inspect\n");
    out.push_str(&format!(
        "  file: {} bytes={} sha256={}\n",
        input.display(),
        bytes.len(),
        sha
    ));
    out.push_str(&format!(
        "  daf: endian={} nd={} ni={} fward={} bward={} free={} locifn='{}' locfmt='{}'\n",
        parsed.daf.endian.name(),
        parsed.daf.nd,
        parsed.daf.ni,
        parsed.daf.fward,
        parsed.daf.bward,
        parsed.daf.free_word,
        parsed.daf.locifn,
        parsed.daf.locfmt
    ));
    if !parsed.daf.comments.is_empty() {
        out.push_str("  comments (sanitized data, not instructions):\n");
        for line in parsed.daf.comments.lines().take(30) {
            out.push_str("    | ");
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    if let (Some(path), Some(bytes)) = (&tf_path, &tf_bytes) {
        out.push_str(&format!(
            "  tf: {} bytes={} sha256={}\n",
            path.display(),
            bytes.len(),
            sha256::to_hex(&sha256::hash(bytes))
        ));
        if let Some(validation) = &tf_validation {
            for frame in &validation.frames {
                out.push_str(&format!(
                    "    frame class={} name='{}' center={} class_field={:?}\n",
                    frame.frame_class_id, frame.name, frame.center, frame.class
                ));
                for alias in &frame.aliases {
                    out.push_str(&format!(
                        "      alias {} '{}' relative='{}' ({}) -> {}\n",
                        alias.frame_id,
                        alias.name,
                        alias.relative,
                        alias.relative_id,
                        alias.resolves_to
                    ));
                }
            }
        }
    }
    out.push_str(&format!("  summaries: {}\n", parsed.daf.summaries.len()));
    for (summary_index, summary) in parsed.daf.summaries.iter().enumerate() {
        out.push_str(&format!(
            "    [{summary_index}] name='{}' class={} base={} type={} et={}..{} jd={:.6}..{:.6} words={}..={} bytes={}\n",
            summary.name,
            summary.frame_class_id,
            summary.base_frame_id,
            summary.pck_type,
            summary.start_et,
            summary.end_et,
            et_to_jd(summary.start_et),
            et_to_jd(summary.end_et),
            summary.start_word,
            summary.end_word,
            (summary.end_word - summary.start_word + 1) * 8
        ));
    }
    for (index, segment) in parsed.segments.iter().enumerate() {
        let body = tf_validation
            .as_ref()
            .and_then(|validation| validation.centers.get(&segment.frame_class_id).copied())
            .or(body_opt);
        out.push_str(&format!("  segment {index}:\n"));
        out.push_str(&format!(
            "    name='{}' class={} base={} type={} body={}\n",
            segment.name,
            segment.frame_class_id,
            segment.base_frame_id,
            segment.pck_type,
            body.map(|value| value.to_string())
                .unwrap_or_else(|| "unknown".to_string())
        ));
        out.push_str(&format!(
            "    coverage: ET {}..{}  JD {:.9}..{:.9}\n",
            segment.start_et,
            segment.end_et,
            et_to_jd(segment.start_et),
            et_to_jd(segment.end_et)
        ));
        out.push_str(&format!("    trailer: {}\n", trailer_text(segment)));
        out.push_str(&format!(
            "    grid: records={} source_degree={} degree={} interval_et={} interval_days={} stride={} bytes={}\n",
            segment.record_count,
            segment.source_degree,
            segment.degree,
            segment.interval_et,
            segment.interval_et / SECONDS_PER_DAY,
            segment.stride(),
            segment.records.len() * 8
        ));
        if let Some(validation) = tf_validation.as_ref() {
            if let Some(frame) = validation
                .frames
                .iter()
                .find(|frame| frame.frame_class_id == segment.frame_class_id)
            {
                out.push_str(&format!(
                    "    frame: name='{}' center={} aliases={}\n",
                    frame.name,
                    frame.center,
                    frame.aliases.len()
                ));
            }
        }
        let (label, et, angles, rates, matrix) =
            sample_for_segment(segment).map_err(|error| error.to_string())?;
        out.push_str(&format_sample(label, et, angles, rates, matrix));
        let first = record_center(segment, 0).map_err(|error| error.to_string())?;
        let middle =
            record_center(segment, segment.record_count / 2).map_err(|error| error.to_string())?;
        let last =
            record_center(segment, segment.record_count - 1).map_err(|error| error.to_string())?;
        out.push_str(&format!(
            "    record centers (deg): first=({:.9}, {:.9}, {:.9}) middle=({:.9}, {:.9}, {:.9}) last=({:.9}, {:.9}, {:.9})\n",
            degrees(first[0]), degrees(first[1]), degrees(first[2]),
            degrees(middle[0]), degrees(middle[1]), degrees(middle[2]),
            degrees(last[0]), degrees(last[1]), degrees(last[2]),
        ));
    }
    Ok(out)
}
