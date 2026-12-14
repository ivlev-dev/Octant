#!/usr/bin/env bash
# Build the official ELP2000-82B Fortran reference and generate the comparison
# grid used by `crates/octant-elp2000/tests/fortran_grid.rs`.
#
# The official sources are NOT part of this repository; point the script at a
# directory that contains them:
#
#   scripts/elp82b-reference.sh \
#       --fortran /path/to/elp82b_1_and_elp82b_2 \
#       --data data/elp82b \
#       --out /tmp/elp82b-reference
#
# Output: `grid.txt` (dates) and `grid_ref2.txt` (X Y Z ierr, km) for 5280
# epochs: 1800-2200 every 30 days, 400 pseudo-random dates in the same range,
# the five Table H epochs, J2000 and both validity edges.
#
# Requirements: gfortran, python3. The official subroutines keep state between
# calls in local variables, hence `-fno-automatic`; without it every call after
# the first returns NaN. `-std=legacy` accepts the F77 source and
# `-ffp-contract=off` keeps the comparison independent of FMA contraction.
set -euo pipefail

usage() {
    sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
}

fortran_dir=""
data_dir="data/elp82b"
out_dir=""

while [ $# -gt 0 ]; do
    case "$1" in
        --fortran) fortran_dir="${2:?}"; shift 2 ;;
        --data) data_dir="${2:?}"; shift 2 ;;
        --out) out_dir="${2:?}"; shift 2 ;;
        -h|--help) usage ;;
        *) echo "unknown argument: $1" >&2; usage ;;
    esac
done

[ -n "$fortran_dir" ] || usage
[ -n "$out_dir" ] || usage
[ -d "$fortran_dir" ] || { echo "no such directory: $fortran_dir" >&2; exit 1; }
[ -d "$data_dir" ] || { echo "no such data directory: $data_dir" >&2; exit 1; }
command -v gfortran >/dev/null || { echo "gfortran is required" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The compiler needs a Fortran extension; the upstream files have none.
for source in elp82b_1 elp82b_2; do
    if [ -f "$fortran_dir/$source.f" ]; then
        cp "$fortran_dir/$source.f" "$work/$source.f"
    elif [ -f "$fortran_dir/$source" ]; then
        cp "$fortran_dir/$source" "$work/$source.f"
    else
        echo "missing official source: $fortran_dir/$source" >&2
        exit 1
    fi
done

cat > "$work/driver.f" <<'EOF'
      program elpdrv
*     Driver for the official ELP2000-82B Fortran reference.
*     stdin:  first line N, then N lines with one TDB Julian date each.
*     stdout: X Y Z ierr per date, km, J2000 mean ecliptic/equinox.
      implicit double precision (a-h,o-z)
      dimension r(3)
      integer n
      read (5,*) n
      do i=1,n
         read (5,*) tjj
         call ELP82B_2 (tjj, 0.d0, 10, r, ierr)
         write (6,'(3es26.17,1x,i1)') r(1),r(2),r(3),ierr
      enddo
      end
EOF

gfortran -O2 -fno-automatic -std=legacy -ffp-contract=off \
    -o "$work/elpdrv2" "$work/driver.f" "$work/elp82b_1.f" "$work/elp82b_2.f"

mkdir -p "$out_dir"
python3 - "$out_dir/grid.txt" <<'EOF'
import random
import sys

random.seed(82)
dates = []
jd = 2_378_497.0  # ~1800-01-01
while jd <= 2_524_594.0:  # ~2200-01-01
    dates.append(jd)
    jd += 30.0
dates += [random.uniform(2_378_497.0, 2_524_594.0) for _ in range(400)]
# Table H, J2000 and the validity edges of the shipped container.
dates += [
    2_469_000.5, 2_449_000.5, 2_429_000.5, 2_409_000.5, 2_389_000.5,
    2_451_545.0, 2_378_497.0, 2_524_594.0, 990_545.0, 3_912_545.0,
]
with open(sys.argv[1], "w", encoding="ascii") as handle:
    handle.write(f"{len(dates)}\n")
    for date in dates:
        handle.write(f"{date:.1f}\n")
EOF

# The reference subroutines read ELP1..ELP36 from the working directory.
(cd "$data_dir" && "$work/elpdrv2" < "$out_dir/grid.txt" > "$out_dir/grid_ref2.txt")

if grep -q 'NaN' "$out_dir/grid_ref2.txt"; then
    echo "error: the reference produced NaN; was -fno-automatic used?" >&2
    exit 1
fi

echo "wrote $out_dir/grid.txt and $out_dir/grid_ref2.txt"
echo "run: ELP82B_REFERENCE_DIR=$out_dir cargo test -p octant-elp2000 --test fortran_grid"
