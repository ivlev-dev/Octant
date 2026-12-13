//! `package`: build the deterministic `octant-data-v1.tar.zst` release archive.
//!
//! The tar stream is generated in-process with fixed metadata (mtime 0, uid/gid
//! 0, mode 0644, ustar) so the archive only depends on file contents. zstd is
//! invoked as an external process; it is the only non-Rust dependency of the
//! packaging step.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::config::Config;
use crate::sha256;
use crate::spec::VARIANTS;
use crate::sums;

const ARCHIVE_NAME: &str = "octant-data-v1.tar.zst";
const TAR_BLOCK: usize = 512;

/// `package` command.
pub fn run(config: &Config) -> Result<String, String> {
    let sums_path = config.out_dir.join("SHA256SUMS");
    let sums_text = fs::read_to_string(&sums_path)
        .map_err(|error| format!("{}: {error}", sums_path.display()))?;
    let checksums = sums::parse(&sums_text, &sums_path)?;

    let mut expected: BTreeSet<String> = VARIANTS
        .iter()
        .map(|variant| variant.file.to_string())
        .collect();
    expected.insert("manifest.toml".to_string());
    let listed: BTreeSet<String> = checksums.keys().cloned().collect();
    if listed != expected {
        return Err(format!(
            "{}: checksum entries do not match the expected artifact set",
            sums_path.display()
        ));
    }
    for (name, digest) in &checksums {
        sums::verify_file(&config.out_dir.join(name), digest)?;
    }

    let notice_path = config.root.join("NOTICE");
    let provenance_path = config.raw_dir.join("PROVENANCE.md");
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        ("NOTICE".to_string(), read_required(&notice_path)?),
        (
            "PROVENANCE.md".to_string(),
            read_required(&provenance_path)?,
        ),
        ("SHA256SUMS".to_string(), read_required(&sums_path)?),
        (
            "manifest.toml".to_string(),
            read_required(&config.out_dir.join("manifest.toml"))?,
        ),
    ];
    for variant in &VARIANTS {
        entries.push((
            variant.file.to_string(),
            read_required(&config.out_dir.join(variant.file))?,
        ));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));

    let tar = build_tar(&entries)?;
    fs::create_dir_all(&config.dist_dir)
        .map_err(|error| format!("{}: {error}", config.dist_dir.display()))?;

    let archive_path = config.dist_dir.join(ARCHIVE_NAME);
    let temporary = config
        .dist_dir
        .join(format!("{ARCHIVE_NAME}.tmp{}", std::process::id()));
    compress_with_zstd(&tar, &temporary)?;
    fs::rename(&temporary, &archive_path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("{}: {error}", archive_path.display())
    })?;

    let archive_bytes =
        fs::read(&archive_path).map_err(|error| format!("{}: {error}", archive_path.display()))?;
    let archive_sha256 = sha256::hash(&archive_bytes);
    let sums_line = format!("{}  {ARCHIVE_NAME}\n", sha256::to_hex(&archive_sha256));
    fs::write(config.dist_dir.join("SHA256SUMS"), sums_line.as_bytes())
        .map_err(|error| format!("{}: {error}", config.dist_dir.display()))?;

    let mut report = String::new();
    report.push_str("packaged data archive\n");
    report.push_str(&format!("  archive: {}\n", archive_path.display()));
    report.push_str(&format!("  files: {}\n", entries.len()));
    report.push_str(&format!(
        "  size: {} bytes ({:.2} MiB)\n",
        archive_bytes.len(),
        archive_bytes.len() as f64 / (1024.0 * 1024.0)
    ));
    report.push_str(&format!("  sha256: {}\n", sha256::to_hex(&archive_sha256)));
    report.push_str(&format!(
        "  checksums: {}\n",
        config.dist_dir.join("SHA256SUMS").display()
    ));
    Ok(report)
}

fn read_required(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn compress_with_zstd(tar: &[u8], output: &Path) -> Result<(), String> {
    let mut child = Command::new("zstd")
        .args(["-19", "-T0", "-q", "-f", "--no-progress", "-o"])
        .arg(output)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "the `zstd` binary was not found; install zstd or run scripts/package-data.sh"
                    .to_string()
            } else {
                format!("failed to start zstd: {error}")
            }
        })?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "failed to open zstd stdin".to_string())?;
    if let Err(error) = stdin.write_all(tar) {
        let _ = child.kill();
        return Err(format!("failed to write tar stream to zstd: {error}"));
    }
    drop(stdin);

    let output_result = child
        .wait_with_output()
        .map_err(|error| format!("failed to wait for zstd: {error}"))?;
    if !output_result.status.success() {
        let _ = fs::remove_file(output);
        let stderr = String::from_utf8_lossy(&output_result.stderr);
        return Err(format!("zstd failed: {}", stderr.trim()));
    }
    Ok(())
}

fn build_tar(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut tar = Vec::new();
    for (name, data) in entries {
        let header = tar_header(name, data.len() as u64)?;
        tar.extend_from_slice(&header);
        tar.extend_from_slice(data);
        let padding = (TAR_BLOCK - data.len() % TAR_BLOCK) % TAR_BLOCK;
        tar.resize(tar.len() + padding, 0);
    }
    tar.resize(tar.len() + 2 * TAR_BLOCK, 0);
    Ok(tar)
}

fn tar_header(name: &str, size: u64) -> Result<[u8; TAR_BLOCK], String> {
    if name.is_empty() || name.len() > 100 {
        return Err(format!("archive entry name '{name}' must be 1..100 bytes"));
    }
    if !name.is_ascii() {
        return Err(format!("archive entry name '{name}' is not ASCII"));
    }
    let mut header = [0u8; TAR_BLOCK];
    header[..name.len()].copy_from_slice(name.as_bytes());

    put_octal(&mut header[100..108], 0o644);
    put_octal(&mut header[108..116], 0);
    put_octal(&mut header[116..124], 0);
    put_octal(&mut header[124..136], size);
    put_octal(&mut header[136..148], 0);

    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");

    // Checksum: field treated as spaces during the sum.
    header[148..156].fill(b' ');
    let checksum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    let text = format!("{checksum:06o}");
    if text.len() != 6 {
        return Err("tar checksum does not fit in 6 octal digits".to_string());
    }
    header[148..154].copy_from_slice(text.as_bytes());
    header[154] = 0;
    header[155] = b' ';

    Ok(header)
}

fn put_octal(field: &mut [u8], value: u64) {
    let width = field.len() - 1;
    let text = format!("{value:0width$o}");
    let bytes = text.as_bytes();
    debug_assert!(bytes.len() <= width, "octal value does not fit");
    field[..bytes.len()].copy_from_slice(bytes);
    for byte in &mut field[bytes.len()..width] {
        *byte = b'0';
    }
    field[width] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tar_is_block_aligned() {
        let entries = vec![("a.txt".to_string(), b"hello".to_vec())];
        let tar = build_tar(&entries).unwrap();
        assert_eq!(tar.len() % TAR_BLOCK, 0);
        assert_eq!(&tar[..5], b"a.txt");
    }

    #[test]
    fn checksum_field_is_valid() {
        let header = tar_header("x", 0).unwrap();
        let mut copy = header;
        copy[148..156].fill(b' ');
        let expected: u32 = copy.iter().map(|byte| u32::from(*byte)).sum();
        let text = std::str::from_utf8(&header[148..154]).unwrap();
        assert_eq!(u32::from_str_radix(text, 8).unwrap(), expected);
        assert_eq!(header[154], 0);
        assert_eq!(header[155], b' ');
    }
}
