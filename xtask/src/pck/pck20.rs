//! PCK type 20 (Chebyshev angular rates with midpoint values) segment parser.
//!
//! Type 20 records store the rate polynomials `r_{k,j}` and the angle value at
//! the record midpoint (`midValue_k`). The converter integrates each rate
//! polynomial into Chebyshev coefficients of the angle (degree `D + 1`) as
//! specified in `docs/design/pck-aux.md` §3.5.

use crate::pck::daf::{Endian, SegmentSummary, integral_u64};
use crate::pck::error::PckConvertError;
use crate::pck::{
    CanonicalSegment, MAX_ABS_EPOCH_ET, MAX_PCK_DEGREE, MAX_RECORDS_PER_BANK, PckTrailer,
    SECONDS_PER_DAY, approx_ulp,
};

const COVERAGE_ULPS: f64 = 64.0;
const MAX_TYPE20_INPUT_DEGREE: u64 = 31;

fn chebyshev_integral_coefficients<const N: usize>(rate: &[f64; N], degree: usize) -> [f64; N] {
    // N = degree + 2; entries beyond degree + 1 are ignored.
    let mut b = [0.0_f64; N];
    if N > 1 {
        b[1] += rate[0];
    }
    if degree >= 1 {
        let quarter = rate[1] / 4.0;
        b[0] += quarter;
        b[2] += quarter;
    }
    for j in 2..=degree.min(N.saturating_sub(2)) {
        let divisor_hi = 2.0 * (j as f64 + 1.0);
        let divisor_lo = 2.0 * (j as f64 - 1.0);
        b[j + 1] += rate[j] / divisor_hi;
        b[j - 1] -= rate[j] / divisor_lo;
    }
    // Subtract B(0) = sum_{even n} (-1)^(n/2) b'_n so the integral vanishes at
    // u = 0.
    let mut at_zero = 0.0_f64;
    let mut n = 0_usize;
    while n <= degree + 1 && n < N {
        let sign = if (n / 2) % 2 == 0 { 1.0 } else { -1.0 };
        at_zero += sign * b[n];
        n += 2;
    }
    b[0] -= at_zero;
    b
}

pub(crate) fn parse(
    data: &[u8],
    endian: Endian,
    summary: &SegmentSummary,
    segment_index: usize,
) -> Result<CanonicalSegment, PckConvertError> {
    if summary.pck_type != 20 {
        return Err(PckConvertError::UnsupportedPckType {
            found: summary.pck_type,
        });
    }
    let (start_byte, end_byte) = summary.byte_range()?;
    if end_byte > data.len() {
        return Err(PckConvertError::SummaryOutOfRange { record: 0 });
    }
    let words = summary.word_count()?;
    if words < 7 {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "type 20 segment is shorter than its 7-word trailer",
        });
    }
    let trailer_byte = start_byte
        .checked_add(
            words
                .checked_sub(7)
                .and_then(|value| value.checked_mul(8))
                .and_then(|value| usize::try_from(value).ok())
                .ok_or(PckConvertError::SizeOverflow {
                    segment: segment_index,
                })?,
        )
        .ok_or(PckConvertError::SizeOverflow {
            segment: segment_index,
        })?;
    let read = |offset: usize, what: &str| -> Result<f64, PckConvertError> {
        let value = endian
            .read_f64(data, offset)
            .ok_or(PckConvertError::Truncated)?;
        if !value.is_finite() {
            return Err(PckConvertError::NonFiniteValue {
                where_: format!("segment {segment_index} type 20 {what}"),
            });
        }
        Ok(value)
    };
    let ascale = read(trailer_byte, "ASCALE")?;
    let tscale = read(trailer_byte + 8, "TSCALE")?;
    let init_jd = read(trailer_byte + 16, "INITJD")?;
    let init_fr = read(trailer_byte + 24, "INITFR")?;
    let interval_days = read(trailer_byte + 32, "INTLEN")?;
    let rsize_f = read(trailer_byte + 40, "RSIZE")?;
    let records_f = read(trailer_byte + 48, "N")?;
    if ascale <= 0.0 || tscale <= 0.0 {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "ASCALE and TSCALE must be positive",
        });
    }
    let rate_scale = ascale / tscale;
    if !rate_scale.is_finite() || rate_scale <= 0.0 {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "ASCALE/TSCALE is not a positive finite value",
        });
    }
    if init_fr.abs() >= 1.0 {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "INITFR must satisfy |INITFR| < 1",
        });
    }
    if interval_days <= 0.0 {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "INTLEN must be positive",
        });
    }
    let rsize = integral_u64(rsize_f).ok_or(PckConvertError::TrailerInvalid {
        segment: segment_index,
        reason: "RSIZE is not a non-negative integer",
    })?;
    let records_u64 = integral_u64(records_f).ok_or(PckConvertError::TrailerInvalid {
        segment: segment_index,
        reason: "N is not a non-negative integer",
    })?;
    if records_u64 == 0 {
        return Err(PckConvertError::ZeroRecords {
            segment: segment_index,
        });
    }
    if records_u64 > u64::from(MAX_RECORDS_PER_BANK) {
        return Err(PckConvertError::TooManyRecords {
            segment: segment_index,
            found: records_u64,
        });
    }
    if rsize < 6 || rsize % 3 != 0 {
        return Err(PckConvertError::InvalidRsize {
            segment: segment_index,
            rsize,
        });
    }
    let input_degree_u64 = rsize / 3 - 2;
    if input_degree_u64 > MAX_TYPE20_INPUT_DEGREE {
        return Err(PckConvertError::DegreeOutOfRange {
            segment: segment_index,
            degree: input_degree_u64 + 1,
        });
    }
    let input_degree =
        usize::try_from(input_degree_u64).map_err(|_| PckConvertError::InvalidRsize {
            segment: segment_index,
            rsize,
        })?;
    let output_degree_u64 = input_degree_u64 + 1;
    if output_degree_u64 > u64::from(MAX_PCK_DEGREE) {
        return Err(PckConvertError::DegreeOutOfRange {
            segment: segment_index,
            degree: output_degree_u64,
        });
    }
    let output_degree =
        u16::try_from(output_degree_u64).map_err(|_| PckConvertError::InvalidRsize {
            segment: segment_index,
            rsize,
        })?;
    let input_degree_u16 =
        u16::try_from(input_degree_u64).map_err(|_| PckConvertError::InvalidRsize {
            segment: segment_index,
            rsize,
        })?;
    let expected_words = records_u64
        .checked_mul(rsize)
        .and_then(|value| value.checked_add(7))
        .ok_or(PckConvertError::SizeOverflow {
            segment: segment_index,
        })?;
    if expected_words != words {
        return Err(PckConvertError::SegmentBoundsMismatch {
            segment: segment_index,
            expected: expected_words,
            actual: words,
        });
    }
    let et_start = ((init_jd - 2_451_545.0) + init_fr) * SECONDS_PER_DAY;
    let interval_et = interval_days * SECONDS_PER_DAY;
    if !et_start.is_finite()
        || !interval_et.is_finite()
        || interval_et <= 0.0
        || et_start.abs() > MAX_ABS_EPOCH_ET
        || interval_et > MAX_ABS_EPOCH_ET
    {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "type 20 start epoch/interval is outside the supported range",
        });
    }
    let records_u32 = u32::try_from(records_u64).map_err(|_| PckConvertError::TooManyRecords {
        segment: segment_index,
        found: records_u64,
    })?;
    let end_et = et_start + interval_et * f64::from(records_u32);
    if !end_et.is_finite() || end_et.abs() > MAX_ABS_EPOCH_ET || end_et <= et_start {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "computed type 20 end epoch is invalid",
        });
    }
    if !approx_ulp(summary.start_et, et_start, COVERAGE_ULPS)
        || !approx_ulp(summary.end_et, end_et, COVERAGE_ULPS)
    {
        return Err(PckConvertError::EpochsMismatch {
            segment: segment_index,
        });
    }
    let radius_sec = interval_et / 2.0;
    let integral_scale = ascale * radius_sec / tscale;
    if !integral_scale.is_finite() || integral_scale <= 0.0 {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "type 20 integral scale is not finite/positive",
        });
    }

    let stride = 3usize
        .checked_mul(input_degree + 2)
        .ok_or(PckConvertError::SizeOverflow {
            segment: segment_index,
        })?;
    let total_coeffs = usize::try_from(records_u32)
        .ok()
        .and_then(|count| count.checked_mul(stride))
        .ok_or(PckConvertError::SizeOverflow {
            segment: segment_index,
        })?;
    let alloc_bytes = total_coeffs
        .checked_mul(8)
        .ok_or(PckConvertError::SizeOverflow {
            segment: segment_index,
        })?;
    let mut records = Vec::new();
    records
        .try_reserve_exact(total_coeffs)
        .map_err(|_| PckConvertError::AllocationFailed { bytes: alloc_bytes })?;
    records.resize(total_coeffs, 0.0_f64);

    let rsize_bytes = usize::try_from(rsize)
        .ok()
        .and_then(|value| value.checked_mul(8))
        .ok_or(PckConvertError::SizeOverflow {
            segment: segment_index,
        })?;
    let component_len = input_degree + 2;
    let coeff_count = input_degree + 1;
    let mut previous_end = [0.0_f64; 3];
    for record in 0..records_u32 {
        let record_u64 = u64::from(record);
        let base = start_byte
            .checked_add(
                usize::try_from(record_u64)
                    .ok()
                    .and_then(|index| index.checked_mul(rsize_bytes))
                    .ok_or(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    })?,
            )
            .ok_or(PckConvertError::SizeOverflow {
                segment: segment_index,
            })?;
        let out_base = usize::try_from(record_u64)
            .ok()
            .and_then(|index| index.checked_mul(stride))
            .ok_or(PckConvertError::SizeOverflow {
                segment: segment_index,
            })?;
        let mut end_angles = [0.0_f64; 3];
        for angle in 0usize..3 {
            let mut rate = [0.0_f64; 33];
            let mut raw_rate = [0.0_f64; 33];
            let comp_base = base
                .checked_add(
                    angle
                        .checked_mul(component_len)
                        .and_then(|value| value.checked_mul(8))
                        .ok_or(PckConvertError::SizeOverflow {
                            segment: segment_index,
                        })?,
                )
                .ok_or(PckConvertError::SizeOverflow {
                    segment: segment_index,
                })?;
            for index in 0..coeff_count {
                let value = read(
                    comp_base
                        .checked_add(index.checked_mul(8).ok_or(PckConvertError::SizeOverflow {
                            segment: segment_index,
                        })?)
                        .ok_or(PckConvertError::SizeOverflow {
                            segment: segment_index,
                        })?,
                    "rate coefficient",
                )?;
                let Some(slot) = raw_rate.get_mut(index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                *slot = value;
            }
            let mid_value = read(
                comp_base
                    .checked_add(coeff_count.checked_mul(8).ok_or(
                        PckConvertError::SizeOverflow {
                            segment: segment_index,
                        },
                    )?)
                    .ok_or(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    })?,
                "midValue",
            )?;
            let b = chebyshev_integral_coefficients(&raw_rate, input_degree);
            let a_mid = ascale * mid_value;
            if !a_mid.is_finite() {
                return Err(PckConvertError::NonFiniteValue {
                    where_: format!("segment {segment_index} record {record} midValue"),
                });
            }
            rate[0] = a_mid + integral_scale * b[0];
            for index in 1..=input_degree + 1 {
                let Some(&b_value) = b.get(index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                let Some(slot) = rate.get_mut(index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                *slot = integral_scale * b_value;
            }
            for index in 0..=input_degree + 1 {
                let Some(&value) = rate.get(index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                if !value.is_finite() {
                    return Err(PckConvertError::NonFiniteValue {
                        where_: format!(
                            "segment {segment_index} record {record} integrated coefficient"
                        ),
                    });
                }
            }
            // Value at u = 0: sum over even Chebyshev indices with alternating
            // signs must equal ASCALE * midValue.
            let mut value_at_zero = 0.0_f64;
            let mut index = 0_usize;
            while index <= input_degree + 1 {
                let sign = if (index / 2) % 2 == 0 { 1.0 } else { -1.0 };
                let Some(&coefficient) = rate.get(index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                value_at_zero += sign * coefficient;
                index += 2;
            }
            let value_tolerance = 1e-12 * a_mid.abs().max(value_at_zero.abs()).max(1.0);
            if (value_at_zero - a_mid).abs() > value_tolerance {
                return Err(PckConvertError::ConversionSelfCheck {
                    segment: segment_index,
                    record: record_u64,
                    check: "midpoint angle value",
                });
            }
            // Derivative at u = 0: T_n'(0) = n * (-1)^((n-1)/2) for odd n.
            let mut derivative_du = 0.0_f64;
            let mut index = 1_usize;
            while index <= input_degree + 1 {
                let sign = if ((index - 1) / 2) % 2 == 0 {
                    1.0
                } else {
                    -1.0
                };
                let Some(&coefficient) = rate.get(index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                derivative_du += coefficient * index as f64 * sign;
                index += 2;
            }
            let actual_rate = derivative_du * (2.0 / interval_et);
            // Evaluate the source rate polynomial at u = 0 independently:
            // T_j(0) = 0 for odd j and (-1)^(j/2) for even j.
            let mut rate_at_zero = 0.0_f64;
            let mut source_index = 0_usize;
            while source_index <= input_degree {
                let sign = if (source_index / 2) % 2 == 0 {
                    1.0
                } else {
                    -1.0
                };
                let Some(&coefficient) = raw_rate.get(source_index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                rate_at_zero += sign * coefficient;
                source_index += 2;
            }
            let expected_rate = rate_scale * rate_at_zero;
            let rate_tolerance = 1e-10 * actual_rate.abs().max(expected_rate.abs()).max(1e-9);
            if !actual_rate.is_finite() || (actual_rate - expected_rate).abs() > rate_tolerance {
                return Err(PckConvertError::ConversionSelfCheck {
                    segment: segment_index,
                    record: record_u64,
                    check: "midpoint angular rate",
                });
            }
            // Boundary values at u = ±1.
            let mut start_angle = 0.0_f64;
            let mut end_angle = 0.0_f64;
            for index in 0..=input_degree + 1 {
                let Some(&coefficient) = rate.get(index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                if index % 2 == 0 {
                    start_angle += coefficient;
                } else {
                    start_angle -= coefficient;
                }
                end_angle += coefficient;
            }
            if !start_angle.is_finite() || !end_angle.is_finite() {
                return Err(PckConvertError::NonFiniteValue {
                    where_: format!("segment {segment_index} record {record} boundary angle"),
                });
            }
            if record > 0 {
                let previous = previous_end[angle];
                let tolerance = 1e-7 + 1e-12 * previous.abs().max(start_angle.abs());
                if (start_angle - previous).abs() > tolerance {
                    return Err(PckConvertError::ConversionSelfCheck {
                        segment: segment_index,
                        record: record_u64,
                        check: "record boundary continuity",
                    });
                }
            }
            end_angles[angle] = end_angle;
            let out_angle = out_base
                .checked_add(angle.checked_mul(component_len).ok_or(
                    PckConvertError::SizeOverflow {
                        segment: segment_index,
                    },
                )?)
                .ok_or(PckConvertError::SizeOverflow {
                    segment: segment_index,
                })?;
            for index in 0..component_len {
                let Some(&value) = rate.get(index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                let Some(slot) = records.get_mut(out_angle + index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                *slot = value;
            }
        }
        previous_end = end_angles;
    }

    Ok(CanonicalSegment {
        summary_index: segment_index,
        name: summary.name.clone(),
        frame_class_id: summary.frame_class_id,
        base_frame_id: summary.base_frame_id,
        pck_type: 20,
        start_et: et_start,
        end_et,
        interval_et,
        degree: output_degree,
        source_degree: input_degree_u16,
        record_count: records_u32,
        records,
        trailer: PckTrailer::Type20 {
            ascale,
            tscale,
            init_jd,
            init_fr,
            interval_days,
            rsize,
            records: records_u64,
        },
    })
}
