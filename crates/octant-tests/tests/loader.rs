//! Loader robustness: truncated, empty, huge, misaligned and otherwise
//! corrupted containers must produce typed errors, never panics.
//!
//! The in-memory checks mutate a real VSOP87A format-version-6 container.
//! Mutations that touch the payload (section table or banks) recompute the
//! payload SHA-256 so that the intended structural error is the one that fires.
//! Mutations in the 128-byte header do not need a recomputation: the header is
//! not covered by the payload digest.
//!
//! File-system checks use a private temporary directory and exercise the
//! `DataRoot` allowlist, symlink rejection, non-regular files and the size
//! limit.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use octant_data::{
    CHUNK_SIZE, Container, DataError, DataRoot, FORMAT_VERSION_V6, HEADER_LEN, LoadError,
    ROOT_DOMAIN, SECTION_LEN, Verify, sha256,
};
use octant_tests::{Variant, a, data_root as bundled_root, load_bytes};

fn set_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn set_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn set_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn set_f64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("8 bytes"))
}

fn section_offset(index: usize) -> usize {
    HEADER_LEN + index * SECTION_LEN
}

fn first_bank_offset(bytes: &[u8]) -> usize {
    let container = Container::parse(bytes, Verify::HeaderOnly).expect("valid container");
    usize::try_from(container.section(0).expect("section").term_offset).expect("fits usize")
}

/// Absolute offset of a plane of the first bank (`40` = S, `48` = C, `64` =
/// `phi0`, `72` = `phi1` in the bank header).
fn first_plane_offset(bytes: &[u8], field: usize) -> usize {
    let bank = first_bank_offset(bytes);
    let relative = usize::try_from(read_u64(bytes, bank + field)).expect("fits usize");
    bank + relative
}

fn refresh_checksum(bytes: &mut [u8]) {
    let chunk_table_offset = read_u64(bytes, 120) as usize;
    let mut digests = Vec::new();
    let mut start = HEADER_LEN;
    while start < chunk_table_offset {
        let end = (start + CHUNK_SIZE).min(chunk_table_offset);
        digests.push(sha256(&bytes[start..end]));
        start = end;
    }
    for (index, digest) in digests.iter().enumerate() {
        let base = chunk_table_offset + index * 32;
        bytes[base..base + 32].copy_from_slice(digest);
    }
    let mut data = Vec::new();
    data.extend_from_slice(ROOT_DOMAIN);
    data.extend_from_slice(&(CHUNK_SIZE as u64).to_le_bytes());
    data.extend_from_slice(&((chunk_table_offset - HEADER_LEN) as u64).to_le_bytes());
    data.extend_from_slice(&(digests.len() as u64).to_le_bytes());
    for digest in &digests {
        data.extend_from_slice(digest);
    }
    let root = sha256(&data);
    bytes[56..88].copy_from_slice(&root);
}

fn parse(bytes: &[u8]) -> Result<a::Dataset<'_>, DataError> {
    a::Dataset::from_bytes(bytes)
}

fn expect_error(bytes: &[u8]) -> DataError {
    match parse(bytes) {
        Err(error) => error,
        Ok(_) => panic!("corrupted container was accepted"),
    }
}

#[test]
fn empty_and_truncated_containers_are_rejected() {
    let valid = load_bytes(Variant::A);
    assert!(parse(&[]).is_err());
    for length in [
        1,
        7,
        HEADER_LEN - 1,
        HEADER_LEN,
        HEADER_LEN + 1,
        HEADER_LEN + SECTION_LEN - 1,
        valid.len() / 2,
        valid.len() - 1,
        valid.len() - 8,
    ] {
        assert!(
            parse(&valid[..length]).is_err(),
            "prefix of {length} bytes was accepted"
        );
    }

    // Fuzz-lite: every sampled prefix must produce an error without panicking.
    for length in (0..valid.len()).step_by(4093) {
        assert!(
            parse(&valid[..length]).is_err(),
            "prefix of {length} bytes was accepted"
        );
    }
}

#[test]
fn bad_header_fields_are_rejected() {
    let valid = load_bytes(Variant::A);

    let mut bytes = valid.clone();
    bytes[..8].copy_from_slice(b"BADMAGIC");
    assert!(matches!(expect_error(&bytes), DataError::InvalidMagic));

    // Legacy format versions (v1..v5) are rejected up front with supported: 6.
    for found in [1_u16, 2, 3, 4, 5] {
        let mut bytes = valid.clone();
        set_u16(&mut bytes, 8, found);
        assert!(matches!(
            expect_error(&bytes),
            DataError::UnsupportedVersion {
                found: f,
                supported: FORMAT_VERSION_V6
            } if f == found
        ));
    }

    let mut bytes = valid.clone();
    set_u16(&mut bytes, 10, 64);
    assert!(matches!(expect_error(&bytes), DataError::InvalidHeader));

    let mut bytes = valid.clone();
    set_u32(&mut bytes, 12, 0);
    assert!(matches!(
        expect_error(&bytes),
        DataError::UnsupportedEndianness
    ));

    let mut bytes = valid.clone();
    set_u32(&mut bytes, 16, 2);
    assert!(matches!(expect_error(&bytes), DataError::InvalidHeader));

    let mut bytes = valid.clone();
    set_u16(&mut bytes, 20, 2);
    assert!(matches!(
        expect_error(&bytes),
        DataError::MissingTheory {
            expected: 1,
            found: 2
        }
    ));

    let mut bytes = valid.clone();
    set_u64(&mut bytes, 24, valid.len() as u64 + 8);
    assert!(matches!(expect_error(&bytes), DataError::Truncated { .. }));

    let mut bytes = valid.clone();
    set_u64(&mut bytes, 32, 0);
    assert!(matches!(expect_error(&bytes), DataError::InvalidHeader));

    let mut bytes = valid.clone();
    set_u64(&mut bytes, 40, 0);
    assert!(matches!(expect_error(&bytes), DataError::InvalidHeader));

    let mut bytes = valid.clone();
    set_u32(&mut bytes, 48, 0);
    assert!(matches!(expect_error(&bytes), DataError::InvalidHeader));

    let mut bytes = valid.clone();
    set_u64(&mut bytes, 88, HEADER_LEN as u64);
    assert!(matches!(expect_error(&bytes), DataError::InvalidHeader));
}

#[test]
fn payload_and_section_corruption_are_rejected() {
    let valid = load_bytes(Variant::A);
    let base = section_offset(0);
    let first_bank = first_bank_offset(&valid);

    // A single flipped payload byte is caught by the SHA-256 digest.
    let mut bytes = valid.clone();
    bytes[first_bank + 200] ^= 0x01;
    let error = expect_error(&bytes);
    assert!(
        matches!(error, DataError::ChecksumMismatch { .. }),
        "{error:?}"
    );

    // Invalid enums and schema values, with a refreshed digest.
    fn set_frame_scheme(bytes: &mut [u8], base: usize) {
        bytes[base + 2] = 99;
    }
    fn set_frame_id(bytes: &mut [u8], base: usize) {
        bytes[base + 12] = 99;
    }
    fn set_coordinate_system(bytes: &mut [u8], base: usize) {
        bytes[base + 3] = 99;
    }
    fn set_units(bytes: &mut [u8], base: usize) {
        set_u16(bytes, base + 4, 99);
    }
    fn set_time_scale(bytes: &mut [u8], base: usize) {
        bytes[base + 6] = 99;
    }
    fn set_kind(bytes: &mut [u8], base: usize) {
        bytes[base + 7] = 99;
    }
    fn set_schema(bytes: &mut [u8], base: usize) {
        set_u16(bytes, base + 8, 1);
    }
    fn set_bank_kind(bytes: &mut [u8], base: usize) {
        bytes[base + 10] = 99;
    }
    fn set_alpha(bytes: &mut [u8], base: usize) {
        bytes[base + 70] = 21;
    }
    fn set_time_unit(bytes: &mut [u8], base: usize) {
        bytes[base + 71] = 2;
    }
    fn set_bank_mode(bytes: &mut [u8], base: usize) {
        set_u16(bytes, base + 68, 1);
    }
    fn set_series(bytes: &mut [u8], base: usize) {
        set_u32(bytes, base + 64, 7);
    }
    type Mutation = (&'static str, fn(&mut [u8], usize));
    let mutations: [Mutation; 12] = [
        ("frame_scheme", set_frame_scheme),
        ("frame_id", set_frame_id),
        ("coordinate_system", set_coordinate_system),
        ("units", set_units),
        ("time_scale", set_time_scale),
        ("kind", set_kind),
        ("term_schema", set_schema),
        ("bank_kind", set_bank_kind),
        ("alpha", set_alpha),
        ("time_unit", set_time_unit),
        ("bank_mode", set_bank_mode),
        ("series_id", set_series),
    ];
    for (name, mutate) in mutations {
        let mut bytes = valid.clone();
        mutate(&mut bytes, base);
        refresh_checksum(&mut bytes);
        let error = expect_error(&bytes);
        assert!(
            matches!(
                error,
                DataError::UnsupportedFrame { .. }
                    | DataError::UnsupportedFrameScheme { .. }
                    | DataError::UnsupportedBankKind { .. }
                    | DataError::UnsupportedCoordinateSystem { .. }
                    | DataError::UnsupportedUnits { .. }
                    | DataError::UnsupportedTimeScale { .. }
                    | DataError::UnsupportedSeriesKind { .. }
                    | DataError::UnsupportedTermSchema { .. }
                    | DataError::UnsupportedTermSize { .. }
                    | DataError::BadTimeUnit { .. }
                    | DataError::BadBankMode { .. }
                    | DataError::InvalidSection
                    | DataError::InvalidIndex
                    | DataError::CorruptSection
            ),
            "mutation {name} produced {error:?}"
        );
    }

    // Non-finite validity.
    let mut bytes = valid.clone();
    set_f64(&mut bytes, base + 16, f64::NAN);
    refresh_checksum(&mut bytes);
    assert!(matches!(expect_error(&bytes), DataError::InvalidSection));

    // Zero term count and an inconsistent bank length.
    let mut bytes = valid.clone();
    set_u64(&mut bytes, base + 48, 0);
    refresh_checksum(&mut bytes);
    assert!(matches!(
        expect_error(&bytes),
        DataError::InvalidSection | DataError::CorruptSection
    ));

    let mut bytes = valid.clone();
    set_u64(&mut bytes, base + 40, 8);
    refresh_checksum(&mut bytes);
    assert!(matches!(
        expect_error(&bytes),
        DataError::InvalidSection | DataError::CorruptSection
    ));

    // A misaligned bank offset.
    let mut bytes = valid.clone();
    let offset = base + 32;
    let value = read_u64(&bytes, offset);
    set_u64(&mut bytes, offset, value + 1);
    refresh_checksum(&mut bytes);
    assert!(matches!(expect_error(&bytes), DataError::Unaligned));

    // Overlapping section ranges.
    let mut bytes = valid.clone();
    let second = section_offset(1);
    let first_offset = read_u64(&bytes, base + 32);
    set_u64(&mut bytes, second + 32, first_offset);
    refresh_checksum(&mut bytes);
    assert!(matches!(
        expect_error(&bytes),
        DataError::SectionOverlap | DataError::CorruptSection
    ));

    // A foreign body identifier: turn the trailing EMB (id 9) into the Sun
    // (id 10), which is not part of VSOP87A. The trailing position keeps the
    // section table sorted, so `UnsupportedBody` is the error that fires.
    let mut bytes = valid.clone();
    let container = Container::parse(&valid, Verify::HeaderOnly).expect("valid");
    for (index, section) in container.sections().enumerate() {
        if section.body_id == 9 {
            set_u16(&mut bytes, section_offset(index), 10);
        }
    }
    refresh_checksum(&mut bytes);
    let error = expect_error(&bytes);
    assert!(
        matches!(error, DataError::UnsupportedBody { found: 10 }),
        "unexpected error: {error:?}"
    );

    // Non-finite values in each present linear plane (field 40 is the absent
    // S-plane, encoded as offset 0 with the ZERO_S flag).
    for field in [48_usize, 64, 72] {
        let mut bytes = valid.clone();
        let plane = first_plane_offset(&bytes, field);
        set_f64(&mut bytes, plane, f64::NAN);
        refresh_checksum(&mut bytes);
        assert!(
            matches!(expect_error(&bytes), DataError::NonFiniteTerm { .. }),
            "NaN in plane field {field} was accepted"
        );

        let mut bytes = valid.clone();
        let plane = first_plane_offset(&bytes, field);
        set_f64(&mut bytes, plane, f64::INFINITY);
        refresh_checksum(&mut bytes);
        assert!(
            matches!(expect_error(&bytes), DataError::NonFiniteTerm { .. }),
            "infinity in plane field {field} was accepted"
        );
    }
}

#[test]
fn huge_claimed_length_is_rejected_without_allocation() {
    let valid = load_bytes(Variant::A);
    let mut header = valid[..HEADER_LEN].to_vec();
    set_u64(&mut header, 24, 1_u64 << 40);
    assert!(matches!(
        a::Dataset::from_bytes(&header),
        Err(DataError::Truncated { .. })
    ));

    // A block of zeros with a valid magic but an impossible version.
    let mut zeros = vec![0_u8; 8 * 1024 * 1024];
    zeros[..8].copy_from_slice(&octant_data::MAGIC);
    assert!(a::Dataset::from_bytes(&zeros).is_err());
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "octant-tests-{tag}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temporary directory");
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

fn write_container(directory: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = directory.join(name);
    fs::write(&path, bytes).expect("write container");
    path
}

#[test]
fn mmap_and_slice_loading_agree() {
    let root = bundled_root();
    let file = a::File::open(&root).expect("mmap bundled container");
    let from_file = file.dataset().expect("parse mapped container");
    let bytes = load_bytes(Variant::A);
    let from_slice = a::Dataset::from_bytes(&bytes).expect("parse slice");
    assert_eq!(
        from_file
            .state(a::Body::Earth, octant_core::JulianDate::J2000)
            .expect("state")
            .position_array(),
        from_slice
            .state(a::Body::Earth, octant_core::JulianDate::J2000)
            .expect("state")
            .position_array()
    );
}

#[test]
fn data_root_rejects_missing_unknown_and_outside_paths() {
    let directory = TempDir::new("paths");
    let root = DataRoot::new(directory.path()).expect("data root");

    assert!(matches!(
        root.open("vsop87a.octant"),
        Err(LoadError::FileNotFound { .. })
    ));
    assert!(matches!(
        root.open("evil.bin"),
        Err(LoadError::InvalidFileName { .. })
    ));
    assert!(matches!(
        root.open("data.octant"),
        Err(LoadError::PathNotAllowed { .. })
    ));

    let outside = TempDir::new("outside");
    let outside_file = write_container(outside.path(), "vsop87a.octant", &load_bytes(Variant::A));
    assert!(matches!(
        root.open_path(&outside_file),
        Err(LoadError::PathNotAllowed { .. })
    ));
}

#[test]
fn data_root_rejects_empty_truncated_and_corrupt_files() {
    let directory = TempDir::new("corrupt");
    let root = DataRoot::new(directory.path()).expect("data root");
    let valid = load_bytes(Variant::A);

    fs::write(directory.path().join("vsop87a.octant"), b"").expect("empty file");
    assert!(matches!(
        root.open("vsop87a.octant"),
        Err(LoadError::EmptyFile { .. })
    ));
    fs::remove_file(directory.path().join("vsop87a.octant")).expect("remove");

    write_container(directory.path(), "vsop87a.octant", &valid[..4096]);
    let file = a::File::open(&root).expect("mmap truncated file");
    assert!(matches!(
        file.dataset(),
        Err(DataError::Truncated { .. }) | Err(DataError::InvalidHeader)
    ));
    fs::remove_file(directory.path().join("vsop87a.octant")).expect("remove");

    let mut corrupt = valid.clone();
    let offset = first_bank_offset(&corrupt) + 200;
    corrupt[offset] ^= 0x01;
    write_container(directory.path(), "vsop87a.octant", &corrupt);
    let file = a::File::open(&root).expect("mmap corrupt file");
    assert!(matches!(
        file.dataset(),
        Err(DataError::ChecksumMismatch { .. })
    ));
}

#[test]
fn data_root_rejects_non_regular_files() {
    let directory = TempDir::new("regular");
    let root = DataRoot::new(directory.path()).expect("data root");

    fs::create_dir(directory.path().join("vsop87a.octant")).expect("mkdir");
    assert!(matches!(
        root.open("vsop87a.octant"),
        Err(LoadError::NotAFile { .. })
    ));
}

#[test]
fn data_root_enforces_the_size_limit() {
    let directory = TempDir::new("huge");
    let path = directory.path().join("vsop87a.octant");
    let limit = octant_data::DEFAULT_MAX_FILE_SIZE;
    let sparse = |length: u64| {
        let file = File::create(&path).expect("create sparse file");
        file.set_len(length).expect("sparse length");
        drop(file);
    };

    // One byte over the cap is rejected.
    sparse(limit + 1);
    assert!(
        matches!(
            DataRoot::new(directory.path()).expect("root").open("vsop87a.octant"),
            Err(LoadError::TooLarge { size, limit: reported, .. })
                if size == limit + 1 && reported == limit
        ),
        "a file one byte over {limit} must be rejected with TooLarge"
    );

    // The cap itself is inclusive: exactly `limit` bytes pass the size check.
    sparse(limit);
    let root = DataRoot::new(directory.path()).expect("root");
    assert!(
        root.open("vsop87a.octant").is_ok(),
        "a file of exactly {limit} bytes must pass the size check"
    );

    assert!(matches!(
        DataRoot::with_max_file_size(directory.path(), 1024)
            .expect("limited root")
            .open("vsop87a.octant"),
        Err(LoadError::TooLarge { limit: 1024, .. })
    ));
}

#[cfg(unix)]
#[test]
fn data_root_rejects_symlinks_and_fifos() {
    use std::process::Command;

    let directory = TempDir::new("special");
    let root = DataRoot::new(directory.path()).expect("data root");
    let real = octant_tests::data_dir().join("vsop87a.octant");
    std::os::unix::fs::symlink(&real, directory.path().join("vsop87a.octant"))
        .expect("create symlink");
    assert!(matches!(
        root.open("vsop87a.octant"),
        Err(LoadError::SymlinkNotAllowed { .. })
    ));
    fs::remove_file(directory.path().join("vsop87a.octant")).expect("remove symlink");

    let fifo = directory.path().join("vsop87a.octant");
    let status = Command::new("mkfifo").arg(&fifo).status();
    match status {
        Ok(status) if status.success() => {
            assert!(matches!(
                root.open("vsop87a.octant"),
                Err(LoadError::NotAFile { .. })
            ));
        }
        _ => eprintln!("mkfifo is unavailable; skipping the FIFO sub-check"),
    }
}

#[test]
fn schema6_bank_header_matches_the_format() {
    assert_eq!(octant_data::SCHEMA6_BANK_HEADER_LEN, 192);
    assert_eq!(octant_data::SCHEMA6_BANK_VERSION, 5);
    assert_eq!(octant_data::ANALYTICAL_BANK_MAGIC, *b"OCTBANK5");
    assert_eq!(octant_data::NUMERIC_BANK_VERSION, 5);
    assert_eq!(octant_data::NUMERIC_BANK_MAGIC, *b"OCTNUM5\0");
    let valid = load_bytes(Variant::A);
    let container = Container::parse(&valid, Verify::HeaderOnly).expect("valid");
    let section = container.section(0).expect("section");
    let bank = section.schema6_bank().expect("schema-6 bank");
    assert_eq!(bank.revision(), 5);
    assert!(bank.len() > 1000);
}
