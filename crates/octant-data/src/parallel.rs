//! Host CPU topology helpers for library-managed parallelism.
//!
//! The helpers are `std`-only and never panic: unavailable or unreadable
//! system files fall back to `std::thread::available_parallelism`. They do not
//! initialise or configure any thread pool themselves; callers decide whether
//! to use the returned thread count.

#[cfg(target_os = "linux")]
use std::collections::HashSet;
use std::path::Path;

/// Returns the number of physical CPU cores available to the process.
///
/// On Linux this counts distinct `(physical_package_id, core_id)` pairs in
/// `/sys/devices/system/cpu/cpu*/topology`, falling back to `physical id` and
/// `core id` (or `cpu cores`) in `/proc/cpuinfo`. Other platforms fall back to
/// `std::thread::available_parallelism`. The result is clamped to the number
/// of logical CPUs the process may run on and is always at least one.
///
/// Missing, unreadable or malformed topology files are not errors; they simply
/// select the fallback. This function never panics.
///
/// # Example
///
/// ```
/// # #[cfg(feature = "std")]
/// # {
/// use octant_data::parallel::physical_core_count;
///
/// let cores = physical_core_count();
/// assert!(cores >= 1);
/// # }
/// ```
#[must_use]
pub fn physical_core_count() -> usize {
    let logical = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1);
    let physical = physical_cores_from_linux().unwrap_or(logical);
    physical.clamp(1, logical)
}

/// Returns the physical core count unless the user controls rayon through the
/// environment (`RAYON_NUM_THREADS` or the legacy `RAYON_RS_NUM_CPUS`).
///
/// A library that owns the first initialization of the global rayon pool should
/// use this value; when it returns `None`, leave rayon's default untouched so
/// its environment parsing (including invalid or zero values) is preserved.
///
/// The variables are checked for presence only; their values are never parsed
/// here. In `no_std` builds this module is not compiled.
///
/// # Example
///
/// ```
/// # #[cfg(feature = "std")]
/// # {
/// use octant_data::parallel::rayon_thread_limit;
///
/// // `None` means "the user configured rayon; do not override it".
/// if let Some(threads) = rayon_thread_limit() {
///     assert!(threads >= 1);
/// }
/// # }
/// ```
#[must_use]
pub fn rayon_thread_limit() -> Option<usize> {
    if std::env::var_os("RAYON_NUM_THREADS").is_some()
        || std::env::var_os("RAYON_RS_NUM_CPUS").is_some()
    {
        return None;
    }
    Some(physical_core_count())
}

#[cfg(target_os = "linux")]
fn physical_cores_from_linux() -> Option<usize> {
    if let Some(count) = physical_cores_from_sysfs(Path::new("/sys/devices/system/cpu")) {
        return Some(count);
    }
    physical_cores_from_cpuinfo(Path::new("/proc/cpuinfo"))
}

#[cfg(not(target_os = "linux"))]
fn physical_cores_from_linux() -> Option<usize> {
    None
}

#[cfg(target_os = "linux")]
fn physical_cores_from_sysfs(root: &Path) -> Option<usize> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut cores = HashSet::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(index) = name.strip_prefix("cpu") else {
            continue;
        };
        if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let topology = entry.path().join("topology");
        let Some(package) = read_i32(topology.join("physical_package_id")) else {
            continue;
        };
        let Some(core) = read_i32(topology.join("core_id")) else {
            continue;
        };
        cores.insert((package, core));
    }
    (!cores.is_empty()).then_some(cores.len())
}

#[cfg(target_os = "linux")]
fn read_i32(path: impl AsRef<Path>) -> Option<i32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

#[cfg(target_os = "linux")]
fn physical_cores_from_cpuinfo(path: &Path) -> Option<usize> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut cores = HashSet::new();
    let mut package = 0_i32;
    let mut core: Option<i32> = None;
    let mut cpu_cores: Option<usize> = None;

    let mut flush = |package: &mut i32, core: &mut Option<i32>| {
        if let Some(id) = core.take() {
            cores.insert((*package, id));
        }
        *package = 0;
    };

    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut package, &mut core);
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "physical id" => package = value.parse().unwrap_or(0),
            "core id" => core = value.parse().ok(),
            "cpu cores" => cpu_cores = value.parse().ok(),
            _ => {}
        }
    }
    flush(&mut package, &mut core);

    if !cores.is_empty() {
        return Some(cores.len());
    }
    cpu_cores.filter(|&count| count > 0)
}
