//! Macro that generates the public API of one VSOP87 variant.
//!
//! The generated module contains a typed `Body` enum, a zero-size-free
//! `Dataset` wrapper, an explicit `Extrapolating` view and the optional
//! `std`-only `File` loader.

macro_rules! define_vsop87_variant {
    (
        theory: $theory:expr,
        file: $file:literal,
        env: $env:literal,
        frame: $frame:expr,
        coordinates: $coordinates:expr,
        position: $position:ty,
        body_count: $body_count:expr,
        bodies: { $($body:ident => ($body_name:literal, $body_id:expr)),+ $(,)? }
    ) => {
        use octant_core::{Frame, JulianDate, State, Tdb};
            use octant_data::ids::{CoordinateSystem, TimeScale, Units};
            use octant_data::{Container, DataError, DataStore};

            #[cfg(all(
                feature = "std",
                any(feature = "mmap", feature = "copy-fallback")
            ))]
            use octant_data::{LoadError, Verify};

            const BODY_IDS: &[u16] = &[$($body_id),+];

            const SPEC: crate::dataset::TheorySpec = crate::dataset::TheorySpec {
                theory_id: $theory,
                frame: FRAME.id(),
                coordinate_system: COORDINATES.id(),
                units: Units::AuRad.id(),
                time_scale: TimeScale::Tdb.id(),
                bodies: BODY_IDS,
            };

            /// VSOP87 theory identifier of this variant.
            pub const THEORY_ID: u16 = $theory;

            /// Reference frame of this variant.
            pub const FRAME: Frame = $frame;

            /// Coordinate system of this variant.
            pub const COORDINATES: CoordinateSystem = $coordinates;

            /// Container file name of this variant.
            pub const FILE_NAME: &str = $file;

            /// Bodies provided by this variant.
            ///
            /// The enum is `#[non_exhaustive]`: future data releases may add a
            /// body without a breaking release. Match with a wildcard arm; use
            /// [`Body::ALL`] to iterate every body of the variant.
            #[non_exhaustive]
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
            pub enum Body {
                $(
                    #[doc = concat!("The ", $body_name, " body.")]
                    $body,
                )+
            }

            impl Body {
                /// Every body provided by this variant.
                pub const ALL: [Self; $body_count] = [$(Self::$body),+];

                /// Returns the human-readable body name.
                #[must_use]
                pub const fn name(self) -> &'static str {
                    match self {
                        $(Self::$body => $body_name),+
                    }
                }

                /// Returns the global container body identifier.
                #[must_use]
                pub const fn body_id(self) -> u16 {
                    match self {
                        $(Self::$body => $body_id),+
                    }
                }
            }

            /// A validated VSOP87 dataset borrowing its container bytes.
            ///
            /// The frame, coordinate system and unit pair are the constants
            /// [`FRAME`] and [`COORDINATES`] of this module (see the module
            /// documentation): coordinates are AU and radians, velocities
            /// AU/day and radians/day, time is [`JulianDate<Tdb>`]. Construction
            /// validates the container against this variant (theory id, frame,
            /// coordinate system, units, universal v4 linear per-term banks
            /// (including `ZERO_S`/`ZERO_C` logical zero planes), body
            /// set) and selects the `sin`/`cos` kernel once. A
            /// dataset is immutable and `Copy`, can be shared across threads,
            /// and evaluation allocates nothing and uses no mutable scratch.
            ///
            /// # Examples
            ///
            /// ```no_run
            /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
            /// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
            /// # {
            /// use octant_core::JulianDate;
            /// use octant_vsop87::vsop87::a::{Body, File};
            ///
            /// let file = File::open_from_env()?;
            /// let dataset = file.dataset()?;
            /// let state = dataset.state(Body::Earth, JulianDate::J2000)?;
            /// let _ = state.position.to_array();
            /// # }
            /// # Ok(())
            /// # }
            /// # #[cfg(not(all(feature = "vsop87a", feature = "mmap")))]
            /// # fn main() {}
            /// ```
            #[derive(Clone, Copy)]
            pub struct Dataset<'a> {
                container: Container<'a>,
                /// Kernel picked once at load time; see `docs/architecture.md`.
                kernel: octant_series::KernelSet,
                /// Parsed section metadata and planes, built once at load time.
                bodies: [crate::dataset::BodyCache<'a>; $body_count],
            }

            impl core::fmt::Debug for Dataset<'_> {
                fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                    f.debug_struct("Dataset")
                        .field("container", &self.container)
                        .field("kernel", &self.kernel)
                        .finish_non_exhaustive()
                }
            }

            impl<'a> Dataset<'a> {
                fn build_checked(container: Container<'a>) -> Result<Self, DataError> {
                    let (bodies, max_argument) =
                        crate::dataset::build_checked::<$body_count>(&container, &SPEC)?;
                    let kernel = octant_series::KernelSet::select(max_argument);
                    Ok(Self {
                        container,
                        kernel,
                        bodies,
                    })
                }

                fn body_cache(&self, body_id: u16) -> &crate::dataset::BodyCache<'a> {
                    let index = BODY_IDS
                        .iter()
                        .position(|id| *id == body_id)
                        .unwrap_or(0);
                    &self.bodies[index]
                }

                /// Parses and validates a container from a byte slice.
                ///
                /// The payload SHA-256 (`bytes[128..]`) is verified. Container
                /// bytes may be unaligned or foreign-endian: the evaluator
                /// decodes them through bounded stack chunks when zero-copy
                /// slices are not available.
                ///
                /// # Errors
                ///
                /// Returns [`DataError`] when the container is malformed, the
                /// payload checksum fails, the theory id/frame/coordinate
                /// system/units/time scale/time unit/series kind does not match
                /// this variant, the term schema or bank version is unsupported,
                /// a term coefficient is non-finite, or a required body is
                /// missing.
                ///
                /// # Examples
                ///
                /// ```no_run
                /// # #[cfg(all(feature = "vsop87a", feature = "std"))]
                /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
                /// # {
                /// use octant_core::JulianDate;
                /// use octant_vsop87::vsop87::a::{Body, Dataset};
                ///
                /// let bytes = std::fs::read("path/to/vsop87a.octant")?;
                /// let dataset = Dataset::from_bytes(&bytes)?;
                /// let _state = dataset.state(Body::Earth, JulianDate::J2000)?;
                /// # }
                /// # Ok(())
                /// # }
                /// # #[cfg(not(all(feature = "vsop87a", feature = "std")))]
                /// # fn main() {}
                /// ```
                pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError> {
                    let container =
                        Container::parse(bytes, octant_data::Verify::Payload)?;
                    Self::build_checked(container)
                }

                /// Builds a dataset from an already parsed container, applying
                /// the variant-level checks once.
                ///
                /// Used by the file loader so a `Verify::Payload` open parses
                /// and validates the container once instead of parsing the
                /// bytes a second time after the checksum pass.
                #[cfg(all(
                    feature = "std",
                    any(feature = "mmap", feature = "copy-fallback")
                ))]
                pub(crate) fn from_container(container: Container<'a>) -> Result<Self, DataError> {
                    Self::build_checked(container)
                }

                /// Parses a container with structural validation only.
                ///
                /// Used by [`File::dataset`] once the file loader has applied
                /// its verification mode (`Verify::Payload` or the explicit
                /// `Verify::HeaderOnly` opt-in). Structural validation and
                /// variant checks still run.
                #[cfg(all(
                    feature = "std",
                    any(feature = "mmap", feature = "copy-fallback")
                ))]
                pub(crate) fn from_verified_bytes(
                    bytes: &'a [u8],
                ) -> Result<Self, DataError> {
                    let container =
                        Container::parse(bytes, octant_data::Verify::HeaderOnly)?;
                    Self::build_checked(container)
                }

                /// Parses and validates a container from any data store.
                ///
                /// This is the `no_std` entry point for an mmap or copied store
                /// implementing [`DataStore`].
                ///
                /// # Errors
                ///
                /// See [`Dataset::from_bytes`].
                pub fn from_store<S>(store: &'a S) -> Result<Self, DataError>
                where
                    S: DataStore + ?Sized,
                {
                    let container =
                        Container::parse(store.as_bytes(), octant_data::Verify::Payload)?;
                    Self::build_checked(container)
                }

                /// Returns the underlying container view.
                ///
                /// The view exposes the header and section table, including the
                /// per-body validity windows stored in the container (also
                /// available through [`octant_data::Container::body_validity`]).
                #[must_use]
                pub fn container(&self) -> &Container<'a> {
                    &self.container
                }

                /// Returns the dataset-wide validity window in JD (TDB), when
                /// every body of this variant shares it.
                ///
                /// VSOP87 stores the validity interval per body in the container
                /// sections; the parser guarantees that all sections of one body
                /// agree. This accessor returns `Some((start_jd, end_jd))` only
                /// when every body in this variant has the same stored interval,
                /// and `None` when the bodies have different windows (as in the
                /// shipped VSOP87 containers, where Jupiter/Saturn are ±2000
                /// years while Uranus/Neptune are ±6000 years). Read per-body
                /// windows with
                /// [`Dataset::container`] and
                /// [`octant_data::Container::body_validity`].
                #[must_use]
                pub fn validity(&self) -> Option<(f64, f64)> {
                    crate::dataset::common_validity(&self.bodies)
                }

                /// Evaluates the position of `body` at `time`.
                ///
                /// Returns this variant's position type (Cartesian AU components
                /// or spherical radians/AU; see the module documentation and
                /// [`FRAME`]/[`COORDINATES`]). Time is
                /// [`JulianDate<Tdb>`](octant_core::JulianDate). Evaluation
                /// allocates nothing and is thread-safe on a shared `&Dataset`.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::OutOfRange`] when `time` lies
                /// outside the body's validity interval (inclusive bounds).
                ///
                /// # Examples
                ///
                /// ```no_run
                /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
                /// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
                /// # {
                /// use octant_core::JulianDate;
                /// use octant_vsop87::vsop87::a::{Body, File};
                ///
                /// let file = File::open_from_env()?;
                /// let dataset = file.dataset()?;
                /// let position = dataset.position(Body::Mars, JulianDate::J2000)?;
                /// println!("x = {:.9} AU", position.x);
                /// # }
                /// # Ok(())
                /// # }
                /// # #[cfg(not(all(feature = "vsop87a", feature = "mmap")))]
                /// # fn main() {}
                /// ```
                pub fn position(
                    &self,
                    body: Body,
                    time: JulianDate<Tdb>,
                ) -> Result<$position, crate::EvalError> {
                    let body_id = body.body_id();
                    let cache = self.body_cache(body_id);
                    crate::dataset::ensure_in_range(cache, body_id, time.to_jd())?;
                    let position = crate::dataset::position(
                        self.kernel,
                        cache,
                        crate::dataset::time_argument(time),
                    );
                    Ok(<$position>::new(position[0], position[1], position[2]))
                }

                /// Evaluates position and analytical velocity of `body`.
                ///
                /// Returns a [`State`] in this variant's frame and coordinate
                /// type: position in AU/radians, analytical velocity in
                /// AU/day/radians/day. The velocity is the term-by-term
                /// derivative of the series with respect to the Julian
                /// millennium, divided by 365250 days.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::OutOfRange`] when `time` lies
                /// outside the body's validity interval.
                ///
                /// # Examples
                ///
                /// ```no_run
                /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
                /// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
                /// # {
                /// use octant_core::JulianDate;
                /// use octant_vsop87::vsop87::a::{Body, File};
                ///
                /// let file = File::open_from_env()?;
                /// let dataset = file.dataset()?;
                /// let state = dataset.state(Body::Earth, JulianDate::J2000)?;
                /// println!("x = {:.9} AU, vx = {:.12} AU/day", state.position.x, state.velocity.x);
                /// # }
                /// # Ok(())
                /// # }
                /// # #[cfg(not(all(feature = "vsop87a", feature = "mmap")))]
                /// # fn main() {}
                /// ```
                pub fn state(
                    &self,
                    body: Body,
                    time: JulianDate<Tdb>,
                ) -> Result<State<$position>, crate::EvalError> {
                    let body_id = body.body_id();
                    let cache = self.body_cache(body_id);
                    crate::dataset::ensure_in_range(cache, body_id, time.to_jd())?;
                    let (position, velocity) = crate::dataset::state(
                        self.kernel,
                        cache,
                        crate::dataset::time_argument(time),
                    );
                    Ok(State::new(
                        <$position>::new(position[0], position[1], position[2]),
                        <$position>::new(velocity[0], velocity[1], velocity[2]),
                    ))
                }

                /// Evaluates position and velocity of one body for many times.
                ///
                /// `out` must have the same length as `times`. Every time is
                /// validated before anything is written, so a length or range
                /// error leaves `out` untouched. The call allocates nothing and
                /// works on `no_std`.
                ///
                /// Four times are evaluated per pass, sharing the decoded
                /// coefficient planes; results match [`Dataset::state`] up to
                /// the last bits of the `sin`/`cos` kernel.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::LengthMismatch`] when the slices
                /// differ in length and [`crate::EvalError::OutOfRange`] when a
                /// time lies outside the body's validity interval.
                ///
                /// # Examples
                ///
                /// ```no_run
                /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
                /// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
                /// # {
                /// use octant_core::JulianDate;
                /// use octant_vsop87::vsop87::a::{Body, File};
                ///
                /// let file = File::open_from_env()?;
                /// let dataset = file.dataset()?;
                /// let times = [JulianDate::J2000];
                /// let mut out = vec![dataset.state(Body::Earth, times[0])?; times.len()];
                /// dataset.states_into(Body::Earth, &times, &mut out)?;
                /// # let _ = &mut out;
                /// # }
                /// # Ok(())
                /// # }
                /// # #[cfg(not(all(feature = "vsop87a", feature = "mmap")))]
                /// # fn main() {}
                /// ```
                pub fn states_into(
                    &self,
                    body: Body,
                    times: &[JulianDate<Tdb>],
                    out: &mut [State<$position>],
                ) -> Result<(), crate::EvalError> {
                    self.states_into_impl(body, times, out, true)
                }

                fn states_into_impl(
                    &self,
                    body: Body,
                    times: &[JulianDate<Tdb>],
                    out: &mut [State<$position>],
                    check_range: bool,
                ) -> Result<(), crate::EvalError> {
                    if times.len() != out.len() {
                        return Err(crate::EvalError::LengthMismatch {
                            expected: times.len(),
                            found: out.len(),
                        });
                    }
                    let body_id = body.body_id();
                    let cache = self.body_cache(body_id);
                    if check_range {
                        for time in times {
                            crate::dataset::ensure_in_range(cache, body_id, time.to_jd())?;
                        }
                    }

                    let mut index = 0;
                    while index + 4 <= times.len() {
                        let ts = [
                            crate::dataset::time_argument(times[index]),
                            crate::dataset::time_argument(times[index + 1]),
                            crate::dataset::time_argument(times[index + 2]),
                            crate::dataset::time_argument(times[index + 3]),
                        ];
                        let states = crate::dataset::state4(
                            self.kernel,
                            cache,
                            ts,
                        );
                        for (lane, (position, velocity)) in states.iter().enumerate() {
                            out[index + lane] = State::new(
                                <$position>::new(position[0], position[1], position[2]),
                                <$position>::new(velocity[0], velocity[1], velocity[2]),
                            );
                        }
                        index += 4;
                    }
                    while index < times.len() {
                        let (position, velocity) = crate::dataset::state(
                            self.kernel,
                            cache,
                            crate::dataset::time_argument(times[index]),
                        );
                        out[index] = State::new(
                            <$position>::new(position[0], position[1], position[2]),
                            <$position>::new(velocity[0], velocity[1], velocity[2]),
                        );
                        index += 1;
                    }
                    Ok(())
                }

                /// Evaluates position and velocity of many bodies at one time.
                ///
                /// `out` must have the same length as `bodies`; `out[i]` receives
                /// `bodies[i]` in this variant's frame and units. Every body is
                /// validated before anything is written, so a length or range
                /// error leaves `out` untouched. With the `parallel` feature the
                /// bodies are spread over rayon's global pool (this crate does
                /// not resize it); the result is identical either way because
                /// each output element depends on exactly one body.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::LengthMismatch`] when the slices
                /// differ in length and [`crate::EvalError::OutOfRange`] when
                /// `time` lies outside a body's validity interval.
                ///
                /// # Examples
                ///
                /// ```no_run
                /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
                /// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
                /// # {
                /// use octant_core::JulianDate;
                /// use octant_vsop87::vsop87::a::{Body, File};
                ///
                /// let file = File::open_from_env()?;
                /// let dataset = file.dataset()?;
                /// let time = JulianDate::J2000;
                /// let bodies = Body::ALL;
                /// let mut out = vec![dataset.state(bodies[0], time)?; bodies.len()];
                /// dataset.states_for_bodies_into(&bodies, time, &mut out)?;
                /// # let _ = &mut out;
                /// # }
                /// # Ok(())
                /// # }
                /// # #[cfg(not(all(feature = "vsop87a", feature = "mmap")))]
                /// # fn main() {}
                /// ```
                pub fn states_for_bodies_into(
                    &self,
                    bodies: &[Body],
                    time: JulianDate<Tdb>,
                    out: &mut [State<$position>],
                ) -> Result<(), crate::EvalError> {
                    self.states_for_bodies_into_impl(bodies, time, out, true)
                }

                fn states_for_bodies_into_impl(
                    &self,
                    bodies: &[Body],
                    time: JulianDate<Tdb>,
                    out: &mut [State<$position>],
                    check_range: bool,
                ) -> Result<(), crate::EvalError> {
                    if bodies.len() != out.len() {
                        return Err(crate::EvalError::LengthMismatch {
                            expected: bodies.len(),
                            found: out.len(),
                        });
                    }
                    let jd = time.to_jd();
                    if check_range {
                        for body in bodies {
                            let body_id = body.body_id();
                            let cache = self.body_cache(body_id);
                            crate::dataset::ensure_in_range(cache, body_id, jd)?;
                        }
                    }
                    let t = crate::dataset::time_argument(time);

                    #[cfg(feature = "parallel")]
                    {
                        use rayon::prelude::*;
                        if out.len() < 2 {
                            // A single output has nothing to spread over the
                            // pool; stay sequential and avoid the pool's job
                            // allocation.
                            for (slot, body) in out.iter_mut().zip(bodies) {
                                let body_id = body.body_id();
                                let cache = self.body_cache(body_id);
                                let (position, velocity) = crate::dataset::state(
                                    self.kernel,
                                    cache,
                                    t,
                                );
                                *slot = State::new(
                                    <$position>::new(position[0], position[1], position[2]),
                                    <$position>::new(velocity[0], velocity[1], velocity[2]),
                                );
                            }
                        } else {
                            out.par_iter_mut()
                                .zip(bodies.par_iter())
                                .for_each(|(slot, body)| {
                                    let body_id = body.body_id();
                                    let cache = self.body_cache(body_id);
                                    let (position, velocity) = crate::dataset::state(
                                        self.kernel,
                                        cache,
                                        t,
                                    );
                                    *slot = State::new(
                                        <$position>::new(position[0], position[1], position[2]),
                                        <$position>::new(velocity[0], velocity[1], velocity[2]),
                                    );
                                });
                        }
                    }
                    #[cfg(not(feature = "parallel"))]
                    for (slot, body) in out.iter_mut().zip(bodies) {
                        let body_id = body.body_id();
                        let cache = self.body_cache(body_id);
                        let (position, velocity) = crate::dataset::state(
                            self.kernel,
                            cache,
                            t,
                        );
                        *slot = State::new(
                            <$position>::new(position[0], position[1], position[2]),
                            <$position>::new(velocity[0], velocity[1], velocity[2]),
                        );
                    }
                    Ok(())
                }

                /// Name of the **resolved** kernel used by this dataset.
                ///
                /// Returns `"avx2"`, `"sse4.1"`, `"scalar"` or `"reference"`.
                /// Useful for logs and for recording how a benchmark was run;
                /// the choice is made once, in [`Dataset::from_bytes`], from the
                /// largest argument bound of the stored terms and validity
                /// window.
                #[must_use]
                pub fn kernel_name(&self) -> &'static str {
                    self.kernel.name()
                }

                /// Evaluates [`Dataset::state`] with an explicitly chosen kernel.
                ///
                /// Only available with the `bench-kernels` feature; intended for
                /// benchmarks and cross-kernel accuracy tests. Unsupported
                /// kernels fall back to the dataset's selection.
                #[cfg(feature = "bench-kernels")]
                #[doc(hidden)]
                pub fn state_with_kernel(
                    &self,
                    kernel: crate::bench::Kernel,
                    body: Body,
                    time: JulianDate<Tdb>,
                ) -> Result<State<$position>, crate::EvalError> {
                    let kernel = kernel.resolve().unwrap_or(self.kernel);
                    let body_id = body.body_id();
                    let cache = self.body_cache(body_id);
                    crate::dataset::ensure_in_range(cache, body_id, time.to_jd())?;
                    let (position, velocity) = crate::dataset::state(
                        kernel,
                        cache,
                        crate::dataset::time_argument(time),
                    );
                    Ok(State::new(
                        <$position>::new(position[0], position[1], position[2]),
                        <$position>::new(velocity[0], velocity[1], velocity[2]),
                    ))
                }

                /// Returns an explicit extrapolating view.
                ///
                /// Methods on the returned [`Extrapolating`] value do not check
                /// the validity interval: single-date methods (`position`,
                /// `state`) return values directly (not `Result`), while batch
                /// methods (`states_into`, `states_for_bodies_into`) still
                /// return `Result<(), EvalError>` because a slice-length
                /// mismatch is reported as [`crate::EvalError::LengthMismatch`].
                /// Use it only when extrapolation is intended.
                ///
                /// Accuracy holds while `|B + C*T| <= 1e8`; for VSOP87
                /// frequencies that is about ±200 millennia from J2000. Far
                /// beyond it the polynomial argument reduction loses quadrant
                /// accuracy: results stay finite but the trailing digits are no
                /// longer meaningful.
                ///
                /// This is a borrowed view returned by `extrapolate()`, the
                /// same contract as `Elp82b::extrapolate()` in `octant-elp2000`
                /// and `Planetary::extrapolate()` in `octant-planetary`.
                ///
                /// # Examples
                ///
                /// ```no_run
                /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
                /// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
                /// # {
                /// use octant_core::JulianDate;
                /// use octant_vsop87::vsop87::a::{Body, File};
                ///
                /// let file = File::open_from_env()?;
                /// let dataset = file.dataset()?;
                /// let state = dataset.extrapolate().state(Body::Earth, JulianDate::J2000);
                /// # let _ = state;
                /// # }
                /// # Ok(())
                /// # }
                /// # #[cfg(not(all(feature = "vsop87a", feature = "mmap")))]
                /// # fn main() {}
                /// ```
                #[must_use]
                pub fn extrapolate(&self) -> Extrapolating<'_> {
                    Extrapolating { dataset: self }
                }
            }

            /// Explicitly extrapolating view over a [`Dataset`].
            ///
            /// Obtained from [`Dataset::extrapolate`]; no validity checks are
            /// performed. Single-date methods return values directly and batch
            /// methods return `Result<(), EvalError>` only for slice-length
            /// mismatches. The view borrows the dataset (no owned copy is
            /// created), and the dataset's own validity bounds are unchanged;
            /// [`Dataset::validity`] still reports the same window. See
            /// [`Dataset::extrapolate`] for the accuracy limit.
            #[derive(Clone, Copy, Debug)]
            pub struct Extrapolating<'a> {
                dataset: &'a Dataset<'a>,
            }

            impl Extrapolating<'_> {
                /// Evaluates the position of `body` at `time` without a range
                /// check.
                #[must_use]
                pub fn position(&self, body: Body, time: JulianDate<Tdb>) -> $position {
                    let position = crate::dataset::position(
                        self.dataset.kernel,
                        self.dataset.body_cache(body.body_id()),
                        crate::dataset::time_argument(time),
                    );
                    <$position>::new(position[0], position[1], position[2])
                }

                /// Evaluates position and velocity without a range check.
                #[must_use]
                pub fn state(&self, body: Body, time: JulianDate<Tdb>) -> State<$position> {
                    let (position, velocity) = crate::dataset::state(
                        self.dataset.kernel,
                        self.dataset.body_cache(body.body_id()),
                        crate::dataset::time_argument(time),
                    );
                    State::new(
                        <$position>::new(position[0], position[1], position[2]),
                        <$position>::new(velocity[0], velocity[1], velocity[2]),
                    )
                }

                /// Evaluates position and velocity of one body for many times
                /// without a range check.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::LengthMismatch`] when `times` and
                /// `out` differ in length; range errors are never returned.
                pub fn states_into(
                    &self,
                    body: Body,
                    times: &[JulianDate<Tdb>],
                    out: &mut [State<$position>],
                ) -> Result<(), crate::EvalError> {
                    self.dataset
                        .states_into_impl(body, times, out, false)
                }

                /// Evaluates position and velocity of many bodies at one time
                /// without a range check.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::LengthMismatch`] when `bodies`
                /// and `out` differ in length; range errors are never returned.
                pub fn states_for_bodies_into(
                    &self,
                    bodies: &[Body],
                    time: JulianDate<Tdb>,
                    out: &mut [State<$position>],
                ) -> Result<(), crate::EvalError> {
                    self.dataset
                        .states_for_bodies_into_impl(bodies, time, out, false)
                }
            }

            /// A loaded, memory-mapped (or copied) container file.
            ///
            /// The handle keeps the canonical data root and the byte store
            /// alive for any [`Dataset`] parsed from it. The handle is immutable
            /// and safe to share across threads. Available only with `std` and
            /// at least one of `mmap`/`copy-fallback`.
            ///
            /// # Verification modes
            ///
            /// [`File::open`] and the other default constructors verify the
            /// payload SHA-256 once per handle (cached in a `OnceLock`) before
            /// [`File::dataset`] returns. The `*_with_verify` constructors take
            /// [`Verify`] explicitly, mirroring `octant-planetary::File`:
            ///
            /// * [`Verify::Payload`] — the default; the whole payload is
            ///   hashed before a dataset is returned.
            /// * [`Verify::HeaderOnly`] — structural validation only. **The
            ///   checksum is not checked**: [`File::dataset`] accepts bytes that
            ///   may have been altered while the file was at rest, and
            ///   [`File::payload_verified`] stays `false`. Call
            ///   [`File::verify_payload`] later (for example on a worker thread
            ///   once the first evaluation is running, or whenever the data are
            ///   not on the hot start-up path) to check the digest and cache
            ///   the outcome.
            ///
            /// This is an explicit opt-in for a trusted, immutable data
            /// directory: `HeaderOnly` only removes the SHA-256 pass, while the
            /// data-root allowlist, the structural parser (magic, version,
            /// bounds, alignment, section ordering, term layout, finite
            /// coefficients) and the mmap/`stat` snapshot checks run exactly as
            /// before.
            #[cfg(all(
                feature = "std",
                any(feature = "mmap", feature = "copy-fallback")
            ))]
            pub struct File {
                data: crate::file::FileData,
            }

            #[cfg(all(
                feature = "std",
                any(feature = "mmap", feature = "copy-fallback")
            ))]
            impl File {
                /// Bundled file name of this variant.
                pub const FILE_NAME: &'static str = $file;

                /// Opens the variant through a read-only memory map.
                ///
                /// The payload SHA-256 is verified when [`File::dataset`] is
                /// called ([`Verify::Payload`]).
                ///
                /// # Errors
                ///
                /// Returns [`LoadError`] when the file cannot be resolved,
                /// opened or mapped.
                #[cfg(feature = "mmap")]
                pub fn open(root: &octant_data::DataRoot) -> Result<Self, LoadError> {
                    Self::open_with_verify(root, Verify::Payload)
                }

                /// Opens the variant through a read-only memory map with an
                /// explicit [`Verify`] mode.
                ///
                /// [`Verify::Payload`] behaves exactly like [`File::open`];
                /// [`Verify::HeaderOnly`] skips the payload SHA-256 (see the
                /// [`File`] documentation) and is the opt-in fast start-up path
                /// for a trusted, immutable data directory.
                ///
                /// # Errors
                ///
                /// See [`File::open`].
                #[cfg(feature = "mmap")]
                pub fn open_with_verify(
                    root: &octant_data::DataRoot,
                    verify: Verify,
                ) -> Result<Self, LoadError> {
                    Ok(Self {
                        data: crate::file::FileData::open_mmap(root, Self::FILE_NAME, verify)?,
                    })
                }

                /// Opens an explicit path through a read-only memory map.
                ///
                /// # Errors
                ///
                /// Returns [`LoadError`] when the path is outside `root` or
                /// cannot be mapped.
                #[cfg(feature = "mmap")]
                pub fn open_path(
                    root: &octant_data::DataRoot,
                    path: impl AsRef<std::path::Path>,
                ) -> Result<Self, LoadError> {
                    Self::open_path_with_verify(root, path, Verify::Payload)
                }

                /// Opens an explicit path through a read-only memory map with an
                /// explicit [`Verify`] mode.
                ///
                /// # Errors
                ///
                /// See [`File::open_path`].
                #[cfg(feature = "mmap")]
                pub fn open_path_with_verify(
                    root: &octant_data::DataRoot,
                    path: impl AsRef<std::path::Path>,
                    verify: Verify,
                ) -> Result<Self, LoadError> {
                    Ok(Self {
                        data: crate::file::FileData::open_path_mmap(root, path, verify)?,
                    })
                }

                /// Opens the variant by copying it into memory.
                ///
                /// # Errors
                ///
                /// Returns [`LoadError`] when the file cannot be read.
                #[cfg(feature = "copy-fallback")]
                pub fn open_copy(root: &octant_data::DataRoot) -> Result<Self, LoadError> {
                    Self::open_copy_with_verify(root, Verify::Payload)
                }

                /// Opens the variant by copying it into memory with an explicit
                /// [`Verify`] mode.
                ///
                /// # Errors
                ///
                /// See [`File::open_copy`].
                #[cfg(feature = "copy-fallback")]
                pub fn open_copy_with_verify(
                    root: &octant_data::DataRoot,
                    verify: Verify,
                ) -> Result<Self, LoadError> {
                    Ok(Self {
                        data: crate::file::FileData::open_copy(root, Self::FILE_NAME, verify)?,
                    })
                }

                /// Opens an explicit path by copying it into memory.
                ///
                /// # Errors
                ///
                /// Returns [`LoadError`] when the path is outside `root` or
                /// cannot be read.
                #[cfg(feature = "copy-fallback")]
                pub fn open_path_copy(
                    root: &octant_data::DataRoot,
                    path: impl AsRef<std::path::Path>,
                ) -> Result<Self, LoadError> {
                    Self::open_path_copy_with_verify(root, path, Verify::Payload)
                }

                /// Opens an explicit path by copying it into memory with an
                /// explicit [`Verify`] mode.
                ///
                /// # Errors
                ///
                /// See [`File::open_path_copy`].
                #[cfg(feature = "copy-fallback")]
                pub fn open_path_copy_with_verify(
                    root: &octant_data::DataRoot,
                    path: impl AsRef<std::path::Path>,
                    verify: Verify,
                ) -> Result<Self, LoadError> {
                    Ok(Self {
                        data: crate::file::FileData::open_path_copy(root, path, verify)?,
                    })
                }

                /// Opens the variant from `OCTANT_VSOP87*_FILE` or
                /// `OCTANT_DATA_DIR`.
                ///
                /// This default constructor verifies the payload
                /// (`Verify::Payload`); use [`File::open_from_env_with_verify`]
                /// to opt into [`Verify::HeaderOnly`]. If the variant-specific
                /// variable (for example `OCTANT_VSOP87A_FILE`) is set, that
                /// explicit path is confined to the canonical `OCTANT_DATA_DIR`
                /// root and takes precedence over the bundled
                /// `vsop87?.octant` name.
                ///
                /// # Errors
                ///
                /// Returns [`LoadError::DataDirNotSet`] when neither the
                /// variant-specific variable nor `OCTANT_DATA_DIR` is set,
                /// [`LoadError::DataDirRequiredForExplicitPath`] when the
                /// explicit variable is set without `OCTANT_DATA_DIR`, and
                /// forwards path/IO errors otherwise (`PathNotAllowed`,
                /// `SymlinkNotAllowed`, `FileNotFound`, `TooLarge`,
                /// `ConcurrentModification`, `MmapFailed`, …).
                ///
                /// # Examples
                ///
                /// ```no_run
                /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
                /// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
                /// # {
                /// use octant_vsop87::vsop87::a::File;
                ///
                /// let file = File::open_from_env()?;
                /// let dataset = file.dataset()?;
                /// # let _ = dataset;
                /// # }
                /// # Ok(())
                /// # }
                /// # #[cfg(not(all(feature = "vsop87a", feature = "mmap")))]
                /// # fn main() {}
                /// ```
                pub fn open_from_env() -> Result<Self, LoadError> {
                    Self::open_from_env_with_verify(Verify::Payload)
                }

                /// Opens the variant from `OCTANT_VSOP87*_FILE` or
                /// `OCTANT_DATA_DIR` with an explicit [`Verify`] mode.
                ///
                /// # Errors
                ///
                /// See [`File::open_from_env`].
                pub fn open_from_env_with_verify(verify: Verify) -> Result<Self, LoadError> {
                    Ok(Self {
                        data: crate::file::FileData::open_from_env(Self::FILE_NAME, $env, verify)?,
                    })
                }

                /// Returns the raw loaded container bytes.
                #[must_use]
                pub fn as_bytes(&self) -> &[u8] {
                    self.data.as_bytes()
                }

                /// Returns the [`Verify`] mode requested at open time.
                ///
                /// [`Verify::HeaderOnly`] means [`File::dataset`] does **not**
                /// check the payload checksum; it does not mean the checksum has
                /// already been checked. Use [`File::payload_verified`] for the
                /// observed state.
                #[must_use]
                pub const fn verify_mode(&self) -> Verify {
                    self.data.verify_mode()
                }

                /// Returns whether this handle has successfully verified the
                /// payload SHA-256 so far.
                ///
                /// This is `true` only after a [`Verify::Payload`] parse
                /// succeeded for these bytes — through [`File::dataset`] on a
                /// `Payload` handle or through [`File::verify_payload`]. A
                /// freshly opened [`Verify::HeaderOnly`] handle reports `false`,
                /// because the checksum has not been checked yet.
                #[must_use]
                pub fn payload_verified(&self) -> bool {
                    self.data.payload_verified()
                }

                /// Verifies the payload SHA-256 (once per handle) and caches the
                /// outcome.
                ///
                /// This is the deferred check for handles opened with
                /// [`Verify::HeaderOnly`]. Structural validation runs again as
                /// part of the parse; later calls are free.
                ///
                /// # Errors
                ///
                /// Returns [`DataError::ChecksumMismatch`] when the bytes no
                /// longer match the digest in the header, or any structural
                /// [`DataError`].
                pub fn verify_payload(&self) -> Result<(), DataError> {
                    self.data.verify_payload()
                }

                /// Parses the loaded file.
                ///
                /// On a handle opened with [`Verify::Payload`] (the default) the
                /// payload SHA-256 is verified once per [`File`]; later calls
                /// reuse that result. On a handle opened with
                /// [`Verify::HeaderOnly`] the payload checksum is **not**
                /// checked here: the returned [`Dataset`] is backed by bytes
                /// whose digest is still unverified and [`File::payload_verified`]
                /// remains `false`; call [`File::verify_payload`] to close that
                /// gap. Structural validation and variant checks still run on
                /// every call, so bind the returned [`Dataset`] once and reuse
                /// it instead of calling this method in a hot loop.
                ///
                /// # Errors
                ///
                /// Returns [`DataError`] when a requested payload checksum fails
                /// (`DataError::ChecksumMismatch`) or the container is malformed
                /// or does not belong to this variant.
                ///
                /// # Examples
                ///
                /// ```no_run
                /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
                /// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
                /// # {
                /// use octant_core::JulianDate;
                /// use octant_vsop87::vsop87::a::{Body, File};
                ///
                /// let file = File::open_from_env()?;
                /// let dataset = file.dataset()?;
                /// let _state = dataset.state(Body::Venus, JulianDate::J2000)?;
                /// # }
                /// # Ok(())
                /// # }
                /// # #[cfg(not(all(feature = "vsop87a", feature = "mmap")))]
                /// # fn main() {}
                /// ```
                pub fn dataset(&self) -> Result<Dataset<'_>, DataError> {
                    let bytes = self.data.as_bytes();
                    if self.data.verify_mode() == Verify::Payload {
                        if let Some(result) = self.data.cached_payload() {
                            return match result {
                                Ok(()) => Dataset::from_verified_bytes(bytes),
                                Err(error) => Err(*error),
                            };
                        }
                        // Parse and validate once (structure + SHA-256) and
                        // build the dataset from that same container instead
                        // of parsing the bytes a second time.
                        let container = match Container::parse(bytes, Verify::Payload) {
                            Ok(container) => container,
                            Err(error) => {
                                self.data.cache_payload(Err(error));
                                return Err(error);
                            }
                        };
                        let dataset = Dataset::from_container(container);
                        self.data.cache_payload(Ok(()));
                        dataset
                    } else {
                        // `HeaderOnly` deliberately skips the digest:
                        // `from_verified_bytes` still runs the full structural
                        // validation, and the checksum is left to
                        // `verify_payload`.
                        Dataset::from_verified_bytes(bytes)
                    }
                }
            }

            #[cfg(all(test, feature = "std"))]
            mod tests {
                use super::*;
                use crate::dataset::fixture::{self, SectionSpec};

                const VALIDITY: (f64, f64) = (
                    octant_core::JD_J2000 - 10.0,
                    octant_core::JD_J2000 + 10.0,
                );

                fn basic_bytes() -> Vec<u8> {
                    fixture::build(
                        THEORY_ID,
                        FRAME.id(),
                        COORDINATES.id(),
                        fixture::basic_sections(BODY_IDS, VALIDITY),
                    )
                }

                #[test]
                fn parses_and_evaluates_every_body() {
                    let bytes = basic_bytes();
                    let dataset = Dataset::from_bytes(&bytes).expect("valid fixture");
                    for body in Body::ALL {
                        let position = dataset
                            .position(body, JulianDate::J2000)
                            .expect("position");
                        assert_eq!(position.to_array(), [1.0, 2.0, 3.0]);
                        let state = dataset.state(body, JulianDate::J2000).expect("state");
                        assert_eq!(state.position.to_array(), [1.0, 2.0, 3.0]);
                        assert_eq!(state.velocity.to_array(), [0.0, 0.0, 0.0]);
                        assert!(body.body_id() > 0);
                        assert!(!body.name().is_empty());
                    }
                }

                #[test]
                fn unaligned_container_uses_the_cached_planes() {
                    let bytes = basic_bytes();
                    let mut storage = vec![0_u8; bytes.len() + 1];
                    storage[1..].copy_from_slice(&bytes);
                    let aligned = Dataset::from_bytes(&bytes).expect("aligned");
                    let unaligned = Dataset::from_bytes(&storage[1..]).expect("unaligned");
                    for body in Body::ALL {
                        let expected = aligned
                            .state(body, JulianDate::J2000)
                            .expect("aligned state");
                        let found = unaligned
                            .state(body, JulianDate::J2000)
                            .expect("unaligned state");
                        assert_eq!(found.position.to_array(), expected.position.to_array());
                        assert_eq!(found.velocity.to_array(), expected.velocity.to_array());
                    }
                }

                #[test]
                fn zero_plane_sections_keep_values_and_shape() {
                    let mut sections = fixture::basic_sections(BODY_IDS, VALIDITY);
                    // A ZERO_C section must contribute nothing, even with large
                    // amplitudes in its logical cosine column.
                    sections.push(
                        SectionSpec::new(
                            BODY_IDS[0],
                            1,
                            1,
                            VALIDITY,
                            vec![(0.0, 0.0, 99.0), (0.5, 1.0, -42.0)],
                        )
                        .with_zero_cosine(),
                    );
                    let bytes = fixture::build(
                        THEORY_ID,
                        FRAME.id(),
                        COORDINATES.id(),
                        sections,
                    );
                    let dataset = Dataset::from_bytes(&bytes).expect("valid fixture");
                    let container = dataset.container();
                    let first = container.section(0).expect("section");
                    let first_bank = first.schema6_bank().expect("bank");
                    assert_eq!(first_bank.revision(), octant_data::SCHEMA6_BANK_VERSION);
                    let zero_c = container
                        .sections()
                        .find(|section| section.coordinate == 1 && section.alpha == 1)
                        .expect("zero-cosine section");
                    let bank = zero_c.schema6_bank().expect("bank");
                    let octant_data::Schema6View::Linear(view) = bank.view() else {
                        panic!("linear bank expected");
                    };
                    assert!(!view.has_sine_plane());
                    assert!(!view.has_cosine_plane());
                    assert!(view.sine_plane().is_zero());
                    assert!(view.cosine_plane().is_zero());

                    for body in Body::ALL {
                        let position = dataset
                            .position(body, JulianDate::J2000)
                            .expect("position");
                        assert_eq!(position.to_array(), [1.0, 2.0, 3.0]);
                        let state = dataset.state(body, JulianDate::J2000).expect("state");
                        assert_eq!(state.position.to_array(), [1.0, 2.0, 3.0]);
                        assert_eq!(state.velocity.to_array(), [0.0, 0.0, 0.0]);
                    }
                }

                #[test]
                fn rejects_format_version_two() {
                    let mut bytes = basic_bytes();
                    bytes[8..10].copy_from_slice(&2_u16.to_le_bytes());
                    {
                        let header_len = octant_data::HEADER_LEN;
                        let offset = u64::from_le_bytes(bytes[120..128].try_into().expect("chunk table")) as usize;
                        let digests: Vec<[u8; 32]> = bytes[header_len..offset]
                            .chunks(octant_data::CHUNK_SIZE)
                            .map(octant_data::sha256)
                            .collect();
                        for (index, digest) in digests.iter().enumerate() {
                            let base = offset + index * 32;
                            bytes[base..base + 32].copy_from_slice(digest);
                        }
                        let mut root = Vec::new();
                        root.extend_from_slice(octant_data::ROOT_DOMAIN);
                        root.extend_from_slice(&(octant_data::CHUNK_SIZE as u64).to_le_bytes());
                        root.extend_from_slice(&((offset - header_len) as u64).to_le_bytes());
                        root.extend_from_slice(&(digests.len() as u64).to_le_bytes());
                        for digest in &digests {
                            root.extend_from_slice(digest);
                        }
                        let digest = octant_data::sha256(&root);
                        bytes[56..88].copy_from_slice(&digest);
                    }
                    assert!(matches!(
                        Dataset::from_bytes(&bytes),
                        Err(DataError::UnsupportedVersion { found: 2, .. })
                    ));
                }

                #[test]
                fn from_store_matches_from_bytes() {
                    let bytes = basic_bytes();
                    let dataset = Dataset::from_store(bytes.as_slice()).expect("store");
                    assert_eq!(
                        Dataset::from_bytes(&bytes)
                            .expect("bytes")
                            .position(Body::ALL[0], JulianDate::J2000)
                            .expect("position")
                            .to_array(),
                        dataset
                            .position(Body::ALL[0], JulianDate::J2000)
                            .expect("position")
                            .to_array()
                    );
                }

                #[test]
                fn rejects_corrupted_and_foreign_containers() {
                    let mut bytes = basic_bytes();
                    bytes[0] = b'X';
                    assert!(matches!(
                        Dataset::from_bytes(&bytes),
                        Err(DataError::InvalidMagic)
                    ));

                    let foreign = fixture::build(
                        THEORY_ID + 1,
                        FRAME.id(),
                        COORDINATES.id(),
                        fixture::basic_sections(BODY_IDS, VALIDITY),
                    );
                    assert!(matches!(
                        Dataset::from_bytes(&foreign),
                        Err(DataError::MissingTheory { .. })
                    ));
                }

                #[test]
                fn rejects_missing_body_and_wrong_coordinate_system() {
                    let missing = fixture::build(
                        THEORY_ID,
                        FRAME.id(),
                        COORDINATES.id(),
                        fixture::basic_sections(&BODY_IDS[1..], VALIDITY),
                    );
                    assert!(matches!(
                        Dataset::from_bytes(&missing),
                        Err(DataError::MissingBody { .. })
                    ));

                    let wrong_system = COORDINATES.id().wrapping_add(1);
                    let wrong = fixture::build(
                        THEORY_ID,
                        FRAME.id(),
                        wrong_system,
                        fixture::basic_sections(BODY_IDS, VALIDITY),
                    );
                    assert!(matches!(
                        Dataset::from_bytes(&wrong),
                        Err(DataError::UnsupportedCoordinateSystem { .. })
                    ));
                }

                #[test]
                fn reports_out_of_range_and_extrapolates() {
                    let bytes = basic_bytes();
                    let dataset = Dataset::from_bytes(&bytes).expect("valid fixture");
                    let start = JulianDate::from_jd(VALIDITY.0).expect("start");
                    let end = JulianDate::from_jd(VALIDITY.1).expect("end");
                    assert!(dataset.position(Body::ALL[0], start).is_ok());
                    assert!(dataset.position(Body::ALL[0], end).is_ok());

                    let outside =
                        JulianDate::from_jd(VALIDITY.1 + 1.0).expect("outside");
                    assert!(matches!(
                        dataset.position(Body::ALL[0], outside),
                        Err(crate::EvalError::OutOfRange { .. })
                    ));
                    assert!(matches!(
                        dataset.state(Body::ALL[0], outside),
                        Err(crate::EvalError::OutOfRange { .. })
                    ));
                    assert_eq!(
                        dataset
                            .extrapolate()
                            .position(Body::ALL[0], outside)
                            .to_array(),
                        [1.0, 2.0, 3.0]
                    );
                    assert_eq!(
                        dataset
                            .extrapolate()
                            .state(Body::ALL[0], outside)
                            .velocity
                            .to_array(),
                        [0.0, 0.0, 0.0]
                    );
                }

                #[test]
                fn unified_validity_and_extrapolating_view() {
                    let bytes = basic_bytes();
                    let dataset = Dataset::from_bytes(&bytes).expect("valid fixture");
                    assert_eq!(dataset.validity(), Some(VALIDITY));

                    let inside = JulianDate::from_jd(VALIDITY.0 + 1.0).expect("inside");
                    let outside = JulianDate::from_jd(VALIDITY.1 + 1.0).expect("outside");
                    let view: Extrapolating<'_> = dataset.extrapolate();
                    let inside_state = dataset.state(Body::ALL[0], inside).expect("inside state");
                    assert_eq!(
                        view.state(Body::ALL[0], inside).position.to_array(),
                        inside_state.position.to_array()
                    );
                    assert!(matches!(
                        dataset.state(Body::ALL[0], outside),
                        Err(crate::EvalError::OutOfRange { .. })
                    ));
                    let outside_state = view.state(Body::ALL[0], outside);
                    assert!(
                        outside_state
                            .position
                            .to_array()
                            .iter()
                            .all(|value| value.is_finite())
                    );

                    let times = [inside, outside];
                    let mut out = vec![inside_state; times.len()];
                    view.states_into(Body::ALL[0], &times, &mut out)
                        .expect("extrapolating batch");
                    assert_eq!(
                        out[1].position.to_array(),
                        outside_state.position.to_array()
                    );
                    assert!(matches!(
                        view.states_into(Body::ALL[0], &times, &mut out[..1]),
                        Err(crate::EvalError::LengthMismatch { .. })
                    ));

                    let bodies = Body::ALL;
                    let mut states = vec![inside_state; bodies.len()];
                    view.states_for_bodies_into(&bodies, outside, &mut states)
                        .expect("extrapolating body batch");
                    for state in &states {
                        assert_eq!(
                            state.position.to_array(),
                            outside_state.position.to_array()
                        );
                    }
                    assert!(matches!(
                        view.states_for_bodies_into(&bodies, outside, &mut states[..1]),
                        Err(crate::EvalError::LengthMismatch { .. })
                    ));
                }

                #[test]
                fn validity_is_none_when_bodies_have_different_windows() {
                    let mut sections = Vec::new();
                    for (index, &body_id) in BODY_IDS.iter().enumerate() {
                        let window = if index == 0 {
                            VALIDITY
                        } else {
                            (VALIDITY.0 + 1000.0, VALIDITY.1 + 1000.0)
                        };
                        sections.extend(fixture::basic_sections(&[body_id], window));
                    }
                    let bytes = fixture::build(
                        THEORY_ID,
                        FRAME.id(),
                        COORDINATES.id(),
                        sections,
                    );
                    let dataset = Dataset::from_bytes(&bytes).expect("valid fixture");
                    assert_eq!(dataset.validity(), None);
                    assert_eq!(
                        dataset.container().body_validity(BODY_IDS[0]),
                        Some(VALIDITY)
                    );
                }

                #[test]
                fn rejects_non_schema6_layouts() {
                    use octant_data::HEADER_LEN;

                    fn refresh(bytes: &mut [u8]) {
                        let offset = u64::from_le_bytes(bytes[120..128].try_into().expect("chunk table")) as usize;
                        let digests: Vec<[u8; 32]> = bytes[HEADER_LEN..offset]
                            .chunks(octant_data::CHUNK_SIZE)
                            .map(octant_data::sha256)
                            .collect();
                        for (index, digest) in digests.iter().enumerate() {
                            let base = offset + index * 32;
                            bytes[base..base + 32].copy_from_slice(digest);
                        }
                        let mut root = Vec::new();
                        root.extend_from_slice(octant_data::ROOT_DOMAIN);
                        root.extend_from_slice(&(octant_data::CHUNK_SIZE as u64).to_le_bytes());
                        root.extend_from_slice(&((offset - HEADER_LEN) as u64).to_le_bytes());
                        root.extend_from_slice(&(digests.len() as u64).to_le_bytes());
                        for digest in &digests {
                            root.extend_from_slice(digest);
                        }
                        let digest = octant_data::sha256(&root);
                        bytes[56..88].copy_from_slice(&digest);
                    }

                    let base = HEADER_LEN;
                    let cases: [(&str, usize, u8); 5] = [
                        ("kind", base + 7, 1),
                        ("schema-low", base + 8, 1),
                        ("time-unit", base + 71, 2),
                        ("bank-mode", base + 68, 1),
                        ("alpha", base + 70, 6),
                    ];
                    for (name, offset, value) in cases {
                        let mut bytes = basic_bytes();
                        bytes[offset] = value;
                        refresh(&mut bytes);
                        let error = Dataset::from_bytes(&bytes)
                            .expect_err(&format!("{name} mutation was accepted"));
                        assert!(
                            matches!(
                                error,
                                DataError::UnsupportedSeriesKind { .. }
                                    | DataError::UnsupportedTermSchema { .. }
                                    | DataError::BadTimeUnit { .. }
                                    | DataError::BadBankMode { .. }
                                    | DataError::InvalidSection
                                    | DataError::CorruptSection
                            ),
                            "{name}: unexpected {error:?}"
                        );
                    }
                }

                #[test]
                fn evaluates_alpha_one_velocity() {
                    let mut sections = fixture::basic_sections(BODY_IDS, VALIDITY);
                    sections.push(SectionSpec::new(
                        BODY_IDS[0],
                        1,
                        1,
                        VALIDITY,
                        vec![(0.0, 0.0, 1.0)],
                    ));
                    let bytes =
                        fixture::build(THEORY_ID, FRAME.id(), COORDINATES.id(), sections);
                    let dataset = Dataset::from_bytes(&bytes).expect("valid fixture");
                    let time =
                        JulianDate::from_jd(octant_core::JD_J2000 + 5.0).expect("finite");
                    let state = dataset.state(Body::ALL[0], time).expect("state");
                    let t = time.julian_millennia();
                    let position = state.position.to_array();
                    let velocity = state.velocity.to_array();
                    assert!((position[0] - (1.0 + t)).abs() < 1e-12);
                    assert_eq!(position[1], 2.0);
                    assert_eq!(position[2], 3.0);
                    assert!((velocity[0] - 1.0 / octant_core::DAYS_PER_JULIAN_MILLENNIUM).abs() < 1e-18);
                    assert_eq!(velocity[1], 0.0);
                    assert_eq!(velocity[2], 0.0);
                }

                #[cfg(any(feature = "mmap", feature = "copy-fallback"))]
                mod file_verify {
                    use super::*;
                    use octant_data::{DataRoot, Verify};
                    use std::path::{Path, PathBuf};
                    use std::sync::atomic::{AtomicUsize, Ordering};

                    struct TempDir {
                        path: PathBuf,
                    }

                    impl TempDir {
                        fn new(tag: &str) -> Self {
                            static NEXT: AtomicUsize = AtomicUsize::new(0);
                            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
                            let path = std::env::temp_dir().join(format!(
                                "octant-vsop87-file-{tag}-{file}-{}-{sequence}",
                                std::process::id(),
                                file = $file,
                            ));
                            std::fs::create_dir_all(&path).expect("create temp dir");
                            Self { path }
                        }

                        fn root(&self) -> DataRoot {
                            DataRoot::new(&self.path).expect("data root")
                        }

                        fn write(&self, bytes: &[u8]) -> PathBuf {
                            let path = self.path.join($file);
                            std::fs::write(&path, bytes).expect("write container");
                            path
                        }
                    }

                    impl Drop for TempDir {
                        fn drop(&mut self) {
                            let _ = std::fs::remove_dir_all(&self.path);
                        }
                    }

                    /// Flips one mantissa bit of the first cosine amplitude:
                    /// structurally valid, but the payload digest no longer
                    /// matches the header.
                    fn corrupted_payload() -> Vec<u8> {
                        let mut bytes = basic_bytes();
                        let container =
                            Container::parse(&bytes, Verify::HeaderOnly).expect("valid fixture");
                        let section = container.section(0).expect("section");
                        let start = usize::try_from(section.term_offset).expect("offset");
                        let cosine = usize::try_from(u64::from_le_bytes(
                            section.terms[48..56].try_into().expect("cosine field"),
                        ))
                        .expect("cosine offset");
                        bytes[start + cosine] ^= 0x01;
                        bytes
                    }

                    #[cfg(feature = "mmap")]
                    fn open_default(root: &DataRoot, path: &Path) -> Result<File, LoadError> {
                        File::open_path(root, path)
                    }

                    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
                    fn open_default(root: &DataRoot, path: &Path) -> Result<File, LoadError> {
                        File::open_path_copy(root, path)
                    }

                    #[cfg(feature = "mmap")]
                    fn open_verified(
                        root: &DataRoot,
                        path: &Path,
                        verify: Verify,
                    ) -> Result<File, LoadError> {
                        File::open_path_with_verify(root, path, verify)
                    }

                    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
                    fn open_verified(
                        root: &DataRoot,
                        path: &Path,
                        verify: Verify,
                    ) -> Result<File, LoadError> {
                        File::open_path_copy_with_verify(root, path, verify)
                    }

                    #[test]
                    fn default_verifies_payload_and_header_only_defers() {
                        let directory = TempDir::new("modes");
                        let path = directory.write(&basic_bytes());
                        let root = directory.root();

                        let default = open_default(&root, &path).expect("default open");
                        assert_eq!(default.verify_mode(), Verify::Payload);
                        assert!(!default.payload_verified());
                        let verified = default.dataset().expect("verified dataset");
                        assert!(default.payload_verified());
                        let cached = default.dataset().expect("cached dataset");
                        assert!(default.verify_payload().is_ok(), "cached success");
                        let verified_state = verified
                            .state(Body::ALL[0], JulianDate::J2000)
                            .expect("state");
                        assert_eq!(
                            cached
                                .state(Body::ALL[0], JulianDate::J2000)
                                .expect("state")
                                .position
                                .to_array(),
                            verified_state.position.to_array()
                        );

                        let header =
                            open_verified(&root, &path, Verify::HeaderOnly).expect("header open");
                        assert_eq!(header.verify_mode(), Verify::HeaderOnly);
                        assert!(!header.payload_verified());
                        let dataset = header.dataset().expect("header-only dataset");
                        assert!(
                            !header.payload_verified(),
                            "dataset() must not claim a digest"
                        );
                        let state = dataset
                            .state(Body::ALL[0], JulianDate::J2000)
                            .expect("state");
                        assert_eq!(
                            state.position.to_array(),
                            verified_state.position.to_array()
                        );
                        assert_eq!(
                            state.velocity.to_array(),
                            verified_state.velocity.to_array()
                        );

                        header.verify_payload().expect("deferred digest");
                        assert!(header.payload_verified());
                    }

                    #[test]
                    fn default_rejects_corrupt_payload_header_only_leaves_it_deferred() {
                        let directory = TempDir::new("corrupt");
                        let path = directory.write(&corrupted_payload());
                        let root = directory.root();

                        let header = open_verified(&root, &path, Verify::HeaderOnly)
                            .expect("structural open");
                        let dataset = header.dataset().expect("header-only skips digest");
                        let position = dataset
                            .state(Body::ALL[0], JulianDate::J2000)
                            .expect("state")
                            .position
                            .to_array();
                        assert!((position[0] - 1.0).abs() < 1e-15);
                        assert_eq!([position[1], position[2]], [2.0, 3.0]);
                        assert!(!header.payload_verified());
                        match header.verify_payload() {
                            Err(DataError::ChecksumMismatch { .. }) => {}
                            other => panic!("expected ChecksumMismatch, got {other:?}"),
                        }
                        assert!(!header.payload_verified(), "a failure is not a pass");

                        let default = open_default(&root, &path).expect("mmap open");
                        assert_eq!(default.verify_mode(), Verify::Payload);
                        match default.dataset() {
                            Err(DataError::ChecksumMismatch { .. }) => {}
                            other => panic!("expected ChecksumMismatch, got {other:?}"),
                        }
                        assert!(!default.payload_verified());
                        // A cached failure is returned without re-verifying.
                        assert!(matches!(
                            default.dataset(),
                            Err(DataError::ChecksumMismatch { .. })
                        ));
                        assert!(matches!(
                            default.verify_payload(),
                            Err(DataError::ChecksumMismatch { .. })
                        ));
                    }

                    #[test]
                    fn bundled_constructors_honor_verify_mode() {
                        let directory = TempDir::new("bundled");
                        let _ = directory.write(&corrupted_payload());
                        let root = directory.root();

                        #[cfg(feature = "mmap")]
                        {
                            let header = File::open_with_verify(&root, Verify::HeaderOnly)
                                .expect("bundled header-only");
                            assert_eq!(header.verify_mode(), Verify::HeaderOnly);
                            header.dataset().expect("header-only dataset");
                            assert!(!header.payload_verified());

                            let default = File::open(&root).expect("bundled default");
                            assert_eq!(default.verify_mode(), Verify::Payload);
                            assert!(matches!(
                                default.dataset(),
                                Err(DataError::ChecksumMismatch { .. })
                            ));
                        }
                        #[cfg(feature = "copy-fallback")]
                        {
                            let header = File::open_copy_with_verify(&root, Verify::HeaderOnly)
                                .expect("copy header-only");
                            assert_eq!(header.verify_mode(), Verify::HeaderOnly);
                            header.dataset().expect("header-only dataset");
                            let default = File::open_copy(&root).expect("copy default");
                            assert!(matches!(
                                default.dataset(),
                                Err(DataError::ChecksumMismatch { .. })
                            ));
                        }
                    }
                }
            }
    };
}
