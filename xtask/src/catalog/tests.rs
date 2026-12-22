//! Synthetic and fixture tests for the small-body catalog pipeline.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::catalog::json::{self, Value};
use crate::catalog::model::{
    CatalogBuilder, Draft, Elements, build_metadata, decode_packed_epoch, normalize_key,
};
use crate::catalog::mpcorb;
use crate::catalog::reader::{self, ResolveError};
use crate::catalog::sbdb;
use crate::catalog::writer;

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "octant-catalog-{}-{}-{}",
        std::process::id(),
        tag,
        id
    ));
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

fn put_field(line: &mut [u8], start: usize, end: usize, text: &str, right: bool) {
    let width = end - start;
    let padded = if right {
        format!("{text:>width$}")
    } else {
        format!("{text:<width$}")
    };
    let bytes = padded.as_bytes();
    let copy_len = bytes.len().min(width);
    line[start..start + copy_len].copy_from_slice(&bytes[..copy_len]);
}

#[allow(clippy::too_many_arguments)]
fn mpcorb_line(
    packed: &str,
    epoch: &str,
    mean_anomaly_deg: f64,
    peri_deg: f64,
    node_deg: f64,
    incl_deg: f64,
    e: f64,
    n_deg_day: f64,
    a_au: f64,
    u: char,
    readable: &str,
) -> String {
    let mut line = vec![b' '; 202];
    put_field(&mut line, 0, 7, packed, false);
    put_field(&mut line, 8, 13, "3.34", true);
    put_field(&mut line, 14, 19, "0.15", true);
    put_field(&mut line, 20, 25, epoch, true);
    put_field(&mut line, 25, 35, &format!("{mean_anomaly_deg:.5}"), true);
    put_field(&mut line, 37, 46, &format!("{peri_deg:.5}"), true);
    put_field(&mut line, 48, 57, &format!("{node_deg:.5}"), true);
    put_field(&mut line, 59, 68, &format!("{incl_deg:.5}"), true);
    put_field(&mut line, 70, 79, &format!("{e:.7}"), true);
    put_field(&mut line, 80, 91, &format!("{n_deg_day:.8}"), true);
    put_field(&mut line, 92, 103, &format!("{a_au:.7}"), true);
    line[105] = u as u8;
    put_field(&mut line, 166, 194, readable, false);
    String::from_utf8(line).expect("ascii line")
}

fn ceres_line() -> String {
    mpcorb_line(
        "00001  ",
        "K2669",
        274.41935,
        73.29420,
        80.24863,
        10.58803,
        0.0796923,
        0.21430445,
        2.7655526,
        '0',
        "(1) Ceres",
    )
}

fn eros_line() -> String {
    mpcorb_line(
        "00433  ",
        "K2669",
        96.0,
        178.9,
        304.3,
        10.829,
        0.2227,
        0.5599,
        1.458,
        '1',
        "(433) Eros",
    )
}

fn chiron_json_with_aliases() -> String {
    r#"{
      "object": {
        "spkid": "20002060",
        "des": "2060",
        "pdes": "2060",
        "fullname": "2060 Chiron (1977 UB)",
        "shortname": "2060 Chiron",
        "alt-des": "1977 UB",
        "aliases": ["95P", "95P/Chiron"],
        "orbit_class": {"code": "CEN", "name": "Centaur"},
        "kind": "an"
      },
      "orbit": {
        "epoch": "2461200.5",
        "condition_code": "0",
        "elements": [
          {"name": "e", "value": ".3797656311453571"},
          {"name": "a", "value": "13.68426760850124", "units": "au"},
          {"name": "i", "value": "6.930574468846328", "units": "deg"},
          {"name": "om", "value": "209.2961258613147", "units": "deg"},
          {"name": "w", "value": "339.2878326589729", "units": "deg"},
          {"name": "ma", "value": "216.7198966018106", "units": "deg"},
          {"name": "n", "value": ".0194702593257484", "units": "deg/d"}
        ]
      }
    }"#
    .to_string()
}

fn build_sample(provenance: Option<&Value>, source_date_epoch: Option<i64>) -> (Vec<u8>, String) {
    let mut builder = CatalogBuilder::new();
    let mut draft = Draft::new(20_000_001, Some(1)).expect("draft");
    draft.legacy_id = 2_000_001;
    draft.set_name("(1) Ceres").expect("name");
    draft.add_key("00001", 2, 60).expect("key");
    draft.add_key("1", 1, 75).expect("key");
    draft.add_key("(1) Ceres", 0, 100).expect("key");
    draft.add_key("Ceres", 0, 90).expect("key");
    draft.add_key("1 Ceres", 0, 90).expect("key");
    draft.add_id(20_000_001, 0, 100).expect("id");
    draft.add_id(2_000_001, 1, 90).expect("id");
    draft.add_id(1, 2, 80).expect("id");
    draft.elements = Some(Elements {
        epoch_jd_tt: decode_packed_epoch("K2669").expect("epoch"),
        semi_major_axis_au: 2.7655526,
        eccentricity: 0.0796923,
        inclination_rad: 10.58803_f64.to_radians(),
        ascending_node_rad: 80.24863_f64.to_radians(),
        arg_periapsis_rad: 73.2942_f64.to_radians(),
        mean_anomaly_rad: 274.41935_f64.to_radians(),
        mean_motion_rad_day: 0.21430445_f64.to_radians(),
    });
    builder.insert_mpcorb(draft).expect("insert");

    let value = json::parse(chiron_json_with_aliases().as_bytes()).expect("json");
    sbdb::parse_json_root(&value, &mut builder).expect("sbdb");
    let records = builder.finish().expect("finish");
    let metadata = build_metadata(
        provenance,
        source_date_epoch,
        true,
        true,
        records.len(),
        records.iter().map(|record| record.keys.len()).sum(),
        records.iter().map(|record| record.ids.len()).sum(),
        true,
        Some((2_461_200.5, 2_461_200.5)),
    )
    .expect("metadata");
    let output = writer::build(&records, &metadata).expect("build");
    (output.bytes, metadata)
}

#[test]
fn builds_verifies_and_resolves_chiron_and_asteroid() {
    let provenance = json::parse(
        br#"{
            "schema": 1,
            "source": "MPCORB + JPL SBDB",
            "license": "MPC/JPL fetch-only",
            "fetched_at": "2026-12-22T00:00:00Z",
            "sources": {
                "mpcorb": {"sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
                "sbdb": {"sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
            }
        }"#,
    )
    .expect("provenance");
    let (bytes, metadata) = build_sample(Some(&provenance), None);
    let view = reader::verify_bytes(&bytes).expect("verify");
    assert_eq!(view.entry_count(), 2);
    assert!(view.has_elements());
    assert_eq!(view.metadata(), Some(metadata.as_bytes()));
    assert!(metadata.contains("\"fetched_at\":\"2026-12-22T00:00:00Z\""));
    assert!(metadata.contains("aaaaaaaaaaaaaaaa"));
    assert!(metadata.contains("bbbbbbbbbbbbbbbb"));

    let chiron = view.resolve_name("Chiron").expect("resolve Chiron");
    assert_eq!(chiron.spk_id, 20_002_060);
    assert_eq!(chiron.legacy_id, 2_002_060);
    assert_eq!(chiron.orbit_class, 4);
    assert_eq!(chiron.condition_code, 0);
    assert_eq!(chiron.name, "2060 Chiron");
    let elements = chiron.elements.expect("chiron elements");
    assert!((elements.epoch_jd_tt - 2_461_200.5).abs() < 1e-6);
    assert!((elements.eccentricity - 0.3797656311453571).abs() < 1e-12);
    assert!((elements.inclination_rad - 6.930574468846328_f64.to_radians()).abs() < 1e-12);
    assert!((elements.mean_motion_rad_day - 0.0194702593257484_f64.to_radians()).abs() < 1e-12);

    for query in [
        "Chiron",
        "chiron",
        "95P",
        "95P/Chiron",
        "95p/chiron",
        "2060",
        "1977 UB",
        "2060 Chiron",
        "2060 Chiron (1977 UB)",
    ] {
        let entry = view
            .resolve_name(query)
            .unwrap_or_else(|error| panic!("{query}: {error:?}"));
        assert_eq!(entry.spk_id, 20_002_060, "query {query}");
    }
    for id in [20_002_060, 2_002_060, 2_060] {
        let entry = view.resolve_id(id).expect("resolve id");
        assert_eq!(entry.spk_id, 20_002_060);
    }
    let ceres = view.resolve_name("Ceres").expect("resolve Ceres");
    assert_eq!(ceres.spk_id, 20_000_001);
    assert_eq!(
        view.resolve_name("1 Ceres").expect("1 Ceres").spk_id,
        20_000_001
    );
    assert_eq!(
        view.resolve_name("(1) ceres").expect("(1) ceres").spk_id,
        20_000_001
    );
    assert_eq!(view.resolve_id(1).expect("MPC id 1").spk_id, 20_000_001);
    assert!(matches!(
        view.resolve_name("missing"),
        Err(ResolveError::NotFound)
    ));

    // Deterministic build: identical inputs produce identical bytes.
    let (bytes2, _) = build_sample(Some(&provenance), None);
    assert_eq!(bytes, bytes2);
    let (bytes3, _) = build_sample(None, Some(0));
    let view3 = reader::verify_bytes(&bytes3).expect("verify epoch fallback");
    let metadata3 = std::str::from_utf8(view3.metadata().expect("metadata")).expect("utf8");
    assert!(metadata3.contains("\"fetched_at\":\"1970-01-01T00:00:00Z\""));
    assert_eq!(bytes3, build_sample(None, Some(0)).0);
}

#[test]
fn writes_and_verifies_from_files_with_mpcorb_header_and_unnumbered_skip() {
    let dir = temp_dir("files");
    let mpcorb_path = dir.join("MPCORB.DAT");
    let unnumbered = mpcorb_line(
        "K26A00A", "K2669", 1.0, 2.0, 3.0, 4.0, 0.1, 0.2, 2.0, 'X', "",
    );
    let mpcorb_text = format!(
        "MINOR PLANET CENTER ORBIT DATABASE (MPCORB)\n\nheader line\nDes'n H G Epoch M Peri Node Incl e n a Reference\n----- ---------------- ----------------\n{ceres_line}\n\n{unnumbered}\n{eros_line}\n",
        ceres_line = ceres_line(),
        eros_line = eros_line()
    );
    std::fs::write(&mpcorb_path, mpcorb_text).expect("write mpcorb");
    let sbdb_path = dir.join("sbdb.json");
    let sbdb_text = format!("[{}]", chiron_json_with_aliases());
    std::fs::write(&sbdb_path, sbdb_text).expect("write sbdb");
    let provenance_path = dir.join("manifest.json");
    std::fs::write(
        &provenance_path,
        r#"{"schema":1,"source":"test","fetched_at":"2026-12-22T00:00:00Z"}"#,
    )
    .expect("write provenance");

    let mut builder = CatalogBuilder::new();
    mpcorb::parse_file(&mpcorb_path, &mut builder).expect("mpcorb");
    assert_eq!(builder.mpcorb_records, 2);
    assert_eq!(builder.mpcorb_unnumbered_skipped, 1);
    sbdb::parse_file(&sbdb_path, &mut builder).expect("sbdb");
    assert_eq!(builder.sbdb_records, 1);
    let records = builder.finish().expect("finish");
    let metadata =
        build_metadata(None, None, true, true, records.len(), 10, 9, true, None).expect("metadata");
    let output = writer::build(&records, &metadata).expect("build");
    let out_path = dir.join("small-bodies.octant");
    writer::write_atomic(&out_path, &output.bytes).expect("write container");
    let bytes = std::fs::read(&out_path).expect("read container");
    let view = reader::verify_bytes(&bytes).expect("verify file");
    assert_eq!(view.entry_count(), 3);
    assert_eq!(
        view.resolve_name("433 Eros").expect("Eros").spk_id,
        20_000_433
    );
    assert_eq!(
        view.resolve_name("Eros").expect("Eros name").spk_id,
        20_000_433
    );
    assert_eq!(view.resolve_id(433).expect("433").legacy_id, 2_000_433);

    // Malformed line after data starts is a typed error.
    let bad_path = dir.join("bad.dat");
    std::fs::write(&bad_path, format!("{}\nnot a record\n", ceres_line())).expect("write bad");
    let mut bad_builder = CatalogBuilder::new();
    assert!(mpcorb::parse_file(&bad_path, &mut bad_builder).is_err());

    let header_only = dir.join("header.dat");
    std::fs::write(&header_only, "header\n---\n").expect("write header");
    let mut empty_builder = CatalogBuilder::new();
    assert!(mpcorb::parse_file(&header_only, &mut empty_builder).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sbdb_query_api_json_flat_json_and_csv() {
    // sbdb_query.api response shape.
    let query = br#"{
      "fields": ["spkid","full_name","pdes","class","epoch","e","a","i","om","w","ma","n","condition_code"],
      "data": [[20002060,"  2060 Chiron (1977 UB)","2060","CEN","2461200.5","0.3798","13.68","6.93","209.30","339.29","216.72","0.01947","0"]]
    }"#;
    let root = json::parse(query).expect("query json");
    let mut builder = CatalogBuilder::new();
    sbdb::parse_json_root(&root, &mut builder).expect("query parse");
    let records = builder.finish().expect("finish");
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.spk_id, 20_002_060);
    assert_eq!(record.legacy_id, 2_002_060);
    assert_eq!(record.orbit_class, 4);
    assert_eq!(record.name, "2060 Chiron (1977 UB)");
    let elements = record.elements.expect("elements");
    assert!((elements.semi_major_axis_au - 13.68).abs() < 1e-9);
    assert!(record.keys.iter().any(|(key, _, _)| key == "1977 ub"));
    assert!(record.keys.iter().any(|(key, _, _)| key == "2060"));
    assert!(record.keys.iter().any(|(key, _, _)| key == "chiron"));

    // Flat JSON object with fields and explicit aliases.
    let flat = json::parse(
        br#"{"spkid":20002060,"pdes":"2060","full_name":"2060 Chiron (1977 UB)","name":"2060 Chiron","orbit_class":"Centaur","epoch":"2461200.5","e":0.38,"a":13.68,"i":6.93,"om":209.30,"w":339.29,"ma":216.72,"n":0.01947,"condition_code":"0","aliases":["95P/Chiron"],"alt_des":"1977 UB"}"#,
    )
    .expect("flat json");
    let mut flat_builder = CatalogBuilder::new();
    sbdb::parse_json_root(&flat, &mut flat_builder).expect("flat parse");
    let flat_records = flat_builder.finish().expect("flat finish");
    assert!(
        flat_records[0]
            .keys
            .iter()
            .any(|(key, _, _)| key == "95p/chiron")
    );
    assert!(
        flat_records[0]
            .keys
            .iter()
            .any(|(key, _, _)| key == "1977 ub")
    );

    // CSV with header.
    let csv = "spkid,pdes,full_name,name,orbit_class,epoch,e,a,i,om,w,ma,n,condition_code,aliases,alt_des\n20002060,2060,2060 Chiron (1977 UB),2060 Chiron,Centaur,2461200.5,0.3798,13.68,6.93,209.30,339.29,216.72,0.01947,0,95P|95P/Chiron,1977 UB\n";
    let mut csv_builder = CatalogBuilder::new();
    sbdb::parse_csv(csv, &mut csv_builder).expect("csv parse");
    let csv_records = csv_builder.finish().expect("csv finish");
    assert_eq!(csv_records.len(), 1);
    assert_eq!(csv_records[0].orbit_class, 4);
    assert!(csv_records[0].keys.iter().any(|(key, _, _)| key == "95p"));
    assert!(
        csv_records[0]
            .keys
            .iter()
            .any(|(key, _, _)| key == "95p/chiron")
    );

    // Rejections: duplicate keys, wrong types, missing identity.
    assert!(json::parse(br#"{"a":1,"a":2}"#).is_err());
    let mut bad_builder = CatalogBuilder::new();
    let bad = json::parse(br#"{"spkid":"abc","name":"x"}"#).expect("parse");
    assert!(sbdb::parse_json_root(&bad, &mut bad_builder).is_err());
    let mut bad_csv = CatalogBuilder::new();
    assert!(sbdb::parse_csv("a,b\n1,2\n", &mut bad_csv).is_err());
    let mut bad_csv2 = CatalogBuilder::new();
    assert!(sbdb::parse_csv("spkid,name\n20002060,\"unterminated\n", &mut bad_csv2).is_err());
}

#[test]
fn elements_less_catalog_has_no_element_columns() {
    let root = json::parse(
        br#"{"spkid":"20002060","des":"2060","shortname":"2060 Chiron","aliases":["95P/Chiron"],"orbit_class":"Centaur"}"#,
    )
    .expect("json");
    let mut builder = CatalogBuilder::new();
    sbdb::parse_json_root(&root, &mut builder).expect("parse");
    assert_eq!(builder.sbdb_without_elements, 1);
    let records = builder.finish().expect("finish");
    assert!(records[0].elements.is_none());
    let metadata = build_metadata(None, None, false, true, 1, 4, 3, false, None).expect("meta");
    let output = writer::build(&records, &metadata).expect("build");
    assert!(!output.has_elements);
    let view = reader::verify_bytes(&output.bytes).expect("verify");
    assert!(!view.has_elements());
    assert!(view.entry(0).expect("entry").elements.is_none());
    assert_eq!(view.epoch_range(), None);
    assert_eq!(
        view.resolve_name("95P/Chiron").expect("alias").spk_id,
        20_002_060
    );
}

#[test]
fn resolution_ambiguity_and_priority_rules() {
    let mut builder = CatalogBuilder::new();
    for (spk, name, priority) in [
        (20_000_010, "Ceres", 100_u8),
        (20_000_011, "Pallas", 100_u8),
        (20_000_012, "Juno", 120_u8),
    ] {
        let mut draft = Draft::new(spk, Some(1)).expect("draft");
        draft.set_name(name).expect("name");
        draft.add_key(name, 0, priority).expect("key");
        draft.add_key("shared", 3, 80).expect("shared");
        draft.add_id(spk, 0, 100).expect("id");
        draft.add_id(42, 2, 80).expect("same MPC id");
        builder.merge_sbdb(draft).expect("merge");
    }
    let records = builder.finish().expect("finish");
    let metadata = build_metadata(None, None, false, true, 3, 9, 6, false, None).expect("meta");
    let output = writer::build(&records, &metadata).expect("build");
    let view = reader::verify_bytes(&output.bytes).expect("verify");
    // Same key same priority on three bodies is ambiguous.
    assert_eq!(
        view.resolve_name("shared"),
        Err(ResolveError::AmbiguousName { candidates: 3 })
    );
    // Same MPC id 42 on three bodies is ambiguous.
    assert_eq!(
        view.resolve_id(42),
        Err(ResolveError::Ambiguous { candidates: 3 })
    );
    // Distinct names resolve.
    assert_eq!(view.resolve_name("Juno").expect("juno").spk_id, 20_000_012);
    assert_eq!(view.resolve_id(20_000_010).expect("id").spk_id, 20_000_010);
}

#[test]
fn verify_rejects_tampered_container_and_bank() {
    let (bytes, _) = build_sample(None, None);
    let view = reader::verify_bytes(&bytes).expect("verify");
    assert_eq!(view.entry_count(), 2);

    // Tamper with payload content: root/chunk checksum must fail.
    let mut tampered = bytes.clone();
    tampered[300] ^= 0x01;
    let error = match reader::verify_bytes(&tampered) {
        Ok(_) => panic!("tampered payload unexpectedly verified"),
        Err(error) => error,
    };
    assert!(
        error.contains("chunk digest") || error.contains("root"),
        "{error}"
    );

    // Tamper with bank internals directly and verify_bank rejects them.
    let term_offset = u64::from_le_bytes(bytes[128 + 32..128 + 40].try_into().unwrap()) as usize;
    let term_len = u64::from_le_bytes(bytes[128 + 40..128 + 48].try_into().unwrap()) as usize;
    let bank = bytes[term_offset..term_offset + term_len].to_vec();
    reader::verify_bank_only(&bank, 2).expect("bank valid");

    // Non-zero reserved byte in a key-index record.
    let key_off = u64::from_le_bytes(bank[56..64].try_into().unwrap()) as usize;
    let mut bad = bank.clone();
    bad[key_off + 12] = 1;
    assert!(reader::verify_bank_only(&bad, 2).is_err());

    // Unknown entry flag bit.
    let entry_off = u64::from_le_bytes(bank[40..48].try_into().unwrap()) as usize;
    let flags_off = entry_off + 2 * 4 + 2 * 4 + 2 + 2;
    let mut bad = bank.clone();
    bad[flags_off] |= 0x80;
    assert!(reader::verify_bank_only(&bad, 2).is_err());

    // Corrupt sorted key index order.
    let mut bad = bank.clone();
    let len = bad.len();
    let key_off = u64::from_le_bytes(bank[56..64].try_into().unwrap()) as usize;
    assert!(key_off + 32 <= len);
    let first = bad[key_off..key_off + 16].to_vec();
    let second = bad[key_off + 16..key_off + 32].to_vec();
    bad[key_off..key_off + 16].copy_from_slice(&second);
    bad[key_off + 16..key_off + 32].copy_from_slice(&first);
    assert!(reader::verify_bank_only(&bad, 2).is_err());

    // Truncated/empty input never panics.
    assert!(reader::verify_bytes(&[]).is_err());
    assert!(reader::verify_bytes(&bytes[..64]).is_err());
    assert!(reader::verify_bytes(&bytes[..bytes.len() - 64]).is_err());
}

#[test]
fn normalization_and_metadata_contracts() {
    assert_eq!(normalize_key("  Chiron  "), Some("chiron".to_string()));
    assert_eq!(
        normalize_key("2060   Chiron"),
        Some("2060 chiron".to_string())
    );
    assert_eq!(normalize_key("Éris"), Some("Éris".to_string()));
    assert_eq!(normalize_key(" \t "), None);

    let provenance = json::parse(
        br#"{"schema":1,"source":"MPCORB","license":"MPC terms","upstream_sha256":["abc"]}"#,
    )
    .expect("json");
    let metadata = build_metadata(
        Some(&provenance),
        Some(0),
        true,
        false,
        3,
        10,
        7,
        true,
        Some((2_461_200.5, 2_461_900.5)),
    )
    .expect("metadata");
    let parsed = json::parse(metadata.as_bytes()).expect("metadata is valid JSON");
    assert_eq!(parsed.get("source").and_then(Value::as_str), Some("MPCORB"));
    assert_eq!(
        parsed.get("fetched_at").and_then(Value::as_str),
        Some("1970-01-01T00:00:00Z")
    );
    assert_eq!(
        parsed.get("license").and_then(Value::as_str),
        Some("MPC terms")
    );
    assert_eq!(
        parsed
            .get("catalog")
            .and_then(|catalog| catalog.get("entries"))
            .and_then(Value::as_scalar_string),
        Some("3")
    );
    assert!(parsed.get("provenance").is_some());
}

#[test]
fn non_ascii_display_name_roundtrips() {
    let mut builder = CatalogBuilder::new();
    let mut draft = Draft::new(20_000_001, Some(1)).expect("draft");
    draft.set_name("(1) Ceres — Éris").expect("name");
    draft.add_key("Ceres — Éris", 0, 100).expect("key");
    draft.add_id(20_000_001, 0, 100).expect("id");
    builder.insert_mpcorb(draft).expect("insert");
    let records = builder.finish().expect("finish");
    let metadata = build_metadata(None, None, true, false, 1, 1, 1, false, None).expect("meta");
    let output = writer::build(&records, &metadata).expect("build");
    let view = reader::verify_bytes(&output.bytes).expect("verify");
    let entry = view.entry(0).expect("entry");
    assert_eq!(entry.name, "(1) Ceres — Éris");
    assert_eq!(view.resolve_name("ceres — Éris").expect("resolve").index, 0);
}
