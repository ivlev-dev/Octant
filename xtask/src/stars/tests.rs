//! Synthetic and env-gated tests for the star catalog converter/verifier.

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::catalog::json;
use crate::sha256;
use crate::stars::check;
use crate::stars::error::{CheckError, StarsError};
use crate::stars::gaia::{self, GaiaDelimiter, GaiaOptions};
use crate::stars::hipparcos;
use crate::stars::metadata::{self, MetadataInputs, ProvenanceSource};
use crate::stars::writer;
use crate::stars::{
    EPOCH_J1991_25, EPOCH_J2000, EPOCH_J2016_0, EPOCH_J2017_5, MAX_ABS_PM_RAD_PER_YEAR,
    MAX_ABS_RV_KM_PER_S, MAX_STAR_ENTRIES, MAX_STAR_NAME_POOL_BYTES, MAX_TEXT_LINE_BYTES,
    STAR_CATALOG_GAIA, STAR_CATALOG_HIPPARCOS, STAR_FLAG_HAS_NAME, STAR_FLAG_HAS_RV,
    STAR_PAYLOAD_MAGIC, StarEpoch, StarInput, StarOrigin, TAU, epoch_from_julian_year, mas_to_rad,
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "octant-stars-test-{tag}-{}-{counter}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

const GAIA_HEADER: &str = "source_id,ra,dec,parallax,pmra,pmdec,radial_velocity,ref_epoch,phot_g_mean_mag,ruwe,astrometric_params_solved";
const GAIA_SIRIUS_ROW: &str = "2947050466531873024,101.28662552099249,-16.720932526023173,374.48958852876103,-461.570505530133,-914.5196209016666,,2016.0,8.524133,2.4190555,31";
const GAIA_INCOMPLETE_ROW: &str =
    "2947050466531872640,101.29146384626932,-16.722798831098476,,,,,2016.0,15.726074,,3";

fn hip_line(hip: u64, ra: f64, dec: f64, plx: f64, pmra: f64, pmde: f64) -> String {
    let head = format!(
        "{hip:6} {sn:3} {so:1} {nc:1} {ra:13.10} {dec:13.10} {plx:7.2} {pmra:8.2} {pmde:8.2}",
        sn = 0,
        so = 4,
        nc = 1
    );
    assert_eq!(head.len(), 68, "fixed-width prefix length");
    let mut line = head;
    line.push_str(&" ".repeat(276 - line.len()));
    assert_eq!(line.len(), 276);
    line
}

fn sirius_line() -> String {
    hip_line(
        32349,
        1.7678185359,
        -0.2916993748,
        379.21,
        -546.01,
        -1223.07,
    )
}

fn vega_line() -> String {
    hip_line(91262, 4.8735545728, 0.6768909262, 130.23, 200.94, 286.23)
}

fn replace_field(line: &str, start: usize, end: usize, text: &str) -> String {
    let width = end - start;
    assert!(text.len() <= width);
    let padded = format!("{text:>width$}");
    let mut bytes = line.as_bytes().to_vec();
    bytes[start..end].copy_from_slice(padded.as_bytes());
    String::from_utf8(bytes).expect("utf8")
}

fn sample_records() -> Vec<StarInput> {
    vec![
        StarInput {
            source_id: 32349,
            ra_rad: 1.7678185359,
            dec_rad: -0.2916993748,
            pm_ra_cosdec_rad_per_year: mas_to_rad(-546.01),
            pm_dec_rad_per_year: mas_to_rad(-1223.07),
            parallax_arcsec: 0.37921,
            radial_velocity_km_per_s: 0.0,
            ref_epoch: EPOCH_J1991_25,
            flags: STAR_CATALOG_HIPPARCOS | STAR_FLAG_HAS_NAME,
            name: Some("HIP 32349".to_string()),
            origin: StarOrigin::Synthetic,
            line: 0,
        },
        StarInput {
            source_id: 2_947_050_466_531_873_024,
            ra_rad: 1.767_785_103_575_835_8,
            dec_rad: -0.291_835_326_582_916_8,
            pm_ra_cosdec_rad_per_year: mas_to_rad(-461.570_505_530_133),
            pm_dec_rad_per_year: mas_to_rad(-914.519_620_901_666_6),
            parallax_arcsec: 0.374_489_588_528_761,
            radial_velocity_km_per_s: -5.5,
            ref_epoch: EPOCH_J2016_0,
            flags: STAR_CATALOG_GAIA | STAR_FLAG_HAS_RV,
            name: None,
            origin: StarOrigin::Synthetic,
            line: 0,
        },
    ]
}

fn named_records() -> Vec<StarInput> {
    let mut records = sample_records();
    if let Some(first) = records.first_mut() {
        first.name = Some("Звезда α".to_string());
    }
    records
}

fn column_starts(entry_count: usize) -> [usize; 13] {
    let sizes = [8_usize, 8, 8, 8, 8, 8, 8, 4, 8, 1, 4, 2, 2];
    let mut starts = [0_usize; 13];
    let mut cursor = 128_usize;
    for column in 0..13 {
        starts[column] = cursor;
        cursor += sizes[column] * entry_count;
        if column < 12 {
            cursor = cursor.div_ceil(8) * 8;
        }
    }
    starts
}

fn assert_close(actual: f64, expected: f64, rel_tol: f64) {
    let scale = actual.abs().max(expected.abs()).max(1.0e-300);
    assert!(
        (actual - expected).abs() <= rel_tol * scale,
        "actual {actual:?} != expected {expected:?} (rel tol {rel_tol})"
    );
}

fn write_record_f64(payload: &mut [u8], offset: usize, value: f64) {
    payload[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn refresh_checksums(bytes: &mut [u8]) {
    let chunk_table_offset =
        u64::from_le_bytes(bytes[120..128].try_into().expect("chunk offset bytes")) as usize;
    let hashed_len = (chunk_table_offset - 128) as u64;
    let digests = crate::container4::chunk_digests(&bytes[128..chunk_table_offset]);
    for (index, digest) in digests.iter().enumerate() {
        let start = chunk_table_offset + index * 32;
        bytes[start..start + 32].copy_from_slice(digest);
    }
    let root = crate::container4::root_digest(hashed_len, &digests);
    bytes[56..88].copy_from_slice(&root);
}

fn minimal_container(metadata: &str) -> writer::ContainerBuild {
    writer::build_container(&sample_records(), metadata).expect("build container")
}

#[test]
fn epoch_constants_and_conversion() {
    assert_eq!(
        EPOCH_J2000,
        StarEpoch {
            day: 0,
            sec: 43_200.0
        }
    );
    assert_eq!(EPOCH_J2000.jd_tdb(), 2_451_545.0);
    assert_eq!(
        EPOCH_J1991_25,
        StarEpoch {
            day: -3196,
            sec: 48_600.0
        }
    );
    assert_eq!(EPOCH_J1991_25.jd_tdb(), 2_448_349.062_5);
    assert_eq!(
        EPOCH_J2016_0,
        StarEpoch {
            day: 5844,
            sec: 43_200.0
        }
    );
    assert_eq!(EPOCH_J2016_0.jd_tdb(), 2_457_389.0);
    assert_eq!(
        EPOCH_J2017_5,
        StarEpoch {
            day: 6392,
            sec: 32_400.0
        }
    );
    assert_eq!(EPOCH_J2017_5.jd_tdb(), 2_457_936.875);
    assert_eq!(
        epoch_from_julian_year(1991.25).expect("epoch"),
        EPOCH_J1991_25
    );
    assert_eq!(epoch_from_julian_year(2000.0).expect("epoch"), EPOCH_J2000);
    assert_eq!(
        epoch_from_julian_year(2016.0).expect("epoch"),
        EPOCH_J2016_0
    );
    assert_eq!(
        epoch_from_julian_year(2017.5).expect("epoch"),
        EPOCH_J2017_5
    );
    assert!(epoch_from_julian_year(f64::NAN).is_err());
    assert!(epoch_from_julian_year(f64::INFINITY).is_err());
    assert!(epoch_from_julian_year(1.0e12).is_err());
}

#[test]
fn hipparcos_parses_sirius_and_vega_with_units() {
    let data = format!("{}\n{}\n", sirius_line(), vega_line());
    let records = hipparcos::parse(data.as_bytes(), true).expect("parse hipparcos");
    assert_eq!(records.len(), 2);
    let sirius = records.first().expect("sirius");
    assert_eq!(sirius.source_id, 32349);
    assert_eq!(sirius.ra_rad, 1.7678185359);
    assert_eq!(sirius.dec_rad, -0.2916993748);
    assert_eq!(sirius.parallax_arcsec, 0.37921);
    assert_close(
        sirius.pm_ra_cosdec_rad_per_year,
        -2.6471311802261773e-6,
        1e-14,
    );
    assert_close(sirius.pm_dec_rad_per_year, -5.929610689546401e-6, 1e-14);
    assert_eq!(sirius.ref_epoch, EPOCH_J1991_25);
    assert_eq!(sirius.flags, STAR_CATALOG_HIPPARCOS | STAR_FLAG_HAS_NAME);
    assert_eq!(sirius.name.as_deref(), Some("HIP 32349"));
    assert_eq!(sirius.radial_velocity_km_per_s, 0.0);
    assert_eq!(sirius.origin, StarOrigin::Hipparcos);
    assert_eq!(sirius.line, 1);
    let vega = records.get(1).expect("vega");
    assert_eq!(vega.source_id, 91262);
    assert_eq!(vega.ra_rad, 4.8735545728);
    assert_eq!(vega.dec_rad, 0.6768909262);
    assert_eq!(vega.parallax_arcsec, 130.23 / 1000.0);
    assert_close(vega.pm_ra_cosdec_rad_per_year, 9.741846108215017e-7, 1e-14);
    assert_close(vega.pm_dec_rad_per_year, 1.387682199439825e-6, 1e-14);
    assert_eq!(vega.name.as_deref(), Some("HIP 91262"));

    let crlf = format!("{}\r\n{}\r\n", sirius_line(), vega_line());
    assert_eq!(
        hipparcos::parse(crlf.as_bytes(), true).expect("crlf"),
        records
    );
    let no_final_newline = format!("{}\n{}", sirius_line(), vega_line());
    assert_eq!(
        hipparcos::parse(no_final_newline.as_bytes(), true).expect("no final newline"),
        records
    );
    let unnamed = hipparcos::parse(data.as_bytes(), false).expect("no names");
    assert!(unnamed.iter().all(|record| record.name.is_none()));
    assert!(
        unnamed
            .iter()
            .all(|record| record.flags & STAR_FLAG_HAS_NAME == 0)
    );

    let negative = hip_line(42, 0.0, 0.0, -5.5, 0.0, 0.0);
    let parsed = hipparcos::parse(negative.as_bytes(), false).expect("negative parallax");
    assert_eq!(parsed.first().expect("row").parallax_arcsec, -5.5 / 1000.0);
}

#[test]
fn hipparcos_rejects_malformed_records() {
    assert!(matches!(
        hipparcos::parse(b"", true),
        Err(StarsError::NoEntries)
    ));
    let good = sirius_line();
    let short = &good[..275];
    assert!(matches!(
        hipparcos::parse(short.as_bytes(), true),
        Err(StarsError::Hipparcos { line: 1, .. })
    ));
    let mut long = good.clone();
    long.push(' ');
    assert!(matches!(
        hipparcos::parse(long.as_bytes(), true),
        Err(StarsError::Hipparcos { line: 1, .. })
    ));
    let blank_between = format!("{good}\n\n{good}\n");
    assert!(matches!(
        hipparcos::parse(blank_between.as_bytes(), true),
        Err(StarsError::Hipparcos { line: 2, .. })
    ));
    let mut non_ascii = good.clone().into_bytes();
    non_ascii[200] = 0xff;
    assert!(matches!(
        hipparcos::parse(&non_ascii, true),
        Err(StarsError::Hipparcos { line: 1, .. })
    ));
    let vizier_header = "HIP      Sn So Nc          RArad         DErad ...";
    let line = replace_field(good.as_str(), 0, 276, vizier_header);
    assert!(matches!(
        hipparcos::parse(line.as_bytes(), true),
        Err(StarsError::Hipparcos { line: 1, .. })
    ));
    let hip_zero = replace_field(&good, 0, 6, "     0");
    assert!(matches!(
        hipparcos::parse(hip_zero.as_bytes(), true),
        Err(StarsError::OutOfDomain { field: "HIP", .. })
    ));
    let hip_bad = replace_field(&good, 0, 6, "    -1");
    assert!(matches!(
        hipparcos::parse(hip_bad.as_bytes(), true),
        Err(StarsError::Hipparcos { field: "HIP", .. })
    ));
    let empty_ra = replace_field(&good, 15, 28, "");
    assert!(matches!(
        hipparcos::parse(empty_ra.as_bytes(), true),
        Err(StarsError::Hipparcos { field: "RArad", .. })
    ));
    let nan_ra = replace_field(&good, 15, 28, "NaN");
    assert!(matches!(
        hipparcos::parse(nan_ra.as_bytes(), true),
        Err(StarsError::NonFinite { field: "RArad", .. })
    ));
    let inf_plx = replace_field(&good, 43, 50, "Inf");
    assert!(matches!(
        hipparcos::parse(inf_plx.as_bytes(), true),
        Err(StarsError::NonFinite { field: "Plx", .. })
    ));
    let bad_plx = replace_field(&good, 43, 50, "abc");
    assert!(matches!(
        hipparcos::parse(bad_plx.as_bytes(), true),
        Err(StarsError::Hipparcos { field: "Plx", .. })
    ));
    let bad_ra_range = hip_line(1, -0.1, 0.0, 1.0, 0.0, 0.0);
    assert!(matches!(
        hipparcos::parse(bad_ra_range.as_bytes(), true),
        Err(StarsError::OutOfDomain {
            field: "ra_rad",
            ..
        })
    ));
    let bad_ra_tau = hip_line(1, 6.3, 0.0, 1.0, 0.0, 0.0);
    assert!(matches!(
        hipparcos::parse(bad_ra_tau.as_bytes(), true),
        Err(StarsError::OutOfDomain {
            field: "ra_rad",
            ..
        })
    ));
    let bad_dec = hip_line(1, 0.0, 2.0, 1.0, 0.0, 0.0);
    assert!(matches!(
        hipparcos::parse(bad_dec.as_bytes(), true),
        Err(StarsError::OutOfDomain {
            field: "dec_rad",
            ..
        })
    ));
}

#[test]
fn parsers_never_panic_on_arbitrary_bytes() {
    let seeds: [&[u8]; 4] = [
        b"",
        b"\xff\xfe\x00",
        b"2950,1,2,3,4,5",
        b"source_id,ra,dec,parallax,pmra,pmdec\n",
    ];
    let mut state = 0x1234_5678_9abc_def0_u64;
    for seed in seeds {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = hipparcos::parse(seed, true);
            let _ = gaia::parse(seed, &GaiaOptions::default());
        }));
        assert!(result.is_ok());
    }
    for length in [0_usize, 1, 7, 68, 128, 275, 276, 277, 512] {
        let mut bytes = vec![0_u8; length];
        for byte in &mut bytes {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *byte = (state & 0xff) as u8;
        }
        let payload = bytes.clone();
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                let _ = hipparcos::parse(&bytes, true);
                let _ = gaia::parse(&bytes, &GaiaOptions::default());
                let _ = check::verify_payload(&payload);
                let _ = check::verify_raw_aux_bank(&payload);
                let _ = check::verify_container(&payload);
            }))
            .is_ok()
        );
    }
}

#[test]
fn gaia_parses_sirius_and_skips_incomplete() {
    let data = format!("{GAIA_HEADER}\n{GAIA_INCOMPLETE_ROW}\n{GAIA_SIRIUS_ROW}\n");
    let parsed = gaia::parse(data.as_bytes(), &GaiaOptions::default()).expect("parse gaia");
    assert_eq!(parsed.skipped_incomplete, 1);
    let record = parsed.records.first().expect("sirius");
    assert_eq!(record.source_id, 2_947_050_466_531_873_024);
    assert_eq!(record.ra_rad, 1.7677851035758358);
    assert_eq!(record.dec_rad, -0.2918353265829168);
    assert_eq!(record.parallax_arcsec, 0.374489588528761);
    assert_close(
        record.pm_ra_cosdec_rad_per_year,
        -2.237756958776532e-6,
        1e-14,
    );
    assert_close(record.pm_dec_rad_per_year, -4.433716238562344e-6, 1e-14);
    assert_eq!(record.radial_velocity_km_per_s, 0.0);
    assert_eq!(record.ref_epoch, EPOCH_J2016_0);
    assert_eq!(record.flags, STAR_CATALOG_GAIA);
    assert!(record.name.is_none());
    assert_eq!(record.origin, StarOrigin::Gaia);
    assert_eq!(record.line, 3);

    let strict = GaiaOptions {
        strict: true,
        ..GaiaOptions::default()
    };
    assert!(matches!(
        gaia::parse(data.as_bytes(), &strict),
        Err(StarsError::MissingAstrometry {
            line: 2,
            field: "parallax"
        })
    ));

    let rv_row = GAIA_SIRIUS_ROW.replacen(",,2016.0", ",-12.25,2016.0", 1);
    let parsed = gaia::parse(
        format!("{GAIA_HEADER}\n{rv_row}\n").as_bytes(),
        &GaiaOptions::default(),
    )
    .expect("rv row");
    let record = parsed.records.first().expect("rv");
    assert_eq!(record.radial_velocity_km_per_s, -12.25);
    assert_eq!(record.flags, STAR_CATALOG_GAIA | STAR_FLAG_HAS_RV);

    for rv in ["", "NULL", "null", "NaN"] {
        let row = GAIA_SIRIUS_ROW.replacen(",,2016.0", &format!(",{rv},2016.0"), 1);
        let parsed = gaia::parse(
            format!("{GAIA_HEADER}\n{row}\n").as_bytes(),
            &GaiaOptions::default(),
        )
        .expect("missing rv");
        let record = parsed.records.first().expect("row");
        assert_eq!(record.radial_velocity_km_per_s, 0.0);
        assert_eq!(record.flags, STAR_CATALOG_GAIA);
    }
    let bad_rv = GAIA_SIRIUS_ROW.replacen(",,2016.0", ",Inf,2016.0", 1);
    assert!(matches!(
        gaia::parse(
            format!("{GAIA_HEADER}\n{bad_rv}\n").as_bytes(),
            &GaiaOptions::default()
        ),
        Err(StarsError::NonFinite {
            field: "radial_velocity",
            ..
        })
    ));
    let bad_rv_text = GAIA_SIRIUS_ROW.replacen(",,2016.0", ",abc,2016.0", 1);
    assert!(matches!(
        gaia::parse(
            format!("{GAIA_HEADER}\n{bad_rv_text}\n").as_bytes(),
            &GaiaOptions::default()
        ),
        Err(StarsError::Gaia { column, .. }) if column == "radial_velocity"
    ));
}

#[test]
fn gaia_epoch_column_and_option() {
    let header_no_epoch = "source_id,ra,dec,parallax,pmra,pmdec";
    let row = "123,10.0,20.0,1.0,2.0,3.0";
    let options = GaiaOptions {
        gaia_epoch: Some(2017.5),
        ..GaiaOptions::default()
    };
    let parsed = gaia::parse(format!("{header_no_epoch}\n{row}\n").as_bytes(), &options)
        .expect("epoch option");
    assert_eq!(
        parsed.records.first().expect("row").ref_epoch,
        EPOCH_J2017_5
    );
    assert!(matches!(
        gaia::parse(
            format!("{header_no_epoch}\n{row}\n").as_bytes(),
            &GaiaOptions::default()
        ),
        Err(StarsError::GaiaHeader { .. })
    ));

    let header_empty = "source_id,ra,dec,parallax,pmra,pmdec,ref_epoch";
    let row_empty = "123,10.0,20.0,1.0,2.0,3.0,";
    assert!(matches!(
        gaia::parse(
            format!("{header_empty}\n{row_empty}\n").as_bytes(),
            &GaiaOptions::default()
        ),
        Err(StarsError::Gaia { column, .. }) if column == "ref_epoch"
    ));
    let parsed = gaia::parse(
        format!("{header_empty}\n{row_empty}\n").as_bytes(),
        &GaiaOptions {
            gaia_epoch: Some(2016.0),
            ..GaiaOptions::default()
        },
    )
    .expect("empty epoch uses option");
    assert_eq!(
        parsed.records.first().expect("row").ref_epoch,
        EPOCH_J2016_0
    );

    let conflict =
        "source_id,ra,dec,parallax,pmra,pmdec,ref_epoch\n123,10.0,20.0,1.0,2.0,3.0,2016.0\n";
    assert!(matches!(
        gaia::parse(
            conflict.as_bytes(),
            &GaiaOptions {
                gaia_epoch: Some(2017.5),
                ..GaiaOptions::default()
            }
        ),
        Err(StarsError::Gaia { column, .. }) if column == "ref_epoch"
    ));
    assert!(
        gaia::parse(
            conflict.as_bytes(),
            &GaiaOptions {
                gaia_epoch: Some(2016.0),
                ..GaiaOptions::default()
            }
        )
        .is_ok()
    );

    let data = format!("{GAIA_HEADER}\n{GAIA_SIRIUS_ROW}\n");
    assert!(matches!(
        gaia::parse(
            data.as_bytes(),
            &GaiaOptions {
                gaia_epoch: Some(2016.0001),
                ..GaiaOptions::default()
            }
        ),
        Err(StarsError::Gaia { column, .. }) if column == "ref_epoch"
    ));
}

#[test]
fn gaia_formats_quotes_comments_bom_tsv_ecsv() {
    let csv = format!(
        "\u{feff}# comment\r\n\
         \r\n\
         {GAIA_HEADER},note\r\n\
         \r\n\
         {GAIA_SIRIUS_ROW},\"hello, \"\"world\"\"\"\r\n"
    );
    let parsed = gaia::parse(csv.as_bytes(), &GaiaOptions::default()).expect("bom csv");
    assert_eq!(parsed.records.len(), 1);
    assert_eq!(parsed.records[0].source_id, 2_947_050_466_531_873_024);

    let tsv = "source_id\tra\tdec\tparallax\tpmra\tpmdec\tref_epoch\n\
         123\t101.28662552099249\t-16.720932526023173\t374.48958852876103\t-461.570505530133\t-914.5196209016666\t2016.0\n";
    for delimiter in [GaiaDelimiter::Auto, GaiaDelimiter::Tsv] {
        let parsed = gaia::parse(
            tsv.as_bytes(),
            &GaiaOptions {
                delimiter,
                ..GaiaOptions::default()
            },
        )
        .expect("tsv");
        assert_eq!(parsed.records.len(), 1);
    }
    let ecsv = "# %ECSV 1.0\n# ---\n# datatype:\n# - {name: source_id}\n\
         source_id,ra,dec,parallax,pmra,pmdec,ref_epoch\n\
         123,101.28662552099249,-16.720932526023173,374.48958852876103,-461.570505530133,-914.5196209016666,2016.0\n";
    for delimiter in [GaiaDelimiter::Auto, GaiaDelimiter::Ecsv, GaiaDelimiter::Csv] {
        let parsed = gaia::parse(
            ecsv.as_bytes(),
            &GaiaOptions {
                delimiter,
                ..GaiaOptions::default()
            },
        )
        .expect("ecsv");
        assert_eq!(parsed.records.len(), 1);
    }
    // Unknown quoted column with a comma delimiter must not shift columns.
    let quoted_header = "source_id,ra,dec,parallax,pmra,pmdec,ref_epoch,\"note,x\"\n";
    let quoted_row = "123,10.0,20.0,1.0,2.0,3.0,2016.0,\"a,b\"\n";
    assert!(
        gaia::parse(
            format!("{quoted_header}{quoted_row}").as_bytes(),
            &GaiaOptions::default()
        )
        .is_ok()
    );
}

#[test]
fn gaia_rejects_malformed_headers_rows_and_limits() {
    assert!(matches!(
        gaia::parse(b"", &GaiaOptions::default()),
        Err(StarsError::GaiaHeader { .. })
    ));
    assert!(matches!(
        gaia::parse(
            b"source_id,ra,dec,parallax,pmra\n1,0,0,1,1\n",
            &GaiaOptions::default()
        ),
        Err(StarsError::MissingColumns { columns }) if columns == vec!["pmdec"]
    ));
    let dup = "source_id,ra,dec,parallax,pmra,pmdec,source_id,ref_epoch\n";
    assert!(matches!(
        gaia::parse(
            format!("{dup}1,0,0,1,1,1,1,2016.0\n").as_bytes(),
            &GaiaOptions::default()
        ),
        Err(StarsError::GaiaHeader { .. })
    ));
    let comment_after = format!("{GAIA_HEADER}\n# late comment\n{GAIA_SIRIUS_ROW}\n");
    assert!(matches!(
        gaia::parse(comment_after.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::GaiaHeader { .. })
    ));
    let extra_field = format!("{GAIA_HEADER}\n{GAIA_SIRIUS_ROW},extra\n");
    assert!(matches!(
        gaia::parse(extra_field.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::Gaia { line: 2, .. })
    ));
    let missing_field = format!("{GAIA_HEADER}\n2947050466531873024,101.0\n");
    assert!(matches!(
        gaia::parse(missing_field.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::Gaia { line: 2, .. })
    ));
    let unterminated = format!("{GAIA_HEADER}\n{GAIA_SIRIUS_ROW},\"unterminated\n");
    assert!(matches!(
        gaia::parse(unterminated.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::Gaia { line: 2, .. })
    ));
    let bad_quote = format!("{GAIA_HEADER}\n{GAIA_SIRIUS_ROW},ab\"c\n");
    assert!(matches!(
        gaia::parse(bad_quote.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::Gaia { line: 2, .. })
    ));
    let zero_id = format!("{GAIA_HEADER}\n0,101.0,-16.0,1.0,2.0,3.0,,2016.0,1,1,31\n");
    assert!(matches!(
        gaia::parse(zero_id.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::OutOfDomain {
            field: "source_id",
            ..
        })
    ));
    let bad_id = format!("{GAIA_HEADER}\n-1,101.0,-16.0,1.0,2.0,3.0,,2016.0,1,1,31\n");
    assert!(matches!(
        gaia::parse(bad_id.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::Gaia { column, .. }) if column == "source_id"
    ));
    let nan_ra = format!("{GAIA_HEADER}\n1,NaN,-16.0,1.0,2.0,3.0,,2016.0,1,1,31\n");
    assert!(matches!(
        gaia::parse(nan_ra.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::Gaia { column, .. }) if column == "ra"
    ));
    let inf_dec = format!("{GAIA_HEADER}\n1,101.0,Inf,1.0,2.0,3.0,,2016.0,1,1,31\n");
    assert!(matches!(
        gaia::parse(inf_dec.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::NonFinite { field: "dec", .. })
    ));
    let bad_dec = format!("{GAIA_HEADER}\n1,101.0,91.0,1.0,2.0,3.0,,2016.0,1,1,31\n");
    assert!(matches!(
        gaia::parse(bad_dec.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::OutOfDomain { field: "dec", .. })
    ));
    let bad_pm = format!("{GAIA_HEADER}\n1,101.0,-16.0,1.0,1000000.0,3.0,,2016.0,1,1,31\n");
    assert!(matches!(
        gaia::parse(bad_pm.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::OutOfDomain { .. })
    ));
    let bad_rv = format!("{GAIA_HEADER}\n1,101.0,-16.0,1.0,2.0,3.0,200000.0,2016.0,1,1,31\n");
    assert!(matches!(
        gaia::parse(bad_rv.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::OutOfDomain {
            field: "radial_velocity",
            ..
        })
    ));
    let field_too_long = format!("{GAIA_HEADER}\n{}\n", "x".repeat(1025));
    assert!(matches!(
        gaia::parse(field_too_long.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::Gaia { line: 2, .. })
    ));
    let long_line = format!("{GAIA_HEADER}\n{}\n", "x".repeat(MAX_TEXT_LINE_BYTES + 1));
    assert!(matches!(
        gaia::parse(long_line.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::LineTooLong { .. })
    ));
    let too_many_columns = format!("{}\n", (0..4097).map(|_| "x").collect::<Vec<_>>().join(","));
    assert!(matches!(
        gaia::parse(too_many_columns.as_bytes(), &GaiaOptions::default()),
        Err(StarsError::GaiaHeader { .. })
    ));
    let invalid_utf8 = format!("{GAIA_HEADER}\n").into_bytes();
    let mut invalid_utf8 = invalid_utf8;
    invalid_utf8.extend_from_slice(&[0xff, 0xfe, b'\n']);
    assert!(matches!(
        gaia::parse(&invalid_utf8, &GaiaOptions::default()),
        Err(StarsError::GaiaHeader { .. })
    ));
}

#[test]
fn sorting_and_duplicate_detection() {
    let mut records = sample_records();
    records.reverse();
    crate::stars::sort_and_validate_records(&mut records).expect("sort");
    assert_eq!(records[0].source_id, 32349);

    let mut duplicate = sample_records();
    let mut second = duplicate[0].clone();
    second.origin = StarOrigin::Gaia;
    second.line = 7;
    duplicate.push(second);
    assert!(matches!(
        crate::stars::sort_and_validate_records(&mut duplicate),
        Err(StarsError::DuplicateSourceId {
            source_id: 32349,
            first_origin: "synthetic",
            second_origin: "gaia",
            ..
        })
    ));
}

#[test]
fn writer_roundtrip_layout_names_and_aux_bank() {
    let records = named_records();
    assert_eq!(records.len(), 2);
    let payload = writer::build_payload(&records).expect("payload");
    assert_eq!(&payload.payload[0..8], &STAR_PAYLOAD_MAGIC);
    assert_eq!(payload.astrometry_off, 128);
    assert_eq!(payload.astrometry_len % 64, 0);
    let view = check::verify_payload(&payload.payload).expect("verify payload");
    assert_eq!(view.entry_count, 2);
    assert_eq!(view.source_id_min, 32349);
    assert_eq!(view.source_id_max, 2_947_050_466_531_873_024);
    assert_eq!(view.hipparcos_entries, 1);
    assert_eq!(view.gaia_entries, 1);
    assert_eq!(view.named_entries, 1);
    assert_eq!(view.rv_entries, 1);
    assert_eq!(view.epoch_bounds(), (EPOCH_J1991_25, EPOCH_J2016_0));
    assert_eq!(view.name_pool(), "Звезда α".as_bytes());
    let first = view.find_by_source_id(32349).expect("sirius");
    assert_eq!(first.name, "Звезда α");
    assert_eq!(first.catalog_kind(), 1);
    assert!(!first.has_rv());
    assert_eq!(first.index, 0);
    let second = view
        .find_by_source_id(2_947_050_466_531_873_024)
        .expect("gaia");
    assert_eq!(second.radial_velocity_km_per_s, -5.5);
    assert!(second.has_rv());
    assert_eq!(second.name, "");
    assert!(view.find_by_source_id(1).is_none());
    assert!(view.source_id(2).is_none());
    assert_eq!(view.iter().count(), 2);

    let bank = writer::build_bank(&records).expect("bank");
    assert_eq!(bank.bank_len % 64, 0);
    assert_eq!(bank.bank.len() as u64, bank.bank_len);
    assert_eq!(&bank.bank[0..8], b"OCTAUX1\0");
    assert_eq!(
        u16::from_le_bytes(bank.bank[8..10].try_into().expect("ver")),
        1
    );
    assert_eq!(
        u16::from_le_bytes(bank.bank[14..16].try_into().expect("kind")),
        4
    );
    assert_eq!(
        u16::from_le_bytes(bank.bank[16..18].try_into().expect("schema")),
        1
    );
    let raw = check::verify_raw_aux_bank(&bank.bank).expect("verify aux");
    assert_eq!(raw.row_count, 2);
    assert_eq!(raw.payload.entry_count, 2);
    assert!(
        bank.bank[bank.payload.payload_len as usize + 128..]
            .iter()
            .all(|byte| *byte == 0)
    );

    let metadata = r#"{"format_version":6,"term_schema":9,"generator":"test","star_catalog":{"format":"octant-v6/stars","bank":"OCTSTR1","schema":1}}"#;
    let container = writer::build_container(&records, metadata).expect("container");
    let report = check::verify_container(&container.bytes).expect("verify container");
    assert_eq!(report.payload.entry_count, 2);
    assert_eq!(report.metadata, Some(metadata.as_bytes()));
    assert_eq!(report.section_validity.0, EPOCH_J1991_25.jd_tdb());
    assert_eq!(report.section_validity.1, EPOCH_J2016_0.jd_tdb());
    assert_eq!(report.aux_kind, 4);
    assert_eq!(report.aux_schema, 1);
    assert_eq!(report.payload_sha256, container.payload_sha256);
    assert_eq!(report.file_sha256, container.file_sha256);

    let unnamed: Vec<StarInput> = records
        .iter()
        .map(|record| StarInput {
            flags: record.flags & !STAR_FLAG_HAS_NAME,
            name: None,
            ..record.clone()
        })
        .collect();
    let payload = writer::build_payload(&unnamed).expect("unnamed payload");
    assert_eq!(payload.name_pool_off, 0);
    assert_eq!(payload.name_pool_len, 0);
    let payload_len_without_names = 128 + payload.astrometry_len;
    assert_eq!(payload.payload_len, payload_len_without_names);
    let view = check::verify_payload(&payload.payload).expect("verify unnamed");
    assert_eq!(view.named_entries, 0);
    assert_eq!(view.name_pool(), b"");
}

#[test]
fn writer_rejects_bad_records_and_unsorted_input() {
    let mut records = sample_records();
    records.reverse();
    assert!(matches!(
        writer::build_payload(&records),
        Err(StarsError::InvalidRecord { .. })
    ));

    let mut duplicate = sample_records();
    let clone = duplicate[0].clone();
    duplicate.insert(1, clone);
    assert!(matches!(
        writer::build_payload(&duplicate),
        Err(StarsError::DuplicateSourceId {
            source_id: 32349,
            ..
        })
    ));

    let mut bad_flag = sample_records();
    if let Some(first) = bad_flag.first_mut() {
        first.radial_velocity_km_per_s = 1.0;
    }
    assert!(matches!(
        writer::build_payload(&bad_flag),
        Err(StarsError::InvalidRecord { .. })
    ));

    let mut bad_name = sample_records();
    if let Some(first) = bad_name.first_mut() {
        first.name = Some("bad\nname".to_string());
    }
    assert!(matches!(
        writer::build_payload(&bad_name),
        Err(StarsError::InvalidRecord { .. })
    ));

    let mut missing_name = sample_records();
    if let Some(first) = missing_name.first_mut() {
        first.name = None;
    }
    assert!(matches!(
        writer::build_payload(&missing_name),
        Err(StarsError::InvalidRecord { .. })
    ));

    let mut out_of_domain = sample_records();
    if let Some(first) = out_of_domain.first_mut() {
        first.ra_rad = TAU;
    }
    assert!(matches!(
        writer::build_payload(&out_of_domain),
        Err(StarsError::OutOfDomain {
            field: "ra_rad",
            ..
        })
    ));

    let single = vec![sample_records()[0].clone()];
    let payload = writer::build_payload(&single).expect("single");
    assert_eq!(payload.entry_count, 1);
    assert_eq!(
        check::verify_payload(&payload.payload)
            .expect("verify")
            .entry_count,
        1
    );
}

#[test]
fn metadata_provenance_and_hashes() {
    let hash = "c45d6325bd59dd691764af173a9702e543804a2b6c1d9fea59210e8332e50a4a";
    let provenance = json::parse(
        format!(
            r#"{{"schema":1,"fetched_at":"2026-12-22T00:00:00Z","license":"x","sources":{{"hipparcos2":{{"sha256":"{hash}"}}}},"files":[]}}"#
        )
        .as_bytes(),
    )
    .expect("provenance json");
    let fetched_at = metadata::resolve_fetched_at(Some(&provenance), Some(0)).expect("fetched");
    let hash_string = hash.to_string();
    let inputs = MetadataInputs {
        provenance: Some(&provenance),
        fetched_at: fetched_at.as_deref(),
        upstream_sha256: std::slice::from_ref(&hash_string),
        entries: 2,
        hipparcos_entries: 1,
        gaia_entries: 1,
        named_entries: 1,
        rv_entries: 1,
        skipped_incomplete: 3,
        epoch_jd_tdb: (EPOCH_J1991_25.jd_tdb(), EPOCH_J2016_0.jd_tdb()),
        hipparcos_provided: true,
        gaia_provided: true,
    };
    let metadata_text = metadata::build_metadata(&inputs).expect("metadata");
    let parsed = json::parse(metadata_text.as_bytes()).expect("metadata json");
    assert_eq!(
        parsed.get("fetched_at").and_then(json::Value::as_str),
        Some("2026-12-22T00:00:00Z")
    );
    assert_eq!(
        parsed
            .get("star_catalog")
            .and_then(|v| v.get("entries"))
            .and_then(|v| match v {
                json::Value::Number(raw) => raw.parse::<u64>().ok(),
                _ => None,
            }),
        Some(2)
    );
    assert!(metadata_text.contains("\"skipped_incomplete\":3"));
    assert!(metadata_text.contains("\"format\":\"octant-v6/stars\""));
    assert!(metadata_text.contains("\"provenance\":{\"schema\":1"));
    assert!(metadata_text.contains(hash));

    let sources = [ProvenanceSource {
        key: "hipparcos2",
        label: "Hipparcos-2 hip2.dat",
        sha256: hash.to_string(),
    }];
    metadata::verify_provenance_hashes(&provenance, &sources).expect("hash match");
    let wrong = [ProvenanceSource {
        key: "hipparcos2",
        label: "Hipparcos-2 hip2.dat",
        sha256: "00".repeat(32),
    }];
    assert!(matches!(
        metadata::verify_provenance_hashes(&provenance, &wrong),
        Err(StarsError::ProvenanceMismatch { .. })
    ));

    let upstream_manifest = json::parse(format!(r#"{{"upstream_sha256":["{hash}"]}}"#).as_bytes())
        .expect("upstream json");
    metadata::verify_provenance_hashes(&upstream_manifest, &sources).expect("upstream match");
    assert!(matches!(
        metadata::verify_provenance_hashes(&upstream_manifest, &wrong),
        Err(StarsError::ProvenanceMismatch { .. })
    ));

    let single_manifest =
        json::parse(format!(r#"{{"sha256":"{hash}"}}"#).as_bytes()).expect("single json");
    metadata::verify_provenance_hashes(&single_manifest, &sources).expect("single match");
    assert!(matches!(
        metadata::verify_provenance_hashes(&single_manifest, &wrong),
        Err(StarsError::ProvenanceMismatch { .. })
    ));

    assert_eq!(
        metadata::resolve_fetched_at(None, Some(0)).expect("epoch"),
        Some("1970-01-01T00:00:00Z".to_string())
    );
    assert_eq!(
        metadata::resolve_fetched_at(None, Some(1_700_000_000)).expect("epoch"),
        Some("2023-11-14T22:13:20Z".to_string())
    );
    assert_eq!(
        metadata::resolve_fetched_at(None, None).expect("none"),
        None
    );

    let dir = TempDir::new("provenance");
    let path = dir.path().join("prov.json");
    fs::write(&path, b"{\"a\":1,\"a\":2}").expect("write");
    assert!(matches!(
        metadata::load_provenance(&path),
        Err(StarsError::InvalidProvenance { .. })
    ));
    fs::write(&path, b"[]").expect("write array");
    assert!(matches!(
        metadata::load_provenance(&path),
        Err(StarsError::InvalidProvenance { .. })
    ));
    fs::write(&path, b"{\"a\":1}").expect("write object");
    assert!(metadata::load_provenance(&path).is_ok());
    let huge = vec![b' '; 1024 * 1024 + 1];
    fs::write(&path, huge).expect("write huge");
    assert!(matches!(
        metadata::load_provenance(&path),
        Err(StarsError::ProvenanceTooLarge { .. })
    ));
}

#[cfg(unix)]
#[test]
fn fetch_star_script_query_validation_offline() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("repo root");
    let script = repo_root.join("scripts").join("fetch-star-catalog.sh");
    assert!(script.is_file(), "missing {}", script.display());
    let dir = TempDir::new("fetch-query");
    let dest = dir.path().join("cache");
    let query_path = dir.path().join("query.sql");
    let run = |query: &str| -> Result<String, String> {
        fs::write(&query_path, query).expect("write query");
        let output = std::process::Command::new("bash")
            .arg(&script)
            .arg("--dry-run")
            .arg("--gaia-query")
            .arg(&query_path)
            .arg("--dest")
            .arg(&dest)
            .env("OCTANT_GAIA_MAX_ROWS", "100")
            .output()
            .expect("run fetch script");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if output.status.success() {
            Ok(stdout)
        } else {
            Err(format!("stdout: {stdout}\nstderr: {stderr}"))
        }
    };

    let valid = "SELECT TOP 5 source_id, ra, dec FROM gaiadr3.gaia_source WHERE parallax > 0";
    let ok = run(valid).expect("valid query");
    assert!(ok.contains("dry-run: gaia tap-query"), "{ok}");
    run(&format!("{valid};")).expect("trailing semicolon");
    run(&format!(
        "-- leading comment with SELECT and TOP 9\n/* TOP 8 */\n{valid} -- trailing TOP 7"
    ))
    .expect("comments around real query");
    run("SELECT TOP 5 'TOP 6; --' AS label, source_id FROM gaiadr3.gaia_source;")
        .expect("literal with SQL-looking tokens");
    run("SELECT TOP 5 source_id FROM gaiadr3.gaia_source WHERE name = 'it''s TOP 6'")
        .expect("escaped quote inside literal");

    let rejected = [
        "SELECT source_id FROM gaiadr3.gaia_source -- TOP 5",
        "SELECT source_id FROM gaiadr3.gaia_source /* TOP 5 */",
        "SELECT 'TOP 5' FROM gaiadr3.gaia_source",
        "SELECT source_id FROM gaiadr3.gaia_source WHERE name = 'it''s TOP 5'",
        "SELECT TOP 5 source_id FROM gaiadr3.gaia_source TOP 6",
        "SELECT TOP 0 source_id FROM gaiadr3.gaia_source",
        "SELECT TOP 101 source_id FROM gaiadr3.gaia_source",
        "SELECT TOP 5d source_id FROM gaiadr3.gaia_source",
        "SELECT TOP 5.0 source_id FROM gaiadr3.gaia_source",
        "SELECT TOP 5 source_id FROM gaiadr3.gaia_source; DELETE FROM x",
        "SELECT TOP 5 source_id FROM gaiadr3.gaia_source UNION SELECT source_id FROM x",
        "SELECT TOP 5 /* unterminated comment FROM gaiadr3.gaia_source",
        "SELECT TOP 5 'unterminated literal FROM gaiadr3.gaia_source",
        "SELECT source_id, (SELECT TOP 5 source_id FROM x) FROM gaiadr3.gaia_source",
        "TOP 5 FROM gaiadr3.gaia_source",
        "/* SELECT TOP 5 */",
        "",
    ];
    for query in rejected {
        let result = run(query);
        assert!(result.is_err(), "query unexpectedly accepted: {query:?}");
    }
}

#[test]
fn file_reading_limits_and_symlink_rejection() {
    let dir = TempDir::new("read");
    let file = dir.path().join("data.bin");
    fs::write(&file, b"1234").expect("write");
    assert_eq!(
        crate::stars::read_regular_file(&file, 4).expect("read"),
        b"1234"
    );
    assert!(matches!(
        crate::stars::read_regular_file(&file, 3),
        Err(StarsError::InputTooLarge { .. })
    ));
    #[cfg(unix)]
    {
        let link = dir.path().join("link.bin");
        std::os::unix::fs::symlink(&file, &link).expect("symlink");
        assert!(matches!(
            crate::stars::read_regular_file(&link, 1024),
            Err(StarsError::NotRegularFile { .. })
        ));
    }
}

#[test]
fn guard_output_path_rejects_repository_and_git() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root");
    let data_out = repo_root.join("data").join("stars-guard.octant");
    assert!(crate::stars::guard_output_path(&data_out).is_err());
    let dist_out = repo_root.join("dist").join("stars-guard.octant");
    assert!(crate::stars::guard_output_path(&dist_out).is_err());
    let inside_repo = repo_root.join("stars-guard.octant");
    assert!(crate::stars::guard_output_path(&inside_repo).is_err());

    let dir = TempDir::new("guard");
    let allowed = dir.path().join("ok.octant");
    assert!(crate::stars::guard_output_path(&allowed).is_ok());

    let fake_repo = dir.path().join("repo");
    fs::create_dir_all(fake_repo.join(".git")).expect("fake git");
    let rejected = fake_repo.join("out.octant");
    assert!(crate::stars::guard_output_path(&rejected).is_err());

    let data_component = Path::new("/var/tmp/octant-guard-nonexistent/data/out.octant");
    assert!(crate::stars::guard_output_path(data_component).is_err());
    let crate_component = Path::new("/var/tmp/octant-guard-nonexistent/.crate/out.octant");
    assert!(crate::stars::guard_output_path(crate_component).is_err());
}

#[test]
fn guard_output_path_rejects_symlink_escapes() {
    let dir = TempDir::new("guard-symlink-escape");
    let repo = dir.path().join("repo");
    fs::create_dir_all(repo.join(".git")).expect("fake git");
    fs::create_dir_all(repo.join("sub")).expect("repo subdir");
    let data = dir.path().join("data");
    fs::create_dir_all(&data).expect("data dir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let repo_link = dir.path().join("alias-repo");
        symlink(repo.join("sub"), &repo_link).expect("repo symlink");
        assert!(
            crate::stars::guard_output_path(&repo_link.join("out.octant")).is_err(),
            "symlink to a git subdirectory must be rejected"
        );
        assert!(
            crate::stars::guard_output_path(&repo_link.join("missing/sub/out.octant")).is_err(),
            "non-existing output below a symlink to git must be rejected"
        );
        let data_link = dir.path().join("alias-data");
        symlink(&data, &data_link).expect("data symlink");
        assert!(
            crate::stars::guard_output_path(&data_link.join("out.octant")).is_err(),
            "symlink to a data directory must be rejected"
        );
        assert!(
            crate::stars::guard_output_path(&data_link.join("missing/out.octant")).is_err(),
            "non-existing output below a symlink to data must be rejected"
        );
        let chain = dir.path().join("alias-chain");
        symlink(&data_link, &chain).expect("chained symlink");
        assert!(crate::stars::guard_output_path(&chain.join("out.octant")).is_err());
    }
    let allowed = dir.path().join("ok.octant");
    assert!(crate::stars::guard_output_path(&allowed).is_ok());
    assert!(crate::stars::guard_output_path(Path::new("/tmp/octant-guard-ok.octant")).is_ok());
}

#[test]
fn convert_cli_end_to_end_and_determinism() {
    let dir = TempDir::new("convert");
    let hip_path = dir.path().join("hip2.dat");
    let gaia_path = dir.path().join("gaia.csv");
    let provenance_path = dir.path().join("provenance.json");
    let out_a = dir.path().join("a.octant");
    let out_b = dir.path().join("b.octant");
    let hip_data = format!("{}\n{}\n", sirius_line(), vega_line());
    let gaia_data = format!("{GAIA_HEADER}\n{GAIA_INCOMPLETE_ROW}\n{GAIA_SIRIUS_ROW}\n");
    fs::write(&hip_path, hip_data.as_bytes()).expect("write hip");
    fs::write(&gaia_path, gaia_data.as_bytes()).expect("write gaia");
    let hip_sha = crate::stars::sha256_hex(&sha256::hash(hip_data.as_bytes()));
    let gaia_sha = crate::stars::sha256_hex(&sha256::hash(gaia_data.as_bytes()));
    fs::write(
        &provenance_path,
        format!(
            r#"{{"schema":1,"format":"octant-v6/stars-fetch","fetched_at":"2026-12-22T00:00:00Z","license":"test","sources":{{"hipparcos2":{{"sha256":"{hip_sha}","transport":"https","tls_verified":true,"tls_mode":"https: curl default CA (no -k)","user_agent":"octant/1.0.0"}},"gaia":{{"sha256":"{gaia_sha}","transport":"local-file","tls_verified":"n/a","tls_mode":"n/a (local file)","user_agent":"n/a (local file)"}}}}}}"#
        ),
    )
    .expect("write provenance");

    let run_convert = |out: &Path| {
        crate::stars::run_cli(&[
            "convert".to_string(),
            "--hipparcos".to_string(),
            hip_path.display().to_string(),
            "--gaia".to_string(),
            gaia_path.display().to_string(),
            "--provenance".to_string(),
            provenance_path.display().to_string(),
            "--out".to_string(),
            out.display().to_string(),
        ])
    };
    let report_a = run_convert(&out_a).expect("convert a");
    assert!(report_a.contains("entries: 3"));
    assert!(report_a.contains("hipparcos=2"));
    assert!(report_a.contains("gaia=1"));
    assert!(report_a.contains("skipped_incomplete=1"));
    assert!(report_a.contains("named=2"));
    assert!(report_a.contains("rv=0"));
    let bytes_a = fs::read(&out_a).expect("read a");
    let _report_b = run_convert(&out_b).expect("convert b");
    let bytes_b = fs::read(&out_b).expect("read b");
    assert_eq!(bytes_a, bytes_b);

    let report = check::verify_container(&bytes_a).expect("verify");
    assert_eq!(report.payload.entry_count, 3);
    assert_eq!(report.payload.hipparcos_entries, 2);
    assert_eq!(report.payload.gaia_entries, 1);
    assert_eq!(report.payload.named_entries, 2);
    let metadata_value = json::parse(report.metadata.expect("metadata")).expect("parse metadata");
    assert_eq!(
        metadata_value
            .get("fetched_at")
            .and_then(json::Value::as_str),
        Some("2026-12-22T00:00:00Z")
    );
    let upstream = metadata_value
        .get("upstream_sha256")
        .and_then(json::Value::as_array)
        .expect("upstream array");
    assert_eq!(upstream.len(), 2);
    assert_eq!(upstream[0].as_str(), Some(hip_sha.as_str()));
    assert_eq!(upstream[1].as_str(), Some(gaia_sha.as_str()));
    let embedded_sources = metadata_value
        .get("provenance")
        .and_then(|value| value.get("sources"))
        .expect("embedded provenance sources");
    let hip_prov = embedded_sources
        .get("hipparcos2")
        .expect("hipparcos provenance");
    assert!(matches!(
        hip_prov.get("tls_verified"),
        Some(json::Value::Bool(true))
    ));
    assert_eq!(
        hip_prov.get("user_agent").and_then(json::Value::as_str),
        Some("octant/1.0.0")
    );
    let gaia_prov = embedded_sources.get("gaia").expect("gaia provenance");
    assert_eq!(
        gaia_prov.get("tls_verified").and_then(json::Value::as_str),
        Some("n/a")
    );
    assert_eq!(
        gaia_prov.get("transport").and_then(json::Value::as_str),
        Some("local-file")
    );

    let check_report = crate::stars::run_cli(&[
        "check".to_string(),
        "--in".to_string(),
        out_a.display().to_string(),
    ])
    .expect("check cli");
    assert!(check_report.contains("status: OK"));
    assert!(check_report.contains("entries: 3"));
    assert!(check_report.contains("kind: v6 container"));

    let inspect_text = crate::stars::run_cli(&[
        "inspect".to_string(),
        "--in".to_string(),
        out_a.display().to_string(),
        "--id".to_string(),
        "32349".to_string(),
    ])
    .expect("inspect text");
    assert!(inspect_text.contains("entries: 3"));
    assert!(inspect_text.contains("name: \"HIP 32349\""));
    assert!(inspect_text.contains("record 32349:"));
    let inspect_json = crate::stars::run_cli(&[
        "inspect".to_string(),
        "--in".to_string(),
        out_a.display().to_string(),
        "--id".to_string(),
        "32349".to_string(),
        "--json".to_string(),
    ])
    .expect("inspect json");
    let parsed_json = json::parse(inspect_json.as_bytes()).expect("inspect json parse");
    assert_eq!(
        parsed_json
            .get("star_catalog")
            .and_then(|value| value.get("entries"))
            .and_then(|value| match value {
                json::Value::Number(raw) => raw.parse::<u64>().ok(),
                _ => None,
            }),
        Some(3)
    );
    let missing = crate::stars::run_cli(&[
        "inspect".to_string(),
        "--in".to_string(),
        out_a.display().to_string(),
        "--id".to_string(),
        "1".to_string(),
    ])
    .expect("inspect missing");
    assert!(missing.contains("not found"));

    // Provenance hash mismatch must reject conversion.
    let bad_provenance = dir.path().join("bad.json");
    fs::write(
        &bad_provenance,
        format!(
            r#"{{"sources":{{"hipparcos2":{{"sha256":"{}"}}}}}}"#,
            "00".repeat(32)
        ),
    )
    .expect("write bad provenance");
    let bad_out = dir.path().join("bad.octant");
    let error = crate::stars::run_cli(&[
        "convert".to_string(),
        "--hipparcos".to_string(),
        hip_path.display().to_string(),
        "--provenance".to_string(),
        bad_provenance.display().to_string(),
        "--out".to_string(),
        bad_out.display().to_string(),
    ])
    .expect_err("provenance mismatch");
    assert!(error.contains("provenance mismatch"), "{error}");
    assert!(!bad_out.exists());

    // Guard must reject an output inside the repository and leave no file.
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("repo");
    let rejected = repo_root.join("data").join("stars-guard-cli.octant");
    let error = crate::stars::run_cli(&[
        "convert".to_string(),
        "--hipparcos".to_string(),
        hip_path.display().to_string(),
        "--out".to_string(),
        rejected.display().to_string(),
    ])
    .expect_err("guard");
    assert!(error.contains("refusing to write"), "{error}");
    assert!(!rejected.exists());

    // Raw payload and raw aux bank check auto-detection.
    let payload = writer::build_payload(&sample_records())
        .expect("payload")
        .payload;
    let raw_payload_path = dir.path().join("raw.octstr1");
    fs::write(&raw_payload_path, &payload).expect("write raw payload");
    let raw_report = crate::stars::run_cli(&[
        "check".to_string(),
        "--in".to_string(),
        raw_payload_path.display().to_string(),
    ])
    .expect("raw payload check");
    assert!(raw_report.contains("raw OCTSTR1 payload"));
    let bank = writer::build_bank(&sample_records()).expect("bank").bank;
    let raw_bank_path = dir.path().join("raw.octaux1");
    fs::write(&raw_bank_path, &bank).expect("write raw bank");
    let raw_bank_report = crate::stars::run_cli(&[
        "check".to_string(),
        "--in".to_string(),
        raw_bank_path.display().to_string(),
    ])
    .expect("raw bank check");
    assert!(raw_bank_report.contains("raw OCTAUX1 star bank"));

    let error = crate::stars::run_cli(&[
        "check".to_string(),
        "--in".to_string(),
        dir.path().join("missing.octant").display().to_string(),
    ])
    .expect_err("missing file");
    assert!(!error.is_empty());
}

#[test]
fn atomic_write_failure_preserves_output_and_cleans_temp() {
    let dir = TempDir::new("atomic");
    let container = minimal_container(
        r#"{"format_version":6,"term_schema":9,"generator":"test","star_catalog":{"format":"octant-v6/stars","bank":"OCTSTR1","schema":1}}"#,
    );
    let out = dir.path().join("out.octant");
    fs::write(&out, b"old").expect("write old");
    let error =
        writer::write_atomic_verified(&out, &container.bytes, [0_u8; 32]).expect_err("wrong sha");
    assert!(matches!(error, StarsError::ContainerBuild { .. }));
    assert_eq!(fs::read(&out).expect("read old"), b"old");
    let names: Vec<String> = fs::read_dir(dir.path())
        .expect("readdir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    assert!(!names.iter().any(|name| name.contains(".tmp")), "{names:?}");
    writer::write_atomic_verified(&out, &container.bytes, container.file_sha256)
        .expect("atomic write");
    assert_eq!(fs::read(&out).expect("read new"), container.bytes);
}

#[test]
fn payload_mutations_are_rejected() {
    let records = named_records();
    let baseline = writer::build_payload(&records).expect("payload");
    assert!(check::verify_payload(&baseline.payload).is_ok());
    let starts = column_starts(records.len());
    let n = records.len();

    let mut mutations: Vec<(&str, Vec<u8>)> = Vec::new();
    let mut push = |name: &'static str, mutate: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = baseline.payload.clone();
        mutate(&mut bytes);
        mutations.push((name, bytes));
    };
    push("payload magic", &|bytes| bytes[0] ^= 0xff);
    push("payload version", &|bytes| bytes[8] = 2);
    push("payload header_len", &|bytes| bytes[10] = 127);
    push("payload flags", &|bytes| bytes[12] = 1);
    push("representation", &|bytes| bytes[16] = 2);
    push("frame", &|bytes| bytes[18] = 2);
    push("time_scale", &|bytes| bytes[20] = 2);
    push("epoch_encoding", &|bytes| bytes[22] = 2);
    push("reserved0", &|bytes| bytes[28] = 1);
    push("header reserved", &|bytes| bytes[100] = 1);
    push("entry_count zero", &|bytes| {
        bytes[24..28].copy_from_slice(&0_u32.to_le_bytes())
    });
    push("entry_count max+1", &|bytes| {
        bytes[24..28].copy_from_slice(&(MAX_STAR_ENTRIES as u32 + 1).to_le_bytes())
    });
    push("astrometry_off", &|bytes| bytes[32] = 0x88);
    push("astrometry_len", &|bytes| {
        let value = u64::from_le_bytes(bytes[40..48].try_into().expect("len"));
        bytes[40..48].copy_from_slice(&(value + 64).to_le_bytes());
    });
    let gap_start = starts[9] + n;
    let gap_end = starts[10];
    if gap_start < gap_end {
        push("column gap padding", &|bytes| bytes[gap_start] = 1);
    }
    let astro_end = starts[12] + 2 * n;
    let astro_len =
        u64::from_le_bytes(baseline.payload[40..48].try_into().expect("astro len")) as usize;
    if astro_end < 128 + astro_len {
        push("astrometry tail padding", &|bytes| {
            bytes[128 + astro_len - 1] = 1;
        });
    }
    push("name_pool_off bad", &|bytes| {
        bytes[48..56].copy_from_slice(&128_u64.to_le_bytes())
    });
    push("name_pool_len bad", &|bytes| {
        let value = u64::from_le_bytes(bytes[56..64].try_into().expect("pool len"));
        bytes[56..64].copy_from_slice(&(value - 1).to_le_bytes());
    });
    push("name_pool_len too large", &|bytes| {
        bytes[56..64].copy_from_slice(&(MAX_STAR_NAME_POOL_BYTES as u64 + 1).to_le_bytes())
    });
    push("trailing byte", &|bytes| bytes.push(0));
    push("truncated payload", &|bytes| {
        bytes.pop();
    });
    push("epoch min sec nonfinite", &|bytes| {
        write_record_f64(bytes, 72, f64::NAN)
    });
    push("epoch max sec nonfinite", &|bytes| {
        write_record_f64(bytes, 80, f64::INFINITY)
    });
    push("epoch min day range", &|bytes| {
        bytes[64..68].copy_from_slice(&(crate::stars::MIN_STAR_EPOCH_DAY - 1).to_le_bytes())
    });
    push("epoch min > max", &|bytes| {
        bytes[64..68].copy_from_slice(&(EPOCH_J2016_0.day).to_le_bytes());
    });
    push("source_id zero", &|bytes| {
        bytes[starts[0]..starts[0] + 8].copy_from_slice(&0_u64.to_le_bytes())
    });
    push("source_id duplicate", &|bytes| {
        let first = u64::from_le_bytes(bytes[starts[0]..starts[0] + 8].try_into().expect("id"));
        let second = starts[0] + 8;
        bytes[second..second + 8].copy_from_slice(&first.to_le_bytes());
    });
    push("source_id unsorted", &|bytes| {
        let offset = starts[0];
        let first = u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("id"));
        let second_offset = offset + 8;
        let second = u64::from_le_bytes(
            bytes[second_offset..second_offset + 8]
                .try_into()
                .expect("id"),
        );
        bytes[offset..offset + 8].copy_from_slice(&second.to_le_bytes());
        bytes[second_offset..second_offset + 8].copy_from_slice(&first.to_le_bytes());
    });
    push("ra negative", &|bytes| {
        write_record_f64(bytes, starts[1], -0.1)
    });
    push("ra tau", &|bytes| write_record_f64(bytes, starts[1], TAU));
    push("dec out of range", &|bytes| {
        write_record_f64(bytes, starts[2], 1.6)
    });
    push("pm out of range", &|bytes| {
        write_record_f64(bytes, starts[3], MAX_ABS_PM_RAD_PER_YEAR * 2.0)
    });
    push("parallax out of range", &|bytes| {
        write_record_f64(bytes, starts[5], 1.0e5)
    });
    push("rv out of range", &|bytes| {
        write_record_f64(bytes, starts[6], MAX_ABS_RV_KM_PER_S * 2.0)
    });
    push("rv without flag", &|bytes| {
        let index = 1_usize;
        let flags = starts[9] + index;
        bytes[flags] &= !STAR_FLAG_HAS_RV;
    });
    push("flags unknown", &|bytes| {
        bytes[starts[9]] |= 0x10;
    });
    push("catalog kind 3", &|bytes| {
        let flags = starts[9];
        bytes[flags] = (bytes[flags] & !0x0c) | 0x0c;
    });
    push("reserved_u16", &|bytes| {
        bytes[starts[12]] = 1;
    });
    push("flags nonfinite ra", &|bytes| {
        write_record_f64(bytes, starts[1], f64::NAN)
    });
    push("flags nonfinite dec", &|bytes| {
        write_record_f64(bytes, starts[2], f64::INFINITY)
    });
    push("flags nonfinite pmra", &|bytes| {
        write_record_f64(bytes, starts[3], f64::NEG_INFINITY)
    });
    push("flags nonfinite pmdec", &|bytes| {
        write_record_f64(bytes, starts[4], f64::NAN)
    });
    push("flags nonfinite parallax", &|bytes| {
        write_record_f64(bytes, starts[5], f64::NAN)
    });
    push("flags nonfinite rv", &|bytes| {
        write_record_f64(bytes, starts[6], f64::INFINITY)
    });
    push("flags nonfinite epoch_sec", &|bytes| {
        write_record_f64(bytes, starts[8], f64::NAN)
    });
    let name_off_offset = starts[10];
    let name_len_offset = starts[11];
    push("name_len zero", &|bytes| {
        bytes[name_len_offset..name_len_offset + 2].copy_from_slice(&0_u16.to_le_bytes())
    });
    push("name_len 257", &|bytes| {
        bytes[name_len_offset..name_len_offset + 2].copy_from_slice(&257_u16.to_le_bytes())
    });
    push("name_off wrong", &|bytes| {
        bytes[name_off_offset..name_off_offset + 4].copy_from_slice(&1_u32.to_le_bytes())
    });
    let name_pool_off = baseline.name_pool_off as usize;
    push("name invalid utf8", &|bytes| {
        bytes[name_pool_off] = 0xff;
    });
    push("name control char", &|bytes| {
        bytes[name_pool_off] = b'\n';
    });
    push("name pool mismatch", &|bytes| {
        // Keep the first name valid but shrink the declared pool by one byte
        // while also shrinking the payload to keep the length check satisfied.
        let value = u64::from_le_bytes(bytes[56..64].try_into().expect("pool len"));
        bytes[56..64].copy_from_slice(&(value - 1).to_le_bytes());
        bytes.pop();
    });

    for (name, bytes) in mutations {
        let result = catch_unwind(AssertUnwindSafe(|| check::verify_payload(&bytes)));
        assert!(result.is_ok(), "mutation '{name}' panicked");
        assert!(
            result.expect("no panic").is_err(),
            "mutation '{name}' was accepted"
        );
    }
    // Specific typed errors.
    let mut nonfinite = baseline.payload.clone();
    write_record_f64(&mut nonfinite, starts[1], f64::NAN);
    assert_eq!(
        check::verify_payload(&nonfinite).expect_err("nan"),
        CheckError::NonFinite {
            row: 0,
            field: "ra_rad"
        }
    );
    let mut header_nan = baseline.payload.clone();
    write_record_f64(&mut header_nan, 72, f64::NAN);
    assert_eq!(
        check::verify_payload(&header_nan).expect_err("header nan"),
        CheckError::NonFinite {
            row: 0,
            field: "epoch_min_sec"
        }
    );
}

#[test]
fn aux_bank_and_container_mutations_are_rejected() {
    let records = sample_records();
    let metadata = r#"{"format_version":6,"term_schema":9,"generator":"test","star_catalog":{"format":"octant-v6/stars","bank":"OCTSTR1","schema":1}}"#;
    let container = writer::build_container(&records, metadata).expect("container");
    let baseline = container.bytes.clone();
    let report = check::verify_container(&baseline).expect("baseline");
    let bank_offset = 256_usize;
    let aux_payload_len = u64::from_le_bytes(
        baseline[bank_offset + 40..bank_offset + 48]
            .try_into()
            .expect("data len"),
    ) as usize;
    let metadata_offset = report.metadata_offset as usize;
    let metadata_len = report.metadata_len as usize;

    let test = |name: &str, mutate: &dyn Fn(&mut Vec<u8>), refresh: bool| {
        let mut bytes = baseline.clone();
        mutate(&mut bytes);
        if refresh {
            refresh_checksums(&mut bytes);
        }
        assert!(
            check::verify_container(&bytes).is_err(),
            "mutation '{name}' was accepted"
        );
    };
    test("container magic", &|b| b[0] ^= 0xff, false);
    test("container version", &|b| b[8] = 5, false);
    test("container flags", &|b| b[16] |= 0x80, false);
    test("container checksum", &|b| b[200] ^= 1, false);
    test("payload root", &|b| b[56] ^= 1, false);
    test(
        "truncated container",
        &|b| {
            b.pop();
        },
        false,
    );
    test("section term_schema", &|b| b[128 + 8] = 8, true);
    test("section bank_kind", &|b| b[128 + 10] = 2, true);
    test("section series_id", &|b| b[128 + 64] = 4, true);
    test("section bank_mode", &|b| b[128 + 68] = 3, true);
    test("section coordinate_system", &|b| b[128 + 3] = 1, true);
    test("section reserved", &|b| b[128 + 76] = 1, true);
    test(
        "section validity",
        &|b| {
            let value = u64::from_le_bytes(b[128 + 16..128 + 24].try_into().expect("jd"));
            let changed = f64::from_le_bytes(value.to_le_bytes()) + 1.0;
            b[128 + 16..128 + 24].copy_from_slice(&changed.to_le_bytes());
        },
        true,
    );
    test("aux magic", &|b| b[bank_offset] ^= 0xff, true);
    test("aux version", &|b| b[bank_offset + 8] = 2, true);
    test("aux aux_kind", &|b| b[bank_offset + 14] = 3, true);
    test("aux schema", &|b| b[bank_offset + 16] = 2, true);
    test("aux flags", &|b| b[bank_offset + 18] = 1, true);
    test(
        "aux row_count",
        &|b| {
            let value =
                u32::from_le_bytes(b[bank_offset + 20..bank_offset + 24].try_into().expect("n"));
            b[bank_offset + 20..bank_offset + 24].copy_from_slice(&(value + 1).to_le_bytes());
        },
        true,
    );
    test("aux bank_len", &|b| b[bank_offset + 24] ^= 1, true);
    test("aux data_off", &|b| b[bank_offset + 32] = 120, true);
    test("aux data_len", &|b| b[bank_offset + 40] ^= 1, true);
    test(
        "aux index",
        &|b| {
            let len = b.len();
            let offset = len - 64;
            b[bank_offset + 48..bank_offset + 56].copy_from_slice(&(offset as u64).to_le_bytes());
            b[bank_offset + 56..bank_offset + 64].copy_from_slice(&8_u64.to_le_bytes());
        },
        true,
    );
    test("aux required_features", &|b| b[bank_offset + 80] = 1, true);
    test("aux reserved", &|b| b[bank_offset + 88] = 1, true);
    test(
        "aux tail padding",
        &|b| {
            let tail = bank_offset + 128 + aux_payload_len;
            let end = bank_offset
                + b[bank_offset + 24..bank_offset + 32]
                    .try_into()
                    .map(u64::from_le_bytes)
                    .unwrap_or(0) as usize;
            if tail < end {
                b[tail] = 1;
            }
        },
        true,
    );
    test(
        "payload inside container",
        &|b| {
            b[bank_offset + 128] ^= 0xff;
        },
        true,
    );
    test(
        "metadata invalid json",
        &|b| {
            if metadata_len > 0 {
                b[metadata_offset] = b'!';
            }
        },
        true,
    );
    test(
        "container tail padding",
        &|b| b[baseline.len() - 1] = 1,
        false,
    );

    // Metadata bigger than 1 MiB is rejected by the writer and checker.
    let huge_metadata = format!("{{\"x\":\"{}\"}}", "a".repeat(1024 * 1024));
    assert!(matches!(
        writer::build_container(&records, &huge_metadata),
        Err(StarsError::MetadataTooLarge { .. })
    ));
    assert!(matches!(
        writer::build_container(&records, "[]"),
        Err(StarsError::InvalidMetadata { .. })
    ));

    // Raw aux bank mutations.
    let bank = writer::build_bank(&records).expect("bank").bank;
    let check_raw_aux = |bytes: &[u8]| check::verify_raw_aux_bank(bytes).is_err();
    let mut bad = bank.clone();
    bad[14] = 3;
    assert!(check_raw_aux(&bad));
    let mut bad = bank.clone();
    bad.push(0);
    assert!(check_raw_aux(&bad));
    let mut bad = bank.clone();
    bad[100] = 1;
    assert!(check_raw_aux(&bad));
    let mut bad = bank.clone();
    let last = bad.len() - 1;
    bad[last] = 1;
    assert!(check_raw_aux(&bad));

    // Random mutations must never panic.
    let mut state = 0xdead_beef_cafe_babe_u64;
    for _ in 0..64 {
        let mut bytes = baseline.clone();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let index = (state as usize) % bytes.len();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes[index] ^= (state & 0xff) as u8;
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                let _ = check::verify_container(&bytes);
            }))
            .is_ok()
        );
    }
}

#[test]
fn env_gated_real_hipparcos() {
    let path = std::env::var_os("OCTANT_HIPPARCOS_DAT")
        .or_else(|| std::env::var_os("OCTANT_HIPPARCOS_FILE"));
    let Some(path) = path else {
        return;
    };
    let bytes = fs::read(&path).expect("read real hip2.dat");
    let digest = crate::stars::sha256_hex(&sha256::hash(&bytes));
    assert_eq!(
        digest,
        "c45d6325bd59dd691764af173a9702e543804a2b6c1d9fea59210e8332e50a4a"
    );
    let records = hipparcos::parse(&bytes, true).expect("parse full hipparcos");
    assert_eq!(records.len(), 117_955);
    let first = records.first().expect("first");
    assert_eq!(first.source_id, 1);
    let last = records.last().expect("last");
    assert_eq!(last.source_id, 120_404);
    let sirius = records
        .iter()
        .find(|record| record.source_id == 32349)
        .expect("sirius");
    assert_eq!(sirius.ra_rad, 1.7678185359);
    assert_eq!(sirius.dec_rad, -0.2916993748);
    assert_eq!(sirius.parallax_arcsec, 0.37921);
    assert_close(
        sirius.pm_ra_cosdec_rad_per_year,
        -2.6471311802261773e-6,
        1e-14,
    );
    assert_close(sirius.pm_dec_rad_per_year, -5.929610689546401e-6, 1e-14);
    assert_eq!(sirius.name.as_deref(), Some("HIP 32349"));
    let vega = records
        .iter()
        .find(|record| record.source_id == 91262)
        .expect("vega");
    assert_eq!(vega.ra_rad, 4.8735545728);
    assert_eq!(vega.dec_rad, 0.6768909262);
    assert_eq!(vega.parallax_arcsec, 130.23 / 1000.0);
    assert_eq!(vega.name.as_deref(), Some("HIP 91262"));
    let payload = writer::build_payload(&records).expect("full payload");
    assert_eq!(payload.entry_count, 117_955);
    let view = check::verify_payload(&payload.payload).expect("verify full payload");
    assert_eq!(view.entry_count, 117_955);
    assert_eq!(view.hipparcos_entries, 117_955);
    assert_eq!(view.named_entries, 117_955);
    assert_eq!(view.rv_entries, 0);
    let metadata = r#"{"format_version":6,"term_schema":9,"generator":"test","star_catalog":{"format":"octant-v6/stars","bank":"OCTSTR1","schema":1}}"#;
    let container = writer::build_container(&records, metadata).expect("full container");
    let report = check::verify_container(&container.bytes).expect("verify full container");
    assert_eq!(report.payload.entry_count, 117_955);
}

#[test]
fn env_gated_real_gaia_csv() {
    let Some(path) = std::env::var_os("OCTANT_GAIA_CSV") else {
        return;
    };
    let bytes = fs::read(&path).expect("read real gaia csv");
    let parsed = gaia::parse(&bytes, &GaiaOptions::default()).expect("parse gaia");
    assert!(!parsed.records.is_empty());
    let sirius = parsed
        .records
        .iter()
        .find(|record| record.source_id == 2_947_050_466_531_873_024)
        .expect("sirius row");
    assert_eq!(sirius.ra_rad, 1.7677851035758358);
    assert_eq!(sirius.dec_rad, -0.2918353265829168);
    assert_eq!(sirius.parallax_arcsec, 0.374489588528761);
    assert_close(
        sirius.pm_ra_cosdec_rad_per_year,
        -2.237756958776532e-6,
        1e-14,
    );
    assert_close(sirius.pm_dec_rad_per_year, -4.433716238562344e-6, 1e-14);
    assert_eq!(sirius.ref_epoch, EPOCH_J2016_0);
    assert_eq!(sirius.flags, STAR_CATALOG_GAIA);
    assert_eq!(sirius.radial_velocity_km_per_s, 0.0);
    assert!(parsed.skipped_incomplete >= 1);
    let strict = GaiaOptions {
        strict: true,
        ..GaiaOptions::default()
    };
    assert!(matches!(
        gaia::parse(&bytes, &strict),
        Err(StarsError::MissingAstrometry { .. })
    ));
}

#[test]
fn cli_help_and_errors() {
    let help = crate::stars::run_cli(&["--help".to_string()]).expect("help");
    assert!(help.contains("inspect"));
    assert!(help.contains("convert"));
    assert!(help.contains("check"));
    assert!(crate::stars::run_cli(&[]).is_err());
    assert!(crate::stars::run_cli(&["bogus".to_string()]).is_err());
    assert!(crate::stars::run_cli(&["convert".to_string()]).is_err());
    assert!(
        crate::stars::run_cli(&[
            "convert".to_string(),
            "--hipparcos".to_string(),
            "x".to_string(),
        ])
        .is_err()
    );
    assert!(crate::stars::run_cli(&["check".to_string(),]).is_err());
    assert!(crate::stars::run_cli(&["inspect".to_string(),]).is_err());
    assert!(
        crate::stars::run_cli(&[
            "convert".to_string(),
            "--hipparcos".to_string(),
            "x".to_string(),
            "--gaia-delimiter".to_string(),
            "xml".to_string(),
            "--out".to_string(),
            "/tmp/never-written.octant".to_string(),
        ])
        .is_err()
    );
}
