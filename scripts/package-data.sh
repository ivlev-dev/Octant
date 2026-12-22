#!/usr/bin/env bash
# Build the distributable Octant data archive, version 6.
#
#   ./scripts/package-data.sh [--no-check]
#
# Produces dist/octant-data-v6.tar.zst and dist/SHA256SUMS. "v6" is the
# container format version (`format_version = 6`); every container uses
# `term_schema = 9` with the analytical 192-byte `OCTBANK5` bank
# (`bank_version = 5`). The archive contains:
#
#   NOTICE                       project and data attribution
#   PROVENANCE-vsop87.md         VSOP87 provenance, hashes and risk acceptance
#   PROVENANCE-elp82b.md         ELP2000-82B provenance, hashes and risk acceptance
#   SHA256SUMS                   payload digests (containers + manifests)
#   manifest.toml                merged index for the whole archive
#   manifest-vsop87.toml         generated VSOP87 metadata
#   manifest-elp82b.toml         generated ELP2000-82B metadata
#   vsop87a.octant … vsop87e.octant   v6, OCTBANK5 linear per-term
#   elp82b.octant                v6, OCTBANK5 (multi-arg + linear)
#
# Container sizes are fixed and checked by scripts/verify-data.sh. Content is
# identical to v5; v6 only changes the header/version/domain, bank magic and
# term_schema (the chunk table and 64-byte alignment padding are unchanged):
#   VSOP87A..E   1 083 776 + 897 600 + 1 202 752 + 815 680 + 1 308 224
#                = 5 308 032 B
#   ELP82B       1 135 616 B
#
# The planetary series (VSOP2013/VSOP2010/TOP2013/TOP2010) are fetch-only and
# are deliberately absent: their IMCCE terms forbid redistribution. See
# docs/licenses.md and NOTICE.
#
# Determinism: entries are written in a fixed ASCII order with mode 0644,
# uid/gid 0, mtime 0 and empty owner names (ustar), then compressed with
# single-threaded zstd -19. The build is repeated and compared byte-for-byte;
# a mismatch aborts. `--no-check` skips only the `cargo xtask` reproducibility
# checks; source checksums are always verified. No network access is used.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

usage() {
    echo "usage: $0 [--no-check]" >&2
}

run_check=1
for argument in "$@"; do
    case "$argument" in
        --no-check) run_check=0 ;;
        -h | --help)
            echo "Build dist/octant-data-v6.tar.zst (six v6 containers)."
            echo
            echo "usage: $0 [--no-check]"
            echo
            echo "  --no-check   skip cargo xtask reproducibility checks"
            echo "  -h, --help   show this help"
            exit 0
            ;;
        *)
            usage
            exit 2
            ;;
    esac
done

for tool in python3 zstd sha256sum; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "error: $tool is required to package the data archive" >&2
        exit 1
    }
done

vsop_dir="data/vsop87/octant"
elp_dir="data/elp82b/octant"
archive_name="octant-data-v6.tar.zst"
dist_dir="dist"

vsop_containers=(vsop87a.octant vsop87b.octant vsop87c.octant vsop87d.octant vsop87e.octant)
declare -A expected_sizes=(
    [vsop87a.octant]=1083776
    [vsop87b.octant]=897600
    [vsop87c.octant]=1202752
    [vsop87d.octant]=815680
    [vsop87e.octant]=1308224
    [elp82b.octant]=1135616
)

for dir in "$vsop_dir" "$elp_dir"; do
    [[ -f "$dir/SHA256SUMS" ]] || {
        echo "error: $dir/SHA256SUMS is missing" >&2
        exit 1
    }
    [[ -f "$dir/manifest.toml" ]] || {
        echo "error: $dir/manifest.toml is missing" >&2
        exit 1
    }
done
for file in "${vsop_containers[@]}"; do
    [[ -f "$vsop_dir/$file" ]] || {
        echo "error: $vsop_dir/$file is missing" >&2
        exit 1
    }
done
[[ -f "$elp_dir/elp82b.octant" ]] || {
    echo "error: $elp_dir/elp82b.octant is missing" >&2
    exit 1
}

check_manifest_line() {
    local file="$1"
    shift
    local line
    for line in "$@"; do
        if ! grep -Fqx -- "$line" "$file"; then
            echo "error: $file: missing manifest line '$line'" >&2
            exit 1
        fi
    done
}

echo "checking manifest revisions (octant v6)"
check_manifest_line "$vsop_dir/manifest.toml" \
    'format_version = 6' \
    'container = "v6"' \
    'term_schema = 9' \
    'bank_version = 5' \
    'term_layout = "octant-v6-linear-per-term"'
check_manifest_line "$elp_dir/manifest.toml" \
    'format_version = 6' \
    'container = "v6"' \
    'term_schema = 9' \
    'bank_version = 5' \
    'term_layout = "octant-v6-analytical"'

echo "checking container sizes (octant v6 layout)"
for file in "${vsop_containers[@]}"; do
    actual="$(wc -c <"$vsop_dir/$file")"
    expected="${expected_sizes[$file]}"
    if [[ "$actual" != "$expected" ]]; then
        echo "error: $vsop_dir/$file is $actual bytes, expected $expected" >&2
        exit 1
    fi
done
actual="$(wc -c <"$elp_dir/elp82b.octant")"
if [[ "$actual" != "${expected_sizes[elp82b.octant]}" ]]; then
    echo "error: $elp_dir/elp82b.octant is $actual bytes, expected ${expected_sizes[elp82b.octant]}" >&2
    exit 1
fi

echo "verifying source checksums"
(
    cd "$vsop_dir"
    sha256sum --quiet -c SHA256SUMS
)
(
    cd "$elp_dir"
    sha256sum --quiet -c SHA256SUMS
)

if [[ "$run_check" == 1 ]]; then
    echo "checking VSOP87 octant v6 reproducibility"
    cargo run --quiet --manifest-path xtask/Cargo.toml -- \
        check --raw data/vsop87 --out data/vsop87/octant
    echo "checking ELP2000-82B octant v6 reproducibility"
    cargo run --quiet --manifest-path xtask/Cargo.toml -- \
        elp82b check --raw data/elp82b --out data/elp82b/octant
fi

staging="$(mktemp -d "${TMPDIR:-/tmp}/octant-package.XXXXXX")"
trap 'rm -rf "$staging"' EXIT

cp NOTICE "$staging/NOTICE"
cp data/vsop87/PROVENANCE.md "$staging/PROVENANCE-vsop87.md"
cp data/elp82b/PROVENANCE.md "$staging/PROVENANCE-elp82b.md"
cp "$vsop_dir/manifest.toml" "$staging/manifest-vsop87.toml"
cp "$elp_dir/manifest.toml" "$staging/manifest-elp82b.toml"
for file in "${vsop_containers[@]}"; do
    cp "$vsop_dir/$file" "$staging/$file"
done
cp "$elp_dir/elp82b.octant" "$staging/elp82b.octant"

# Merged index for consumers that expect one `manifest.toml`. It is generated
# from the staged bytes (never from timestamps) so the archive stays
# deterministic. The two full generated manifests remain authoritative for
# their theory; this file only indexes the containers and points at them.
dataset_specs=(
    "vsop87a.octant|VSOP87A|1|6|manifest-vsop87.toml"
    "vsop87b.octant|VSOP87B|2|6|manifest-vsop87.toml"
    "vsop87c.octant|VSOP87C|3|6|manifest-vsop87.toml"
    "vsop87d.octant|VSOP87D|4|6|manifest-vsop87.toml"
    "vsop87e.octant|VSOP87E|5|6|manifest-vsop87.toml"
    "elp82b.octant|ELP2000-82B|10|6|manifest-elp82b.toml"
)
{
    printf '# Generated by `scripts/package-data.sh`; do not edit by hand.\n'
    printf '# All containers are format_version 6 with term_schema 9 and OCTBANK5.\n'
    printf 'format_version = 6\n'
    printf 'term_schema = 9\n'
    printf 'term_layout = "octant-v6"\n'
    printf 'bank_version = 5\n'
    printf 'archive = "%s"\n' "$archive_name"
    printf 'generator = "xtask"\n'
    printf 'container_format_versions = [6]\n'
    printf 'dataset_count = %d\n' "${#dataset_specs[@]}"
    printf 'manifests = ["manifest-vsop87.toml", "manifest-elp82b.toml"]\n'
    for spec in "${dataset_specs[@]}"; do
        IFS='|' read -r file theory theory_id container_format manifest <<<"$spec"
        size="$(wc -c <"$staging/$file")"
        digest="$(sha256sum "$staging/$file" | cut -d' ' -f1)"
        printf '\n[[dataset]]\n'
        printf 'file = "%s"\n' "$file"
        printf 'theory = "%s"\n' "$theory"
        printf 'theory_id = %s\n' "$theory_id"
        printf 'container_format = %s\n' "$container_format"
        printf 'term_schema = 9\n'
        printf 'bank_version = 5\n'
        printf 'bytes = %s\n' "$size"
        printf 'sha256 = "%s"\n' "$digest"
        printf 'manifest = "%s"\n' "$manifest"
    done
} >"$staging/manifest.toml"

# Payload digests cover every container and all three manifests. NOTICE,
# PROVENANCE and SHA256SUMS itself are not listed, matching the release
# convention used since the first archive.
payload_files=(
    "${vsop_containers[@]}"
    elp82b.octant
    manifest-vsop87.toml
    manifest-elp82b.toml
    manifest.toml
)
(
    cd "$staging"
    sha256sum -- "${payload_files[@]}" >SHA256SUMS
)

archive_files=(
    NOTICE
    PROVENANCE-elp82b.md
    PROVENANCE-vsop87.md
    SHA256SUMS
    elp82b.octant
    manifest-elp82b.toml
    manifest-vsop87.toml
    manifest.toml
    "${vsop_containers[@]}"
)
if [[ "${#archive_files[@]}" -ne 13 ]]; then
    echo "error: expected 13 archive entries, got ${#archive_files[@]}" >&2
    exit 1
fi

# Build the deterministic ustar stream and compress it. The helper is inline
# so that the packaging step stays self-contained; Python's tarfile writes the
# same POSIX ustar headers as the original packer (mode 0644, uid/gid 0,
# mtime 0, empty owner names).
pack() {
    local tar_path="$1" archive_path="$2"
    python3 - "$staging" "$tar_path" "${archive_files[@]}" <<'PY'
import os
import sys
import tarfile

staging, tar_path = sys.argv[1], sys.argv[2]
names = sys.argv[3:]
if not names:
    sys.exit("error: no archive entries")
if names != sorted(names):
    sys.exit("error: archive entries are not in ASCII order")

with tarfile.open(tar_path, "w", format=tarfile.USTAR_FORMAT) as archive:
    for name in names:
        if not name.isascii() or "/" in name or name in (".", ".."):
            sys.exit(f"error: unsafe archive entry name {name!r}")
        path = os.path.join(staging, name)
        size = os.path.getsize(path)
        info = tarfile.TarInfo(name)
        info.size = size
        info.mtime = 0
        info.mode = 0o644
        info.uid = 0
        info.gid = 0
        info.uname = ""
        info.gname = ""
        info.type = tarfile.REGTYPE
        with open(path, "rb") as source:
            archive.addfile(info, source)
PY
    zstd -19 -T1 -q -f --no-progress -o "$archive_path" -- "$tar_path"
}

first_tar="$staging/archive-first.tar"
first_archive="$staging/archive-first.tar.zst"
second_tar="$staging/archive-second.tar"
second_archive="$staging/archive-second.tar.zst"

echo "building $archive_name"
pack "$first_tar" "$first_archive"
pack "$second_tar" "$second_archive"

if ! cmp -s "$first_archive" "$second_archive"; then
    echo "error: the archive is not reproducible (two builds differ)" >&2
    exit 1
fi

mkdir -p "$dist_dir"
temporary="$dist_dir/.$archive_name.tmp"
cp "$first_archive" "$temporary"
mv "$temporary" "$dist_dir/$archive_name"

archive_sha256="$(sha256sum "$dist_dir/$archive_name" | cut -d' ' -f1)"
printf '%s  %s\n' "$archive_sha256" "$archive_name" >"$dist_dir/.SHA256SUMS.tmp"
mv "$dist_dir/.SHA256SUMS.tmp" "$dist_dir/SHA256SUMS"

echo "verifying dist/SHA256SUMS"
(
    cd "$dist_dir"
    sha256sum --quiet -c SHA256SUMS
)

# Verify the archive independently before reporting success: exact member set,
# fixed metadata, and every payload digest inside.
"$root/scripts/verify-data.sh" --quiet "$dist_dir/$archive_name"

echo
echo "data archive is ready:"
ls -lh "$dist_dir/$archive_name"
cat "$dist_dir/SHA256SUMS"
