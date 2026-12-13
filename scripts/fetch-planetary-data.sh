#!/usr/bin/env bash
#
# Fetch the official VSOP2013 / VSOP2010 / TOP2013 / TOP2010 series from IMCCE
# into a scratch directory.
#
# THE DATA IS NOT FREE TO REDISTRIBUTE.
# -------------------------------------------------------------------------
# The IMCCE FTP header states:
#
#     THE USE OF THESE DATA IS SUBJECTED TO CONDITIONS.
#     https://www.imcce.fr/mentions-legales
#
# The legal notice requires explicit authorisation to reproduce the data and
# restricts commercial or professional use. Therefore:
#
#   * the files are downloaded here, into a directory outside the repository;
#   * `cargo xtask planetary convert` refuses to write its output inside a
#     repository;
#   * nothing from this directory may be committed, vendored in a crate or
#     published in a release archive without written permission from IMCCE.
#
# The SHA-256 digests below are pinned: they are the same table that
# `xtask/src/planetary/inputs.rs` verifies. The two `*LBR.ctl` files are
# optional for the converter but enable the informational LBR comparison. IMCCE publishes no checksums, so a
# silent upstream revision would otherwise change the generated containers.
#
# Usage:
#   scripts/fetch-planetary-data.sh [DEST]
#
# DEST defaults to /tmp/octant-planetary-data.
#
set -euo pipefail

BASE="https://ftp.imcce.fr/pub/ephem/planets"
DEST="${1:-/tmp/octant-planetary-data}"

# file<TAB>sha256
read -r -d '' MANIFEST <<'EOF' || true
VSOP2013p1.dat	5f23200176fbf5375f0601743cc1fcc743c3dbec86364a6615b1c98a5ba66a2f
VSOP2013p2.dat	1c79c368f8ba68ed5bf98468bb7c4188421fee8a8555e0d42aa313daae8e22f6
VSOP2013p3.dat	5f620e683e620e011ea3468ecadea0332094e0c22e208c06860bc2e16ddc4a76
VSOP2013p4.dat	6ff5680e11a24740ae452a0c9d9dbcd047af5d3653a4f1289209c52fc4767e1e
VSOP2013p5.dat	69897ebded6177d208a4bdafab12adf0898a16e561cfefaea6754e09489478fa
VSOP2013p6.dat	3ae8fb446e7f27187af997c485c0cca36b86ca6b575f7b50b2aafa45187c2a72
VSOP2013p7.dat	3a7eb832d1ea5d8f5d259c169f771ed2d9d6c990a158948e84e0365cb8c8d3bd
VSOP2013p8.dat	ddc364af8a6a837e6bdd09db5088a8756827ee14a0ce93a0adfede22a850e61e
VSOP2013p9.dat	783ff628f52c6b94138c06ccc4e213cb03df0e5ad3d53514969babf5ad507b71
VSOP2013.ctl	ac3a375a7da0b53863bcf2e0824d6291e932e7b76ae79aede11a6a4327cda223
VSOP2013.f	58b972ad10ed8e9b24957d9b3a4d61d7069b1617585e0eacd7d52e152ba4ae8e
VSOP2013-secular.dat	be9d4f29dd9fc0bc809651887c55112a4dad7a7e77e78f73f0c1593e19e4eb43
VSOP2013_ctl.txt	73c42d4e1897d498356f3d3252eda0162563513b7f1e73e888e4261ff29e1a71
VSOP2010p1.dat	c7962b5320bdd7d683b296f8efa453800e7c8ac4fbdbc24b73d0e76b2ac74c59
VSOP2010p2.dat	30580dedb3a1217bcce4d7ec9e0d6eb49562b1839e96c446228920df3a9807ad
VSOP2010p3.dat	e4df0aa8471d459ecdc06dce7416e52aababefcfa4c71ba568cd1ce574ec1c90
VSOP2010p4.dat	ea05541cbad9fe51b5f29e3c9b43bfd78033563b4a2ad6eb5d1bcd98b369a788
VSOP2010p5.dat	27f54af3ba579e61560f6652d742499371362da97325c0015e53403a3e072d3a
VSOP2010p6.dat	2b84548bd911f31253abded769aca6591a9924cda9b4f8e904a56e76e64564e8
VSOP2010p7.dat	e8a36a23be4fbad975682d6f42e4396ca1df0d80006a19e8a2c849e354595871
VSOP2010p8.dat	9cae42b3ada958e3efc7c7a6c7aa133f81413b946b3627be6a2662d59196b6b2
VSOP2010p9.dat	4cb02ecf54e5afed0d8fe98817fd49d67beb72a4389444166bfd274ec02b7820
VSOP2010.ctl	2f94ccd3a40c1f2e4795c9f368260be649f0d73a057b0e3bc9d720de08139b9b
VSOP2010.f	6a106b0fbd4b3fec03825117a7fe4f81bf6c7e49e8075403acf7c78250c07195
TOP2013.dat	cb3950fe79eb2edf5255bfbf5ca28c276f2793a18f6b1de01b01dcb7c8a2017f
TOP2013.ctl	bdea4b281874251260d151d1959018a4b756cb1f26221f1d17415d0e0e01cf87
TOP2013.f	7e03be95ef15e9c45fd771415d152d198c6056511ee0bb23cf40e8949d84a1bd
TOP2013-secular.txt	0c0e6ec381411055520707e56c76f6a780f0d666e886cf9d08b936ca7c2ccead
TOP2010.dat	0e968adf01d491219bc52b8642f65ef43e3448dca20c97f111b98d9fd300b5db
TOP2010.ctl	2058900d4a5d838242fd7259cccfbf5154c339e81bbeae45b9c7dc7dca739014
TOP2010.f	b8d59cc1649323df076ad2eacbe15b7d3d74a3aa8bb96665d3fd210baf22f5c0
TOP2013LBR.ctl	aa10dc3a00c07868188127ddb09e6b23201e0e4547012006e27a51b1d08639be
TOP2010LBR.ctl	0eb88458d80409d3bad83ddeb94abdc3ed395d5f49e88d0c0e8d85139501c8e7
EOF

url_for() {
  case "$1" in
    VSOP2013p*.dat|VSOP2013.ctl|VSOP2013.f|VSOP2013-secular.dat) echo "$BASE/vsop2013/solution/$1" ;;
    VSOP2013_ctl.txt) echo "$BASE/vsop2013/ephemerides/$1" ;;
    VSOP2010p*.dat|VSOP2010.ctl|VSOP2010.f) echo "$BASE/vsop2010/$1" ;;
    TOP2013*) echo "$BASE/top2013/$1" ;;
    TOP2010*) echo "$BASE/top2010/$1" ;;
    *) return 1 ;;
  esac
}

cat <<BANNER
== IMCCE planetary series =====================================================
The use of these data is subjected to conditions:
  https://www.imcce.fr/mentions-legales
Do not commit, vendor or redistribute them. This script only populates a
scratch directory; the repository must stay data-free.

destination: $DEST
==============================================================================
BANNER

mkdir -p "$DEST"

failures=0
while IFS=$'\t' read -r name digest; do
  [ -z "${name:-}" ] && continue
  url="$(url_for "$name")" || { echo "no URL for $name" >&2; failures=$((failures + 1)); continue; }
  target="$DEST/$name"
  if [ -f "$target" ] && [ "$(sha256sum "$target" | cut -d' ' -f1)" = "$digest" ]; then
    echo "ok    $name (cached)"
    continue
  fi
  echo "fetch $name"
  if ! curl -fsSL --retry 3 --connect-timeout 30 --max-time 900 -o "$target.part" "$url"; then
    echo "FAIL  $name" >&2
    rm -f "$target.part"
    failures=$((failures + 1))
    continue
  fi
  mv "$target.part" "$target"
  actual="$(sha256sum "$target" | cut -d' ' -f1)"
  if [ "$actual" != "$digest" ]; then
    echo "FAIL  $name: sha256 $actual, expected $digest" >&2
    failures=$((failures + 1))
  fi
done <<< "$MANIFEST"

if [ "$failures" -ne 0 ]; then
  echo
  echo "error: $failures file(s) failed; the set is incomplete" >&2
  exit 1
fi

# Local checksum file for convenience; the authoritative pins live in
# xtask/src/planetary/inputs.rs and in this script.
{
  echo "# IMCCE planetary series; generated by scripts/fetch-planetary-data.sh"
  echo "# Do not redistribute. See https://www.imcce.fr/mentions-legales"
  while IFS=$'\t' read -r name digest; do
    [ -z "${name:-}" ] && continue
    printf '%s  %s\n' "$digest" "$name"
  done <<< "$MANIFEST"
} > "$DEST/SHA256SUMS"

echo
echo "done: $(du -sh "$DEST" | cut -f1) in $DEST"
echo "next: cargo xtask planetary convert --raw $DEST --out /tmp/octant-planetary-out"
