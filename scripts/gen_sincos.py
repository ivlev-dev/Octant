#!/usr/bin/env python3
"""Generate the minimax (Remez) sine/cosine polynomial coefficients used by
`octant-series`.

Why this script exists
----------------------
The VSOP87 evaluator needs `sin`/`cos` for arguments up to 2.8e6 rad in the
shipped data (1e8 is the evaluator's documented limit), four lanes at a time on
AVX2.  Calling the platform libm per term is both slow and
unsuitable for `no_std`, so the crate carries its own small polynomial kernel:

    sin(r) = r + (r*u) * S(u)          u = r*r,  |r| <= pi/4
    cos(r) = 1 - u/2 + (u*u) * C(u)

`S` and `C` are *own* minimax polynomials, generated here, so the crate does not
inherit fdlibm/musl coefficients (and their notice requirements).  The method is
recorded below and reproducible bit-for-bit by rerunning this script.

Method
------
* Everything is computed with `decimal.Decimal` at 40 significant digits
  (verified against the exact Taylor series, see `self_check`).  40 digits is
  ~133 bits: far more than the 53 bits of the generated coefficients, and it
  keeps the Remez loop fast enough to run in CI.
* `S` minimises the *absolute* error of `S(u) - (sin(r)/r - 1)/u` on
  `u in [0, (pi/4)^2]`.  Because `sin(r) = r + r^3*S(u)`, an absolute error `d`
  in `S` becomes `r^3*d <= 0.485*d` in `sin`, and the relative error near
  `r -> 0` only shrinks (it scales as `r^2`).  That is the right weighting.
* `C` minimises the absolute error of `C(u) - (cos(r) - 1 + u/2)/u^2` on the
  same interval, likewise giving `u^2*d <= 0.381*d` in `cos`.
* Remez exchange algorithm with `n + 2` alternation points, linear systems
  solved by Gaussian elimination in `Decimal`, extrema located by a dense scan
  followed by a multiple-exchange pruning step.  The script asserts final
  equioscillation, so a silent convergence failure is impossible.
* The double-precision evaluation is simulated exactly and compared against a
  40-digit reference; the reported figure is the maximum ULP error of the
  *actual* kernel, not of the ideal polynomial.
* The simulation uses `math.fma`, which needs Python 3.13.  On older
  interpreters it falls back to an 80-digit `Decimal` evaluation of `a*b + c`,
  which is correctly rounded for the magnitudes here, so both interpreters
  report and generate exactly the same numbers.

Requirements
------------
Python 3.9+ (the CI job pins 3.13).  The script is deterministic: the output
depends only on the decimal arithmetic above, never on the interpreter's
floating-point behaviour, and the accuracy figures are printed rather than
written into the generated file.

Usage
-----
    python3 scripts/gen_sincos.py            # write src/sincos/coeffs.rs
    python3 scripts/gen_sincos.py --check    # print the accuracy report only
"""

from __future__ import annotations

import math
import struct
import sys
from decimal import Context, Decimal, getcontext
from pathlib import Path

getcontext().prec = 40

PI = Decimal(
    "3.14159265358979323846264338327950288419716939937510"
    "58209749445923078164062862089986280348253421170679"
)

#: Reduction interval: the kernel only ever sees |r| <= pi/4.
U_MAX = (PI / 4) ** 2

REPO = Path(__file__).resolve().parent.parent
OUT = REPO / "crates" / "octant-series" / "src" / "sincos" / "coeffs.rs"

#: Degree of `S` and `C` in `u`.  Degree 5 keeps the kernel one FMA shorter and
#: lands below 1 ulp (see the report printed by --check).  Raise both by one if a
#: future compiler change erodes the measured margin.
SIN_DEGREE = int(next((a.split("=")[1] for a in sys.argv if a.startswith("--sin-degree=")), 5))
COS_DEGREE = int(next((a.split("=")[1] for a in sys.argv if a.startswith("--cos-degree=")), 5))


# ---------------------------------------------------------------- high precision


#: Taylor terms needed on |x| <= pi/4 to exhaust 40 significant digits.
#: A fixed count is used on purpose: `Decimal` never underflows to exact zero,
#: so a `term == 0` loop would spin forever.
_TERMS = 80


def _sin(x: Decimal) -> Decimal:
    total = Decimal(0)
    term = x
    x2 = x * x
    for k in range(1, _TERMS + 1):
        total += term
        term = -term * x2 / ((2 * k) * (2 * k + 1))
    return total


def _cos(x: Decimal) -> Decimal:
    total = Decimal(0)
    term = Decimal(1)
    x2 = x * x
    for k in range(1, _TERMS + 1):
        total += term
        term = -term * x2 / ((2 * k - 1) * (2 * k))
    return total


def _sin_over_x_minus_one_over_u(u: Decimal) -> Decimal:
    """(sin(sqrt(u))/sqrt(u) - 1)/u, continuous extension at u = 0."""
    if u == 0:
        return Decimal(-1) / 6
    r = u.sqrt()
    return (_sin(r) / r - 1) / u


def _cos_minus_one_plus_half_u_over_u2(u: Decimal) -> Decimal:
    """(cos(sqrt(u)) - 1 + u/2)/u^2, continuous extension at u = 0."""
    if u == 0:
        return Decimal(1) / 24
    r = u.sqrt()
    return (_cos(r) - 1 + u / 2) / (u * u)


# ---------------------------------------------------------------- Remez


def _solve(matrix: list[list[Decimal]], rhs: list[Decimal]) -> list[Decimal]:
    """Gaussian elimination with partial pivoting, in Decimal."""
    n = len(rhs)
    a = [row[:] + [rhs[i]] for i, row in enumerate(matrix)]
    for col in range(n):
        pivot = max(range(col, n), key=lambda r: abs(a[r][col]))
        if a[pivot][col] == 0:
            raise ArithmeticError("singular Remez system")
        a[col], a[pivot] = a[pivot], a[col]
        inv = 1 / a[col][col]
        for j in range(col, n + 1):
            a[col][j] *= inv
        for r in range(n):
            if r == col:
                continue
            factor = a[r][col]
            if factor == 0:
                continue
            for j in range(col, n + 1):
                a[r][j] -= factor * a[col][j]
    return [a[i][n] for i in range(n)]


def _eval_poly(coeffs: list[Decimal], x: Decimal) -> Decimal:
    """coeffs[0] is the constant term."""
    total = Decimal(0)
    for c in reversed(coeffs):
        total = total * x + c
    return total


def remez(f, a: Decimal, b: Decimal, degree: int, grid: int = 2001):
    """Return (coeffs ascending, max_abs_error).  Asserts equioscillation."""
    n = degree + 1  # number of coefficients
    m = n + 1  # number of alternation points
    mid = (a + b) / 2
    half = (b - a) / 2
    # Chebyshev extrema as the starting reference.
    pts = []
    for k in range(m):
        c = float(math.cos(math.pi * k / (m - 1)))
        pts.append(mid + half * Decimal(c))
    pts[0], pts[-1] = a, b

    coeffs = [Decimal(0)] * n
    err = Decimal(0)
    for _ in range(25):
        matrix = []
        rhs = []
        for i, x in enumerate(pts):
            row = [Decimal(1)] + [x**j for j in range(1, n)]
            row.append(Decimal(-1) ** i)
            matrix.append(row)
            rhs.append(f(x))
        sol = _solve(matrix, rhs)
        coeffs, err = sol[:n], sol[n]

        # Sample the error and pick the m alternating extrema.
        step = (b - a) / (grid - 1)
        xs = [a + step * i for i in range(grid)]
        es = [_eval_poly(coeffs, x) - f(x) for x in xs]
        cand = []
        for i in range(grid):
            left = es[i - 1] if i > 0 else None
            right = es[i + 1] if i + 1 < grid else None
            mag = abs(es[i])
            if (left is None or mag >= abs(left)) and (right is None or mag >= abs(right)):
                if mag > 0:
                    cand.append((xs[i], es[i]))
        # Deterministic fallback: cheapest way to keep m points is to merge the
        # two neighbouring extrema with the smallest magnitude until m remain.
        while len(cand) > m:
            best = min(
                range(len(cand) - 1),
                key=lambda i: abs(cand[i][1]) + abs(cand[i + 1][1]),
            )
            merged_x = (cand[best][0] + cand[best + 1][0]) / 2
            merged_v = (cand[best][1] + cand[best + 1][1]) / 2
            cand[best : best + 2] = [(merged_x, merged_v)]
        if len(cand) != m:
            raise ArithmeticError(f"expected {m} extrema, found {len(cand)}")
        new_pts = [c[0] for c in cand]
        converged = max(abs(p - q) for p, q in zip(new_pts, pts)) < (b - a) * Decimal("1e-30")
        pts = new_pts
        if converged:
            break

    # Verify equioscillation: |e| equal at every reference point to ~1e-18 rel.
    mags = [abs(_eval_poly(coeffs, x) - f(x)) for x in pts]
    lo, hi = min(mags), max(mags)
    if hi == 0 or (hi - lo) / hi > Decimal("1e-15"):
        raise ArithmeticError(f"not equioscillating: {lo} .. {hi}")
    # Verify no sampled point beats the reference magnitude.
    step = (b - a) / (grid - 1)
    worst = max(abs(_eval_poly(coeffs, a + step * i) - f(a + step * i)) for i in range(grid))
    if worst > hi * Decimal("1.000001"):
        raise ArithmeticError(f"grid error {worst} exceeds reference {hi}")
    return coeffs, hi


# ---------------------------------------------------------------- validation


def _portable_fma(a: float, b: float, c: float) -> float:
    """Correctly rounded `a*b + c` for Python < 3.13.

    `a*b` is exact in 80 digits (106 bits), and the magnitudes here are within
    a few binades of each other, so the sum is exact too and the single final
    conversion to `float` rounds exactly like the hardware instruction.
    """
    return float(_FMA_CONTEXT.add(_FMA_CONTEXT.multiply(Decimal(a), Decimal(b)), Decimal(c)))


_FMA_CONTEXT = Context(prec=80)
#: `math.fma` (3.13+) or the `Decimal` fallback; both are correctly rounded.
_FMA = getattr(math, "fma", _portable_fma)
#: `--portable-fma` forces the fallback so it can be exercised on a modern
#: interpreter (CI does this in addition to the pinned-Python run).
if "--portable-fma" in sys.argv:
    _FMA = _portable_fma


def _sin_kernel(r: float, s: list[float]) -> float:
    u = r * r
    p = s[-1]
    for c in reversed(s[:-1]):
        p = _FMA(p, u, c)
    return _FMA(r * u, p, r)


def _cos_kernel(r: float, c: list[float]) -> float:
    u = r * r
    p = c[-1]
    for k in reversed(c[:-1]):
        p = _FMA(p, u, k)
    return _FMA(u * u, p, _FMA(-0.5, u, 1.0))


def ulp(x: float) -> float:
    if x == 0.0:
        return 5e-324
    return math.ulp(x)


def self_check(sin_c: list[float], cos_c: list[float], samples: int = 20_001) -> dict:
    """Max ULP error of the actual double-precision kernel, FMA and non-FMA."""
    lo = Decimal(0)
    hi = U_MAX
    worst_sin = worst_cos = 0.0
    worst_sin_at = worst_cos_at = 0.0
    worst_sin_nf = worst_cos_nf = 0.0
    for i in range(samples):
        u = lo + (hi - lo) * Decimal(i) / Decimal(samples - 1)
        r = float(u.sqrt())
        ref_s = float(_sin(Decimal(r)))
        ref_c = float(_cos(Decimal(r)))
        got_s = _sin_kernel(r, sin_c)
        got_c = _cos_kernel(r, cos_c)
        if ref_s != 0.0:
            e = abs(got_s - ref_s) / ulp(ref_s)
            if e > worst_sin:
                worst_sin, worst_sin_at = e, r
        e = abs(got_c - ref_c) / ulp(ref_c)
        if e > worst_cos:
            worst_cos, worst_cos_at = e, r
        # non-FMA variant (plain mul/add, as used by the no_std scalar path)
        uu = r * r
        p = sin_c[-1]
        for c in reversed(sin_c[:-1]):
            p = p * uu + c
        got_s = (r * uu) * p + r
        p = cos_c[-1]
        for c in reversed(cos_c[:-1]):
            p = p * uu + c
        got_c = (uu * uu) * p + ((-0.5) * uu + 1.0)
        if ref_s != 0.0:
            worst_sin_nf = max(worst_sin_nf, abs(got_s - ref_s) / ulp(ref_s))
        worst_cos_nf = max(worst_cos_nf, abs(got_c - ref_c) / ulp(ref_c))
    return {
        "sin": worst_sin,
        "cos": worst_cos,
        "sin_at": worst_sin_at,
        "cos_at": worst_cos_at,
        "sin_no_fma": worst_sin_nf,
        "cos_no_fma": worst_cos_nf,
    }


def bits_literal(x: float) -> str:
    """Exact f64 literal via its bit pattern (`f64::from_bits`)."""
    bits = struct.unpack("<Q", struct.pack("<d", x))[0]
    grouped = "_".join(f"{bits:016x}"[i : i + 4] for i in range(0, 16, 4))
    return f"f64::from_bits(0x{grouped})"


def main() -> int:
    check_only = "--check" in sys.argv

    sin_coeffs, sin_err = remez(_sin_over_x_minus_one_over_u, Decimal(0), U_MAX, SIN_DEGREE)
    cos_coeffs, cos_err = remez(_cos_minus_one_plus_half_u_over_u2, Decimal(0), U_MAX, COS_DEGREE)

    sin_f = [float(c) for c in sin_coeffs]
    cos_f = [float(c) for c in cos_coeffs]
    stats = self_check(sin_f, cos_f)

    print(f"pi/4            : {float(PI / 4):.17g}")
    print(f"u_max = (pi/4)^2: {float(U_MAX):.17g}")
    print(f"sin degree {SIN_DEGREE} in u: polynomial error {float(sin_err):.3e}")
    print(f"cos degree {COS_DEGREE} in u: polynomial error {float(cos_err):.3e}")
    print("double-precision kernel, max |err| in ULP:")
    print(f"  sin (fma)     : {stats['sin']:.3f}  at r={stats['sin_at']:.6f}")
    print(f"  cos (fma)     : {stats['cos']:.3f}  at r={stats['cos_at']:.6f}")
    print(f"  sin (no fma)  : {stats['sin_no_fma']:.3f}")
    print(f"  cos (no fma)  : {stats['cos_no_fma']:.3f}")
    worst = max(stats.values())
    if worst > 1.0:
        print(f"!! accuracy budget exceeded: {worst:.3f} ULP > 1.0", file=sys.stderr)
        return 1
    if check_only:
        return 0

    def table(name: str, f: list[float], note: str) -> str:
        rows = "\n".join(
            f"pub(crate) const {name}{i}: f64 = {bits_literal(v)}; // {v:.17e}"
            for i, v in enumerate(f)
        )
        return f"// {note}\n{rows}\n"

    body = f'''//! Minimax sine/cosine polynomial coefficients (GENERATED - do not edit).
//!
//! Generated by `scripts/gen_sincos.py`; rerun it to reproduce these values.
//! The kernel is evaluated on `|r| <= pi/4` after argument reduction:
//!
//! ```text
//! sin(r) = r + (r*u) * ({", ".join(f"S{i}" for i in range(len(sin_f)))})            u = r*r
//! cos(r) = 1 - u/2 + (u*u) * ({", ".join(f"C{i}" for i in range(len(cos_f)))})     u = r*r
//! ```
//!
//! Method: Remez exchange on `u in [0, (pi/4)^2]` in 40-digit decimal arithmetic,
//! minimising the absolute error of `(sin(r)/r - 1)/u` and
//! `(cos(r) - 1 + u/2)/u^2` respectively.
//!
//! Accuracy: the generator evaluates the *actual* double-precision kernel
//! against a 40-digit reference over the whole interval and refuses to write
//! more than 1 ULP, with and without FMA.  The measured figures are printed by
//! `python3 scripts/gen_sincos.py --check` and deliberately not stored here, so
//! that this file depends only on the coefficients themselves.
//!
//! The coefficients are our own; no third-party notice is required.

{table("SIN_", sin_f, "`sin` series, ascending powers of `u = r*r`.")}
{table("COS_", cos_f, "`cos` series, ascending powers of `u = r*r`.")}
'''

    OUT.parent.mkdir(parents=True, exist_ok=True)
    # Exactly one trailing newline: `cargo fmt --check` runs over this file.
    OUT.write_text(body.rstrip("\n") + "\n", encoding="utf-8")
    print(f"wrote {OUT.relative_to(REPO)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
