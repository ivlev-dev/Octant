//! Root search core: adaptive angular guard, bracketing, Brent refinement,
//! tangency detection and deterministic in-place result ordering.

use core::cmp::Ordering;
use core::f64::consts::{PI, TAU};
use core::marker::PhantomData;

use octant_time::{Epoch, Tdb};

use crate::error::EventsError;
use crate::math::wrap_pi;
use crate::window::{Grid, SearchOptions};

/// Maximum number of angle targets handled in one pass (four lunar phases).
const MAX_TARGETS: usize = 4;

/// Deterministic evaluation budget shared by grid, adaptive and refinement
/// evaluations.
pub(crate) struct Budget {
    used: usize,
    max: usize,
}

impl Budget {
    pub(crate) fn new(max: usize) -> Self {
        Self { used: 0, max }
    }

    pub(crate) fn take<E>(&mut self) -> Result<(), EventsError<E>> {
        if self.used >= self.max {
            Err(EventsError::BudgetExceeded)
        } else {
            self.used += 1;
            Ok(())
        }
    }
}

/// Source of wrapped angle `theta(t)` used by the root engine.
pub(crate) trait ThetaSource<E> {
    fn theta(
        &mut self,
        grid: &Grid,
        budget: &mut Budget,
        offset: f64,
    ) -> Result<f64, EventsError<E>>;
}

/// Scalar angular closure `f(t)` (radians).
pub(crate) struct ScalarSource<F> {
    pub(crate) f: F,
}

impl<F, E> ThetaSource<E> for ScalarSource<F>
where
    F: FnMut(Epoch<Tdb>) -> Result<f64, E>,
{
    fn theta(
        &mut self,
        grid: &Grid,
        budget: &mut Budget,
        offset: f64,
    ) -> Result<f64, EventsError<E>> {
        budget.take::<E>()?;
        let epoch = grid.epoch_at::<E>(offset)?;
        let value = (self.f)(epoch).map_err(EventsError::Source)?;
        if !value.is_finite() {
            return Err(EventsError::NonFinite);
        }
        Ok(wrap_pi(value))
    }
}

/// Pair of angle closures `(theta_a(t), theta_b(t))`.
pub(crate) struct PairSource<F> {
    pub(crate) f: F,
}

impl<F, E> PairSource<F>
where
    F: FnMut(Epoch<Tdb>) -> Result<(f64, f64), E>,
{
    pub(crate) fn angles(
        &mut self,
        grid: &Grid,
        budget: &mut Budget,
        offset: f64,
    ) -> Result<(f64, f64), EventsError<E>> {
        budget.take::<E>()?;
        let epoch = grid.epoch_at::<E>(offset)?;
        let (a, b) = (self.f)(epoch).map_err(EventsError::Source)?;
        if !a.is_finite() || !b.is_finite() {
            return Err(EventsError::NonFinite);
        }
        Ok((a, b))
    }
}

impl<F, E> ThetaSource<E> for PairSource<F>
where
    F: FnMut(Epoch<Tdb>) -> Result<(f64, f64), E>,
{
    fn theta(
        &mut self,
        grid: &Grid,
        budget: &mut Budget,
        offset: f64,
    ) -> Result<f64, EventsError<E>> {
        let (a, b) = self.angles(grid, budget, offset)?;
        Ok(wrap_pi(a - b))
    }
}

/// A root hit in terms of scalar offset seconds from the window start.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pub(crate) offset: f64,
    pub(crate) target: usize,
    pub(crate) tangential: bool,
}

/// Control returned by the hit sink to optionally stop the scan early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    Continue,
    Stop,
}

#[derive(Clone, Copy, Debug)]
struct Leaf {
    left_offset: f64,
    left_theta: f64,
    right_offset: f64,
}

struct ScanCtx<'a, S, E, OnHit> {
    grid: &'a Grid,
    opts: &'a SearchOptions,
    targets: &'a [f64],
    src: &'a mut S,
    budget: &'a mut Budget,
    on_hit: &'a mut OnHit,
    prev: Option<Leaf>,
    node_count: usize,
    all_small: [bool; MAX_TARGETS],
    _marker: PhantomData<fn() -> E>,
}

impl<S, E, OnHit> ScanCtx<'_, S, E, OnHit>
where
    S: ThetaSource<E>,
    OnHit: FnMut(&mut S, &mut Budget, Hit) -> Result<Control, EventsError<E>>,
{
    fn observe_node(&mut self, theta: f64) {
        self.node_count += 1;
        for (k, target) in self.targets.iter().enumerate() {
            let g = wrap_pi(theta - *target);
            if g.abs() > self.opts.value_tol {
                self.all_small[k] = false;
            }
        }
    }

    fn emit(&mut self, hit: Hit) -> Result<Control, EventsError<E>> {
        (self.on_hit)(self.src, self.budget, hit)
    }

    fn eval(&mut self, offset: f64) -> Result<f64, EventsError<E>> {
        self.src.theta(self.grid, self.budget, offset)
    }

    fn process_leaf(
        &mut self,
        left: f64,
        tl: f64,
        right: f64,
        tr: f64,
    ) -> Result<Control, EventsError<E>> {
        let value_tol = self.opts.value_tol;
        let ntargets = self.targets.len();

        // Tangency / plateau check around the shared node between the
        // previous cell and this cell.
        if let Some(prev) = self.prev {
            let a = prev.left_offset;
            let mid = prev.right_offset;
            if a < mid && mid < right {
                let mut k = 0usize;
                while k < ntargets {
                    let target = match self.targets.get(k) {
                        Some(value) => *value,
                        None => break,
                    };
                    let gl = wrap_pi(prev.left_theta - target);
                    let gm = wrap_pi(tl - target);
                    let gr = wrap_pi(tr - target);
                    if gl.abs() <= value_tol && gm.abs() <= value_tol && gr.abs() <= value_tol {
                        return Err(EventsError::Ambiguous);
                    }
                    if gl != 0.0 && gm != 0.0 && gr != 0.0 {
                        let same_sign = (gl > 0.0) == (gm > 0.0) && (gm > 0.0) == (gr > 0.0);
                        if same_sign && gm.abs() <= gl.abs() && gm.abs() <= gr.abs() {
                            let (t_star, residual) = golden_min_abs_theta(
                                self.src,
                                self.grid,
                                self.budget,
                                target,
                                a,
                                right,
                                self.opts,
                            )?;
                            if residual <= value_tol {
                                let control = self.emit(Hit {
                                    offset: t_star,
                                    target: k,
                                    tangential: true,
                                })?;
                                if control == Control::Stop {
                                    return Ok(Control::Stop);
                                }
                            } else if residual <= 10.0 * value_tol {
                                return Err(EventsError::Ambiguous);
                            }
                        }
                    }
                    k += 1;
                }
            }
        }

        // Boundary local minima of |g|: the triple check above only sees
        // interior shared nodes, so the first and last leaf cells would
        // otherwise miss a tangency whose minimum is closest to `start` or
        // `end`. A single-leaf grid has no triple at all and checks any
        // same-sign minimum in that cell.
        let at_start = self.prev.is_none();
        let at_end = right == self.grid.span_seconds;
        if at_start || at_end {
            let single_leaf = at_start && at_end;
            let mut k = 0usize;
            while k < ntargets {
                let target = match self.targets.get(k) {
                    Some(value) => *value,
                    None => break,
                };
                let gl = wrap_pi(tl - target);
                let gr = wrap_pi(tr - target);
                if gl == 0.0 || gr == 0.0 || (gl > 0.0) != (gr > 0.0) {
                    k += 1;
                    continue;
                }
                let candidate = if single_leaf {
                    true
                } else if at_start {
                    // Strict comparison avoids double-reporting the same
                    // minimum through the adjacent interior node triple.
                    gl.abs() < gr.abs()
                } else {
                    gr.abs() < gl.abs()
                };
                if !candidate {
                    k += 1;
                    continue;
                }
                let (t_star, residual) = golden_min_abs_theta(
                    self.src,
                    self.grid,
                    self.budget,
                    target,
                    left,
                    right,
                    self.opts,
                )?;
                let near_excluded_end = (at_end || single_leaf)
                    && right == self.grid.span_seconds
                    && t_star >= self.grid.span_seconds - self.opts.time_tol_seconds;
                if near_excluded_end {
                    k += 1;
                    continue;
                }
                if residual <= value_tol {
                    let control = self.emit(Hit {
                        offset: t_star,
                        target: k,
                        tangential: true,
                    })?;
                    if control == Control::Stop {
                        return Ok(Control::Stop);
                    }
                } else if residual <= 10.0 * value_tol {
                    return Err(EventsError::Ambiguous);
                }
                k += 1;
            }
        }

        // Node roots and sign-change brackets in this leaf cell.
        let mut k = 0usize;
        while k < ntargets {
            let target = match self.targets.get(k) {
                Some(value) => *value,
                None => break,
            };
            let ga = wrap_pi(tl - target);
            let gb = wrap_pi(tr - target);
            if ga == 0.0 {
                let control = self.emit(Hit {
                    offset: left,
                    target: k,
                    tangential: false,
                })?;
                if control == Control::Stop {
                    return Ok(Control::Stop);
                }
                k += 1;
                continue;
            }
            if gb == 0.0 {
                // Interior right nodes are handled as the left node of the
                // next leaf; the final node equals `end` and is exclusive.
                k += 1;
                continue;
            }
            if (ga > 0.0) != (gb > 0.0) {
                let sum = ga.abs() + gb.abs();
                if sum >= PI {
                    let wrap_limit = TAU - self.opts.angular_guard_rad - 1.0e-9;
                    if sum >= wrap_limit {
                        k += 1;
                        continue;
                    }
                    return Err(EventsError::Ambiguous);
                }
                let root = brent_theta(
                    self.src,
                    self.grid,
                    self.budget,
                    target,
                    left,
                    right,
                    ga,
                    gb,
                    self.opts,
                )?;
                let control = self.emit(Hit {
                    offset: root,
                    target: k,
                    tangential: false,
                })?;
                if control == Control::Stop {
                    return Ok(Control::Stop);
                }
            }
            k += 1;
        }

        self.prev = Some(Leaf {
            left_offset: left,
            left_theta: tl,
            right_offset: right,
        });
        Ok(Control::Continue)
    }

    fn scan_cell(
        &mut self,
        left: f64,
        tl: f64,
        right: f64,
        tr: f64,
        depth: u32,
    ) -> Result<Control, EventsError<E>> {
        let change = wrap_pi(tr - tl).abs();
        if change > self.opts.angular_guard_rad {
            if depth >= u32::from(self.opts.max_depth) {
                return Err(EventsError::Ambiguous);
            }
            let middle = 0.5 * (left + right);
            if !(middle > left && middle < right) {
                return Err(EventsError::Ambiguous);
            }
            let tm = self.eval(middle)?;
            self.observe_node(tm);
            let control = self.scan_cell(left, tl, middle, tm, depth + 1)?;
            if control == Control::Stop {
                return Ok(Control::Stop);
            }
            return self.scan_cell(middle, tm, right, tr, depth + 1);
        }
        self.process_leaf(left, tl, right, tr)
    }
}

fn eval_target<S, E>(
    src: &mut S,
    grid: &Grid,
    budget: &mut Budget,
    target: f64,
    offset: f64,
) -> Result<f64, EventsError<E>>
where
    S: ThetaSource<E>,
{
    let theta = src.theta(grid, budget, offset)?;
    let g = wrap_pi(theta - target);
    if g.is_finite() {
        Ok(g)
    } else {
        Err(EventsError::NonFinite)
    }
}

#[allow(clippy::too_many_arguments)]
fn brent_theta<S, E>(
    src: &mut S,
    grid: &Grid,
    budget: &mut Budget,
    target: f64,
    mut a: f64,
    mut b: f64,
    mut fa: f64,
    mut fb: f64,
    opts: &SearchOptions,
) -> Result<f64, EventsError<E>>
where
    S: ThetaSource<E>,
{
    if fa == 0.0 {
        return Ok(a);
    }
    if fb == 0.0 {
        return Ok(b);
    }
    if (fa > 0.0) == (fb > 0.0) {
        return Err(EventsError::NoConvergence);
    }
    if fa.abs() < fb.abs() {
        core::mem::swap(&mut a, &mut b);
        core::mem::swap(&mut fa, &mut fb);
    }
    let mut c = a;
    let mut fc = fa;
    let mut d = b - a;
    let mut e = d;
    let tol = opts.time_tol_seconds;

    for _ in 0..opts.max_iter {
        if fb == 0.0 {
            return Ok(b);
        }
        if (fb > 0.0 && fc > 0.0) || (fb < 0.0 && fc < 0.0) {
            c = a;
            fc = fa;
            d = b - a;
            e = d;
        }
        if fc.abs() < fb.abs() {
            let old_b = b;
            let old_fb = fb;
            a = old_b;
            fa = old_fb;
            b = c;
            fb = fc;
            c = old_b;
            fc = old_fb;
        }
        if (c - b).abs() <= tol {
            return Ok(0.5 * (b + c));
        }
        let tol1 = 2.0 * f64::EPSILON * b.abs() + 0.5 * tol;
        let xm = 0.5 * (c - b);
        let mut use_interp = false;
        let mut p = 0.0;
        let mut q = 1.0;
        if e.abs() >= tol1 && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (mut pp, mut qq) = if a == c {
                (2.0 * xm * s, 1.0 - s)
            } else {
                let q0 = fa / fc;
                let r = fb / fc;
                (
                    s * (2.0 * xm * q0 * (q0 - r) - (b - a) * (r - 1.0)),
                    (q0 - 1.0) * (r - 1.0) * (s - 1.0),
                )
            };
            if pp > 0.0 {
                qq = -qq;
            } else {
                pp = -pp;
            }
            let min1 = 3.0 * xm * qq - (tol1 * qq).abs();
            let min2 = (e * qq).abs();
            if pp.is_finite() && qq.is_finite() && qq != 0.0 && 2.0 * pp < min1.min(min2) {
                use_interp = true;
                p = pp;
                q = qq;
            }
        }
        if use_interp {
            d = p / q;
            e = d;
        } else {
            d = xm;
            e = d;
        }
        a = b;
        fa = fb;
        let mut new_b = if d.abs() > tol1 {
            b + d
        } else if xm >= 0.0 {
            b + tol1
        } else {
            b - tol1
        };
        let lo = if b < c { b } else { c };
        let hi = if b < c { c } else { b };
        if !new_b.is_finite() || new_b <= lo || new_b >= hi {
            new_b = 0.5 * (b + c);
        }
        if new_b == b || new_b == c {
            return Ok(0.5 * (b + c));
        }
        b = new_b;
        fb = eval_target(src, grid, budget, target, b)?;
        if fb == 0.0 {
            return Ok(b);
        }
    }
    if (c - b).abs() <= tol {
        Ok(0.5 * (b + c))
    } else {
        Err(EventsError::NoConvergence)
    }
}

#[allow(clippy::too_many_arguments)]
fn golden_min_abs_theta<S, E>(
    src: &mut S,
    grid: &Grid,
    budget: &mut Budget,
    target: f64,
    mut a: f64,
    mut b: f64,
    opts: &SearchOptions,
) -> Result<(f64, f64), EventsError<E>>
where
    S: ThetaSource<E>,
{
    const GOLDEN: f64 = 0.618_033_988_749_894_9;
    let tol = opts.time_tol_seconds;
    let eval = |src: &mut S, budget: &mut Budget, x: f64| -> Result<f64, EventsError<E>> {
        let g = eval_target(src, grid, budget, target, x)?;
        Ok(g.abs())
    };

    if (b - a).abs() <= tol {
        let m = 0.5 * (a + b);
        let gm = eval(src, budget, m)?;
        return Ok((m, gm));
    }
    let mut c = b - GOLDEN * (b - a);
    let mut d = a + GOLDEN * (b - a);
    let mut fc = eval(src, budget, c)?;
    let mut fd = eval(src, budget, d)?;
    for _ in 0..opts.max_iter {
        if (b - a).abs() <= tol {
            let m = 0.5 * (a + b);
            let gm = eval(src, budget, m)?;
            return Ok((m, gm));
        }
        if fc <= fd {
            b = d;
            d = c;
            fd = fc;
            c = b - GOLDEN * (b - a);
            fc = eval(src, budget, c)?;
        } else {
            a = c;
            c = d;
            fc = fd;
            d = a + GOLDEN * (b - a);
            fd = eval(src, budget, d)?;
        }
    }
    if (b - a).abs() <= tol {
        let m = 0.5 * (a + b);
        let gm = eval(src, budget, m)?;
        Ok((m, gm))
    } else {
        Err(EventsError::NoConvergence)
    }
}

/// Runs the guarded angle-root scan over a validated grid.
pub(crate) fn scan_theta<S, E, OnHit>(
    grid: &Grid,
    opts: &SearchOptions,
    targets: &[f64],
    src: &mut S,
    budget: &mut Budget,
    on_hit: &mut OnHit,
) -> Result<(), EventsError<E>>
where
    S: ThetaSource<E>,
    OnHit: FnMut(&mut S, &mut Budget, Hit) -> Result<Control, EventsError<E>>,
{
    if targets.is_empty() {
        return Ok(());
    }
    if targets.len() > MAX_TARGETS {
        return Err(EventsError::InvalidOptions);
    }
    let mut ctx = ScanCtx {
        grid,
        opts,
        targets,
        src,
        budget,
        on_hit,
        prev: None,
        node_count: 0,
        all_small: [true; MAX_TARGETS],
        _marker: PhantomData,
    };

    let mut left_offset = 0.0;
    let mut left_theta = ctx.eval(left_offset)?;
    ctx.observe_node(left_theta);
    let mut index = 0usize;
    while index < grid.intervals {
        let right_offset = grid.node_offset(index + 1);
        let right_theta = ctx.eval(right_offset)?;
        ctx.observe_node(right_theta);
        let control = ctx.scan_cell(left_offset, left_theta, right_offset, right_theta, 0)?;
        if control == Control::Stop {
            return Ok(());
        }
        left_offset = right_offset;
        left_theta = right_theta;
        index += 1;
    }
    if ctx.node_count >= 2 {
        for flag in ctx.all_small.iter().take(targets.len()) {
            if *flag {
                return Err(EventsError::Ambiguous);
            }
        }
    }
    Ok(())
}

/// Ordering key implemented by all output event records.
pub(crate) trait EventSortKey: Copy {
    fn epoch(&self) -> Epoch<Tdb>;
    fn rank(&self) -> u8;
}

fn key_before<T: EventSortKey>(a: T, b: T) -> bool {
    match a.epoch().partial_cmp(&b.epoch()) {
        Some(Ordering::Less) => true,
        Some(Ordering::Greater) => false,
        _ => a.rank() < b.rank(),
    }
}

fn within_seconds(a: Epoch<Tdb>, b: Epoch<Tdb>, tol: f64) -> bool {
    if !tol.is_finite() || tol <= 0.0 {
        return false;
    }
    if a == b {
        return true;
    }
    if a < b {
        match b.difference(a) {
            Ok(delta) => delta.to_seconds().abs() <= tol,
            Err(_) => false,
        }
    } else {
        match a.difference(b) {
            Ok(delta) => delta.to_seconds().abs() <= tol,
            Err(_) => false,
        }
    }
}

/// Sorts events by epoch (then deterministic rank), removes exact duplicate
/// target events, and checks for unresolved ambiguity between nearby targets.
pub(crate) fn finalize_events<T, E>(
    out: &mut [T],
    count: usize,
    opts: &SearchOptions,
    min_separation_seconds: Option<f64>,
) -> Result<usize, EventsError<E>>
where
    T: EventSortKey,
{
    if count == 0 {
        return Ok(0);
    }
    let slice = out.get_mut(..count).ok_or(EventsError::TooManyEvents)?;
    if slice.len() > 1 {
        let mut i = 1usize;
        while i < slice.len() {
            let key = match slice.get(i).copied() {
                Some(value) => value,
                None => break,
            };
            let mut j = i;
            while j > 0 {
                let prev = match slice.get(j - 1).copied() {
                    Some(value) => value,
                    None => break,
                };
                if key_before(key, prev) {
                    if let Some(slot) = slice.get_mut(j) {
                        *slot = prev;
                    }
                    j -= 1;
                } else {
                    break;
                }
            }
            if let Some(slot) = slice.get_mut(j) {
                *slot = key;
            }
            i += 1;
        }
    }

    let mut write = 0usize;
    let mut prev: Option<T> = None;
    let mut read = 0usize;
    while read < slice.len() {
        let cur = match slice.get(read).copied() {
            Some(value) => value,
            None => break,
        };
        let mut skip = false;
        if let Some(p) = prev {
            if cur.epoch() == p.epoch() {
                if cur.rank() != p.rank() {
                    return Err(EventsError::Ambiguous);
                }
                skip = true;
            } else {
                let close = within_seconds(cur.epoch(), p.epoch(), opts.time_tol_seconds);
                if close {
                    if cur.rank() != p.rank() {
                        return Err(EventsError::Ambiguous);
                    }
                    // A refinement duplicate of the same target/tangency:
                    // keep the first event and do not emit it twice.
                    skip = true;
                } else if let Some(limit) = min_separation_seconds {
                    if within_seconds(cur.epoch(), p.epoch(), limit) {
                        return Err(EventsError::Ambiguous);
                    }
                }
            }
        }
        if !skip {
            if let Some(slot) = slice.get_mut(write) {
                *slot = cur;
            }
            write += 1;
            prev = Some(cur);
        }
        read += 1;
    }
    Ok(write)
}
