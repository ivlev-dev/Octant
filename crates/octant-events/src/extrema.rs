//! Local extremum search (minimum separation, greatest elongation) using
//! angular direction guards and golden-section minimization/maximization.

use core::marker::PhantomData;

use octant_time::{Epoch, Tdb};

use crate::coords::DirectionPair;
use crate::error::EventsError;
use crate::root::{Budget, Control};
use crate::window::{Grid, SearchOptions};

/// Source of a pair of unit directions at a TDB epoch.
pub(crate) struct DirectionSource<F> {
    pub(crate) f: F,
}

impl<F, E> DirectionSource<F>
where
    F: FnMut(Epoch<Tdb>) -> Result<DirectionPair, E>,
{
    pub(crate) fn pair(
        &mut self,
        grid: &Grid,
        budget: &mut Budget,
        offset: f64,
    ) -> Result<DirectionPair, EventsError<E>> {
        budget.take::<E>()?;
        let epoch = grid.epoch_at::<E>(offset)?;
        (self.f)(epoch).map_err(EventsError::Source)
    }
}

/// Whether a local extremum objective should be minimized or maximized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtremaMode {
    Minimum,
    Maximum,
}

/// Hit produced by the extrema scan; offset is in seconds from `start`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExtremaHit {
    pub(crate) offset: f64,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    offset: f64,
    pair: DirectionPair,
    value: f64,
}

struct ExtremaCtx<'a, S, E, OnExt> {
    grid: &'a Grid,
    opts: &'a SearchOptions,
    mode: ExtremaMode,
    src: &'a mut S,
    budget: &'a mut Budget,
    on_ext: &'a mut OnExt,
    prev_left: Option<Sample>,
    node_count: usize,
    first_value: Option<f64>,
    all_close: bool,
    _marker: PhantomData<fn() -> E>,
}

impl<S, E, OnExt> ExtremaCtx<'_, S, E, OnExt>
where
    S: ExtremaSource<E>,
    OnExt: FnMut(&mut S, &mut Budget, ExtremaHit) -> Result<Control, EventsError<E>>,
{
    fn observe_node(&mut self, value: f64) {
        if !value.is_finite() {
            self.all_close = false;
            return;
        }
        self.node_count += 1;
        match self.first_value {
            None => {
                self.first_value = Some(value);
            }
            Some(first) => {
                if (value - first).abs() > self.opts.value_tol {
                    self.all_close = false;
                }
            }
        }
    }

    fn sample(&mut self, offset: f64) -> Result<Sample, EventsError<E>> {
        let pair = self.src.pair_offset(self.grid, self.budget, offset)?;
        let value = pair.a.separation(pair.b);
        if !value.is_finite() {
            return Err(EventsError::NonFinite);
        }
        Ok(Sample {
            offset,
            pair,
            value,
        })
    }

    fn emit(&mut self, hit: ExtremaHit) -> Result<Control, EventsError<E>> {
        (self.on_ext)(self.src, self.budget, hit)
    }

    fn process_leaf(&mut self, left: Sample, right: Sample) -> Result<Control, EventsError<E>> {
        if let Some(prev_left) = self.prev_left {
            let mid = left;
            let (vl, vm, vr) = (prev_left.value, mid.value, right.value);
            let is_extreme = match self.mode {
                ExtremaMode::Minimum => {
                    vm + self.opts.value_tol < vl && vm + self.opts.value_tol < vr
                }
                ExtremaMode::Maximum => {
                    vm > vl + self.opts.value_tol && vm > vr + self.opts.value_tol
                }
            };
            if is_extreme && prev_left.offset < mid.offset && mid.offset < right.offset {
                let t_star = golden_extremum(
                    self.src,
                    self.grid,
                    self.budget,
                    self.mode,
                    prev_left.offset,
                    right.offset,
                    self.opts,
                )?;
                let control = self.emit(ExtremaHit { offset: t_star })?;
                if control == Control::Stop {
                    return Ok(Control::Stop);
                }
            }
        }
        self.prev_left = Some(left);
        Ok(Control::Continue)
    }

    fn scan_cell(
        &mut self,
        left: Sample,
        right: Sample,
        depth: u32,
    ) -> Result<Control, EventsError<E>> {
        let guard = self.opts.angular_guard_rad;
        let split = left.pair.a.separation(right.pair.a) > guard
            || left.pair.b.separation(right.pair.b) > guard;
        if split {
            if depth >= u32::from(self.opts.max_depth) {
                return Err(EventsError::Ambiguous);
            }
            let middle_offset = 0.5 * (left.offset + right.offset);
            if !(middle_offset > left.offset && middle_offset < right.offset) {
                return Err(EventsError::Ambiguous);
            }
            let middle = self.sample(middle_offset)?;
            self.observe_node(middle.value);
            let control = self.scan_cell(left, middle, depth + 1)?;
            if control == Control::Stop {
                return Ok(Control::Stop);
            }
            return self.scan_cell(middle, right, depth + 1);
        }
        self.process_leaf(left, right)
    }
}

/// Source abstraction for the extrema scan so the public sink can reuse the
/// same closure for derivative estimates.
pub(crate) trait ExtremaSource<E> {
    fn pair_offset(
        &mut self,
        grid: &Grid,
        budget: &mut Budget,
        offset: f64,
    ) -> Result<DirectionPair, EventsError<E>>;
}

impl<F, E> ExtremaSource<E> for DirectionSource<F>
where
    F: FnMut(Epoch<Tdb>) -> Result<DirectionPair, E>,
{
    fn pair_offset(
        &mut self,
        grid: &Grid,
        budget: &mut Budget,
        offset: f64,
    ) -> Result<DirectionPair, EventsError<E>> {
        self.pair(grid, budget, offset)
    }
}

fn eval_separation<S, E>(
    src: &mut S,
    grid: &Grid,
    budget: &mut Budget,
    offset: f64,
) -> Result<f64, EventsError<E>>
where
    S: ExtremaSource<E>,
{
    let pair = src.pair_offset(grid, budget, offset)?;
    let value = pair.a.separation(pair.b);
    if value.is_finite() {
        Ok(value)
    } else {
        Err(EventsError::NonFinite)
    }
}

fn golden_extremum<S, E>(
    src: &mut S,
    grid: &Grid,
    budget: &mut Budget,
    mode: ExtremaMode,
    mut a: f64,
    mut b: f64,
    opts: &SearchOptions,
) -> Result<f64, EventsError<E>>
where
    S: ExtremaSource<E>,
{
    const GOLDEN: f64 = 0.618_033_988_749_894_9;
    let tol = opts.time_tol_seconds;
    let eval = |src: &mut S, budget: &mut Budget, x: f64| -> Result<f64, EventsError<E>> {
        let v = eval_separation(src, grid, budget, x)?;
        Ok(match mode {
            ExtremaMode::Minimum => v,
            ExtremaMode::Maximum => -v,
        })
    };
    if (b - a).abs() <= tol {
        return Ok(0.5 * (a + b));
    }
    let mut c = b - GOLDEN * (b - a);
    let mut d = a + GOLDEN * (b - a);
    let mut fc = eval(src, budget, c)?;
    let mut fd = eval(src, budget, d)?;
    for _ in 0..opts.max_iter {
        if (b - a).abs() <= tol {
            return Ok(0.5 * (a + b));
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
        Ok(0.5 * (a + b))
    } else {
        Err(EventsError::NoConvergence)
    }
}

/// Scans a validated grid for internal local extrema of the separation angle.
pub(crate) fn scan_extrema<S, E, OnExt>(
    grid: &Grid,
    opts: &SearchOptions,
    mode: ExtremaMode,
    src: &mut S,
    budget: &mut Budget,
    on_ext: &mut OnExt,
) -> Result<(), EventsError<E>>
where
    S: ExtremaSource<E>,
    OnExt: FnMut(&mut S, &mut Budget, ExtremaHit) -> Result<Control, EventsError<E>>,
{
    let mut ctx = ExtremaCtx {
        grid,
        opts,
        mode,
        src,
        budget,
        on_ext,
        prev_left: None,
        node_count: 0,
        first_value: None,
        all_close: true,
        _marker: PhantomData,
    };

    let left_offset = 0.0;
    let mut left_sample = ctx.sample(left_offset)?;
    ctx.observe_node(left_sample.value);
    let mut index = 0usize;
    while index < grid.intervals {
        let right_offset = grid.node_offset(index + 1);
        let right_sample = ctx.sample(right_offset)?;
        ctx.observe_node(right_sample.value);
        let control = ctx.scan_cell(left_sample, right_sample, 0)?;
        if control == Control::Stop {
            return Ok(());
        }
        left_sample = right_sample;
        index += 1;
    }
    if ctx.node_count >= 2 && ctx.all_close {
        return Err(EventsError::Ambiguous);
    }
    Ok(())
}
