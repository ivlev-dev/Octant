#!/usr/bin/env bash
# Build the distributable Octant data archive, version 2.
#
#   ./scripts/package-data.sh [--no-check]
#
# Produces dist/octant-data-v2.tar.zst and dist/SHA256SUMS. The archive
# contains:
#
#   NOTICE                       project and data attribution
#   PROVENANCE-vsop87.md         VSOP87 provenance, hashes and risk acceptance
#   PROVENANCE-elp82b.md         ELP2000-82B provenance, hashes and risk acceptance
#   SHA256SUMS                   payload digests (containers + manifests)
#   manifest-vsop87.toml         generated VSOP87 metadata
#   manifest-elp82b.toml         generated ELP2000-82B metadata
#   vsop87a.octant … vsop87e.octant   container format v1
#   elp82b.octant                container format v2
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
            echo "Build dist/octant-data-v2.tar.zst (VSOP87 v1 + ELP82B v2)."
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
archive_name="octant-data-v2.tar.zst"
dist_dir="dist"

vsop_containers=(vsop87a.octant vsop87b.octant vsop87c.octant vsop87d.octant vsop87e.octant)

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
    echo "checking VSOP87 reproducibility"
    cargo run --quiet --manifest-path xtask/Cargo.toml -- check
    echo "checking ELP2000-82B reproducibility"
    cargo run --quiet --manifest-path xtask/Cargo.toml -- elp82b check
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

# Payload digests cover every container and both manifests. NOTICE,
# PROVENANCE and SHA256SUMS itself are not listed, matching the v1 archive.
payload_files=(
    "${vsop_containers[@]}"
    elp82b.octant
    manifest-vsop87.toml
    manifest-elp82b.toml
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
    "${vsop_containers[@]}"
)

# Build the deterministic ustar stream and compress it. The helper is inline
# so that the packaging step stays self-contained; Python's tarfile writes the
# same POSIX ustar headers as the v1 packer (mode 0644, uid/gid 0, mtime 0,
# empty owner names).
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
