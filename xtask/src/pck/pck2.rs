//! PCK type 2 (Chebyshev Euler angles) segment parser.

use crate::pck::daf::{Endian, SegmentSummary, integral_u64};
use crate::pck::error::PckConvertError;
use crate::pck::{
    CanonicalSegment, MAX_ABS_EPOCH_ET, MAX_PCK_DEGREE, MAX_RECORDS_PER_BANK, PckTrailer,
    approx_ulp,
};

const GRID_ULPS: f64 = 64.0;
const COVERAGE_ULPS: f64 = 64.0;

pub(crate) fn parse(
    data: &[u8],
    endian: Endian,
    summary: &SegmentSummary,
    segment_index: usize,
) -> Result<CanonicalSegment, PckConvertError> {
    if summary.pck_type != 2 {
        return Err(PckConvertError::UnsupportedPckType {
            found: summary.pck_type,
        });
    }
    let (start_byte, end_byte) = summary.byte_range()?;
    if end_byte > data.len() {
        return Err(PckConvertError::SummaryOutOfRange { record: 0 });
    }
    let words = summary.word_count()?;
    if words < 4 {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "type 2 segment is shorter than its 4-word trailer",
        });
    }
    let trailer_byte = start_byte
        .checked_add(
            words
                .checked_sub(4)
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
                where_: format!("segment {segment_index} type 2 {what}"),
            });
        }
        Ok(value)
    };
    let init_et = read(trailer_byte, "INIT")?;
    let interval_et = read(trailer_byte + 8, "INTLEN")?;
    let rsize_f = read(trailer_byte + 16, "RSIZE")?;
    let records_f = read(trailer_byte + 24, "N")?;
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
    if rsize < 5 || (rsize - 2) % 3 != 0 {
        return Err(PckConvertError::InvalidRsize {
            segment: segment_index,
            rsize,
        });
    }
    let degree_u64 = (rsize - 2) / 3 - 1;
    if degree_u64 > u64::from(MAX_PCK_DEGREE) {
        return Err(PckConvertError::DegreeOutOfRange {
            segment: segment_index,
            degree: degree_u64,
        });
    }
    let degree = u16::try_from(degree_u64).map_err(|_| PckConvertError::InvalidRsize {
        segment: segment_index,
        rsize,
    })?;
    let expected_words = records_u64
        .checked_mul(rsize)
        .and_then(|value| value.checked_add(4))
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
    if interval_et <= 0.0 || interval_et > MAX_ABS_EPOCH_ET || init_et.abs() > MAX_ABS_EPOCH_ET {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "INIT/INTLEN are outside the supported range",
        });
    }
    let records_u32 = u32::try_from(records_u64).map_err(|_| PckConvertError::TooManyRecords {
        segment: segment_index,
        found: records_u64,
    })?;
    let end_et = init_et + interval_et * f64::from(records_u32);
    if !end_et.is_finite() || end_et.abs() > MAX_ABS_EPOCH_ET || end_et <= init_et {
        return Err(PckConvertError::TrailerInvalid {
            segment: segment_index,
            reason: "computed segment end epoch is invalid",
        });
    }
    // Standard type-2 summaries cover the full grid [INIT, INIT + N*INTLEN]
    // (INPOP21a), while some NAIF kernels (e.g. DE421) publish the first and
    // last record midpoints [INIT + INTLEN/2, INIT + (N - 0.5)*INTLEN]. Both
    // are accepted; the canonical schema-1 segment always uses the full grid.
    let mid_start = init_et + interval_et / 2.0;
    let mid_end = init_et + (f64::from(records_u32) - 0.5) * interval_et;
    let grid_match = approx_ulp(summary.start_et, init_et, COVERAGE_ULPS)
        && approx_ulp(summary.end_et, end_et, COVERAGE_ULPS);
    let midpoint_match = approx_ulp(summary.start_et, mid_start, COVERAGE_ULPS)
        && approx_ulp(summary.end_et, mid_end, COVERAGE_ULPS);
    if !grid_match && !midpoint_match {
        return Err(PckConvertError::EpochsMismatch {
            segment: segment_index,
        });
    }

    let stride_doubles =
        3usize
            .checked_mul(usize::from(degree).checked_add(1).ok_or(
                PckConvertError::SizeOverflow {
                    segment: segment_index,
                },
            )?)
            .ok_or(PckConvertError::SizeOverflow {
                segment: segment_index,
            })?;
    let total_coeffs = usize::try_from(records_u32)
        .ok()
        .and_then(|count| count.checked_mul(stride_doubles))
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
    let degree_plus_one = usize::from(degree) + 1;
    let expected_radius = interval_et / 2.0;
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
        let mid = read(base, "MID")?;
        let radius = read(base + 8, "RADIUS")?;
        if radius <= 0.0 {
            return Err(PckConvertError::NonUniformPckSegment {
                segment: segment_index,
                record: record_u64,
            });
        }
        let expected_mid = init_et + (f64::from(record) + 0.5) * interval_et;
        if !approx_ulp(mid, expected_mid, GRID_ULPS)
            || !approx_ulp(radius, expected_radius, GRID_ULPS)
        {
            return Err(PckConvertError::NonUniformPckSegment {
                segment: segment_index,
                record: record_u64,
            });
        }
        let out_base = usize::try_from(record_u64)
            .ok()
            .and_then(|index| index.checked_mul(stride_doubles))
            .ok_or(PckConvertError::SizeOverflow {
                segment: segment_index,
            })?;
        for angle in 0usize..3 {
            let in_base = base
                .checked_add(16)
                .and_then(|value| {
                    value.checked_add(angle.checked_mul(degree_plus_one)?.checked_mul(8)?)
                })
                .ok_or(PckConvertError::SizeOverflow {
                    segment: segment_index,
                })?;
            let out_angle = out_base
                .checked_add(angle.checked_mul(degree_plus_one).ok_or(
                    PckConvertError::SizeOverflow {
                        segment: segment_index,
                    },
                )?)
                .ok_or(PckConvertError::SizeOverflow {
                    segment: segment_index,
                })?;
            for index in 0..degree_plus_one {
                let value = read(
                    in_base
                        .checked_add(index.checked_mul(8).ok_or(PckConvertError::SizeOverflow {
                            segment: segment_index,
                        })?)
                        .ok_or(PckConvertError::SizeOverflow {
                            segment: segment_index,
                        })?,
                    "coefficient",
                )?;
                let Some(slot) = records.get_mut(out_angle + index) else {
                    return Err(PckConvertError::SizeOverflow {
                        segment: segment_index,
                    });
                };
                *slot = value;
            }
        }
    }

    Ok(CanonicalSegment {
        summary_index: segment_index,
        name: summary.name.clone(),
        frame_class_id: summary.frame_class_id,
        base_frame_id: summary.base_frame_id,
        pck_type: 2,
        start_et: init_et,
        end_et,
        interval_et,
        degree,
        source_degree: degree,
        record_count: records_u32,
        records,
        trailer: PckTrailer::Type2 {
            init_et,
            interval_et,
            rsize,
            records: records_u64,
        },
    })
}
