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
            use octant_data::LoadError;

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

            /// A validated VSOP87 dataset.
            #[derive(Clone, Copy, Debug)]
            pub struct Dataset<'a> {
                container: Container<'a>,
                /// Kernel picked once at load time; see `docs/architecture.md`.
                kernel: octant_series::KernelSet,
            }

            impl<'a> Dataset<'a> {
                /// Parses and validates a container from a byte slice.
                ///
                /// # Errors
                ///
                /// Returns [`DataError`] when the container is malformed or
                /// does not belong to this VSOP87 variant.
                pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError> {
                    let container = crate::dataset::parse(bytes, &SPEC)?;
                    let kernel = octant_series::KernelSet::select(crate::eval::max_argument(
                        &container,
                    ));
                    Ok(Self { container, kernel })
                }

                /// Parses a container whose payload checksum has already been
                /// verified by [`File::dataset`].
                ///
                /// Structural validation and variant checks still run.
                #[cfg(all(
                    feature = "std",
                    any(feature = "mmap", feature = "copy-fallback")
                ))]
                pub(crate) fn from_verified_bytes(
                    bytes: &'a [u8],
                ) -> Result<Self, DataError> {
                    let container = crate::dataset::parse_verified(bytes, &SPEC)?;
                    let kernel = octant_series::KernelSet::select(crate::eval::max_argument(
                        &container,
                    ));
                    Ok(Self { container, kernel })
                }

                /// Parses and validates a container from any data store.
                ///
                /// # Errors
                ///
                /// See [`Dataset::from_bytes`].
                pub fn from_store<S>(store: &'a S) -> Result<Self, DataError>
                where
                    S: DataStore + ?Sized,
                {
                    let container = crate::dataset::parse_store(store, &SPEC)?;
                    let kernel = octant_series::KernelSet::select(crate::eval::max_argument(
                        &container,
                    ));
                    Ok(Self { container, kernel })
                }

                /// Returns the underlying container view.
                #[must_use]
                pub fn container(&self) -> &Container<'a> {
                    &self.container
                }

                /// Evaluates the position of `body` at `time`.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::OutOfRange`] when `time` lies
                /// outside the body's validity interval.
                pub fn position(
                    &self,
                    body: Body,
                    time: JulianDate<Tdb>,
                ) -> Result<$position, crate::EvalError> {
                    let body_id = body.body_id();
                    crate::dataset::ensure_in_range(&self.container, body_id, time.to_jd())?;
                    let position = crate::dataset::position(
                        self.kernel,
                        &self.container,
                        body_id,
                        crate::dataset::time_argument(time),
                    );
                    Ok(<$position>::new(position[0], position[1], position[2]))
                }

                /// Evaluates position and analytical velocity of `body`.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::OutOfRange`] when `time` lies
                /// outside the body's validity interval.
                pub fn state(
                    &self,
                    body: Body,
                    time: JulianDate<Tdb>,
                ) -> Result<State<$position>, crate::EvalError> {
                    let body_id = body.body_id();
                    crate::dataset::ensure_in_range(&self.container, body_id, time.to_jd())?;
                    let (position, velocity) = crate::dataset::state(
                        self.kernel,
                        &self.container,
                        body_id,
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
                /// validated before anything is written, so a range error leaves
                /// `out` untouched.
                ///
                /// Four times are evaluated per pass on x86-64 with AVX2, which
                /// reuses the loaded coefficients for all four epochs. Results
                /// match [`Dataset::state`] up to the last bits of the
                /// `sin`/`cos` kernel.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::LengthMismatch`] when the slices
                /// differ in length and [`crate::EvalError::OutOfRange`] when a
                /// time lies outside the body's validity interval.
                pub fn states_into(
                    &self,
                    body: Body,
                    times: &[JulianDate<Tdb>],
                    out: &mut [State<$position>],
                ) -> Result<(), crate::EvalError> {
                    if times.len() != out.len() {
                        return Err(crate::EvalError::LengthMismatch {
                            expected: times.len(),
                            found: out.len(),
                        });
                    }
                    let body_id = body.body_id();
                    for time in times {
                        crate::dataset::ensure_in_range(
                            &self.container,
                            body_id,
                            time.to_jd(),
                        )?;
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
                            &self.container,
                            body_id,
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
                            &self.container,
                            body_id,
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
                /// `out` must have the same length as `bodies`. Every body is
                /// validated before anything is written. With the `parallel`
                /// feature the bodies are spread over the rayon pool; the result
                /// is identical either way because each output element depends
                /// on exactly one body.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::LengthMismatch`] when the slices
                /// differ in length and [`crate::EvalError::OutOfRange`] when
                /// `time` lies outside a body's validity interval.
                pub fn states_for_bodies_into(
                    &self,
                    bodies: &[Body],
                    time: JulianDate<Tdb>,
                    out: &mut [State<$position>],
                ) -> Result<(), crate::EvalError> {
                    if bodies.len() != out.len() {
                        return Err(crate::EvalError::LengthMismatch {
                            expected: bodies.len(),
                            found: out.len(),
                        });
                    }
                    let jd = time.to_jd();
                    for body in bodies {
                        crate::dataset::ensure_in_range(&self.container, body.body_id(), jd)?;
                    }
                    let t = crate::dataset::time_argument(time);

                    #[cfg(feature = "parallel")]
                    {
                        use rayon::prelude::*;
                        out.par_iter_mut()
                            .zip(bodies.par_iter())
                            .for_each(|(slot, body)| {
                                let (position, velocity) = crate::dataset::state(
                                    self.kernel,
                                    &self.container,
                                    body.body_id(),
                                    t,
                                );
                                *slot = State::new(
                                    <$position>::new(position[0], position[1], position[2]),
                                    <$position>::new(velocity[0], velocity[1], velocity[2]),
                                );
                            });
                    }
                    #[cfg(not(feature = "parallel"))]
                    for (slot, body) in out.iter_mut().zip(bodies) {
                        let (position, velocity) = crate::dataset::state(
                            self.kernel,
                            &self.container,
                            body.body_id(),
                            t,
                        );
                        *slot = State::new(
                            <$position>::new(position[0], position[1], position[2]),
                            <$position>::new(velocity[0], velocity[1], velocity[2]),
                        );
                    }
                    Ok(())
                }

                /// Name of the kernel used by this dataset.
                ///
                /// Returns `"avx2"`, `"sse4.1"`, `"scalar"` or `"reference"`.
                /// Useful for logs and for recording how a benchmark was run;
                /// the choice is made once, in [`Dataset::from_bytes`].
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
                    crate::dataset::ensure_in_range(&self.container, body_id, time.to_jd())?;
                    let (position, velocity) = crate::dataset::state(
                        kernel,
                        &self.container,
                        body_id,
                        crate::dataset::time_argument(time),
                    );
                    Ok(State::new(
                        <$position>::new(position[0], position[1], position[2]),
                        <$position>::new(velocity[0], velocity[1], velocity[2]),
                    ))
                }

                /// Returns an explicit extrapolating view.
                ///
                /// Methods on the returned value do not check the validity
                /// interval. Use it only when extrapolation is intended.
                ///
                /// Accuracy holds while `|B + C*T| <= 1e8`; for VSOP87
                /// frequencies that is about ±200 millennia from J2000. Far
                /// beyond it the polynomial argument reduction loses quadrant
                /// accuracy: results stay finite but the trailing digits are no
                /// longer meaningful.
                #[must_use]
                pub fn extrapolate(&self) -> Extrapolating<'_> {
                    Extrapolating { dataset: self }
                }
            }

            /// Prepares a SoA copy of the dataset.
            ///
            /// The default [`Dataset`] stays zero-copy; this is the opt-in
            /// variant for callers that evaluate the same body many times.
            #[cfg(feature = "prepared")]
            impl<'a> Dataset<'a> {
                /// Copies every term into three `f64` columns.
                ///
                /// The copy costs 24 bytes per term — the same as the
                /// container's `AoS` records — plus one small plan vector per
                /// body, and is made once. The returned dataset keeps borrowing
                /// the container for metadata and validity intervals.
                ///
                /// Evaluation matches [`Dataset::position`], [`Dataset::state`]
                /// and the two batch calls to the last bits: the terms are
                /// summed in file order with the same `T^alpha` bookkeeping.
                #[must_use]
                pub fn prepare(&self) -> PreparedDataset<'a> {
                    PreparedDataset {
                        dataset: *self,
                        columns: crate::prepared::Columns::build(&self.container),
                    }
                }
            }

            /// A VSOP87 dataset with every term copied into `SoA` columns.
            ///
            /// Obtained from [`Dataset::prepare`] or [`File::prepared`]. It
            /// stores the same metadata and validity intervals as the borrowed
            /// [`Dataset`] and answers the same queries; only the term storage
            /// differs, so the AVX2 kernel loads `A`, `B` and `C` directly
            /// instead of transposing four `(A, B, C)` records per vector.
            #[cfg(feature = "prepared")]
            #[derive(Clone, Debug)]
            pub struct PreparedDataset<'a> {
                dataset: Dataset<'a>,
                columns: crate::prepared::Columns,
            }

            #[cfg(feature = "prepared")]
            impl<'a> PreparedDataset<'a> {
                /// Returns the underlying validated container.
                #[must_use]
                pub fn container(&self) -> &Container<'a> {
                    self.dataset.container()
                }

                /// Name of the kernel used by this dataset.
                ///
                /// See [`Dataset::kernel_name`].
                #[must_use]
                pub fn kernel_name(&self) -> &'static str {
                    self.dataset.kernel_name()
                }

                /// Number of terms copied into the columns.
                #[must_use]
                pub fn term_count(&self) -> usize {
                    self.columns.term_count()
                }

                /// Bytes held by the three `A`, `B`, `C` columns.
                #[must_use]
                pub fn column_bytes(&self) -> usize {
                    self.columns.column_bytes()
                }

                /// Evaluates the position of `body` at `time`.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::OutOfRange`] when `time` lies
                /// outside the body's validity interval.
                pub fn position(
                    &self,
                    body: Body,
                    time: JulianDate<Tdb>,
                ) -> Result<$position, crate::EvalError> {
                    let body_id = body.body_id();
                    self.columns.ensure_in_range(body_id, time.to_jd())?;
                    let position = self.columns.position(
                        self.dataset.kernel,
                        body_id,
                        crate::dataset::time_argument(time),
                    );
                    Ok(<$position>::new(position[0], position[1], position[2]))
                }

                /// Evaluates position and analytical velocity of `body`.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::OutOfRange`] when `time` lies
                /// outside the body's validity interval.
                pub fn state(
                    &self,
                    body: Body,
                    time: JulianDate<Tdb>,
                ) -> Result<State<$position>, crate::EvalError> {
                    let body_id = body.body_id();
                    self.columns.ensure_in_range(body_id, time.to_jd())?;
                    let (position, velocity) = self.columns.state(
                        self.dataset.kernel,
                        body_id,
                        crate::dataset::time_argument(time),
                    );
                    Ok(State::new(
                        <$position>::new(position[0], position[1], position[2]),
                        <$position>::new(velocity[0], velocity[1], velocity[2]),
                    ))
                }

                /// Evaluates position and velocity of one body for many times.
                ///
                /// Same contract as [`Dataset::states_into`]: every time is
                /// validated before anything is written, and four times are
                /// evaluated per pass on x86-64 with AVX2.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::LengthMismatch`] and
                /// [`crate::EvalError::OutOfRange`] under the same conditions as
                /// [`Dataset::states_into`].
                pub fn states_into(
                    &self,
                    body: Body,
                    times: &[JulianDate<Tdb>],
                    out: &mut [State<$position>],
                ) -> Result<(), crate::EvalError> {
                    if times.len() != out.len() {
                        return Err(crate::EvalError::LengthMismatch {
                            expected: times.len(),
                            found: out.len(),
                        });
                    }
                    let body_id = body.body_id();
                    for time in times {
                        self.columns.ensure_in_range(body_id, time.to_jd())?;
                    }

                    let mut index = 0;
                    while index + 4 <= times.len() {
                        let ts = [
                            crate::dataset::time_argument(times[index]),
                            crate::dataset::time_argument(times[index + 1]),
                            crate::dataset::time_argument(times[index + 2]),
                            crate::dataset::time_argument(times[index + 3]),
                        ];
                        let states = self.columns.state4(self.dataset.kernel, body_id, ts);
                        for (lane, (position, velocity)) in states.iter().enumerate() {
                            out[index + lane] = State::new(
                                <$position>::new(position[0], position[1], position[2]),
                                <$position>::new(velocity[0], velocity[1], velocity[2]),
                            );
                        }
                        index += 4;
                    }
                    while index < times.len() {
                        let (position, velocity) = self.columns.state(
                            self.dataset.kernel,
                            body_id,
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
                /// Same contract as [`Dataset::states_for_bodies_into`],
                /// including the `parallel` feature.
                ///
                /// # Errors
                ///
                /// Returns [`crate::EvalError::LengthMismatch`] and
                /// [`crate::EvalError::OutOfRange`] under the same conditions as
                /// [`Dataset::states_for_bodies_into`].
                pub fn states_for_bodies_into(
                    &self,
                    bodies: &[Body],
                    time: JulianDate<Tdb>,
                    out: &mut [State<$position>],
                ) -> Result<(), crate::EvalError> {
                    if bodies.len() != out.len() {
                        return Err(crate::EvalError::LengthMismatch {
                            expected: bodies.len(),
                            found: out.len(),
                        });
                    }
                    let jd = time.to_jd();
                    for body in bodies {
                        self.columns.ensure_in_range(body.body_id(), jd)?;
                    }
                    let t = crate::dataset::time_argument(time);

                    #[cfg(feature = "parallel")]
                    {
                        use rayon::prelude::*;
                        out.par_iter_mut()
                            .zip(bodies.par_iter())
                            .for_each(|(slot, body)| {
                                let (position, velocity) = self.columns.state(
                                    self.dataset.kernel,
                                    body.body_id(),
                                    t,
                                );
                                *slot = State::new(
                                    <$position>::new(position[0], position[1], position[2]),
                                    <$position>::new(velocity[0], velocity[1], velocity[2]),
                                );
                            });
                    }
                    #[cfg(not(feature = "parallel"))]
                    for (slot, body) in out.iter_mut().zip(bodies) {
                        let (position, velocity) = self.columns.state(
                            self.dataset.kernel,
                            body.body_id(),
                            t,
                        );
                        *slot = State::new(
                            <$position>::new(position[0], position[1], position[2]),
                            <$position>::new(velocity[0], velocity[1], velocity[2]),
                        );
                    }
                    Ok(())
                }
            }

            /// Explicitly extrapolating view over a [`Dataset`].
            ///
            /// Obtained from [`Dataset::extrapolate`]; no validity checks are
            /// performed.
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
                        &self.dataset.container,
                        body.body_id(),
                        crate::dataset::time_argument(time),
                    );
                    <$position>::new(position[0], position[1], position[2])
                }

                /// Evaluates position and velocity without a range check.
                #[must_use]
                pub fn state(&self, body: Body, time: JulianDate<Tdb>) -> State<$position> {
                    let (position, velocity) = crate::dataset::state(
                        self.dataset.kernel,
                        &self.dataset.container,
                        body.body_id(),
                        crate::dataset::time_argument(time),
                    );
                    State::new(
                        <$position>::new(position[0], position[1], position[2]),
                        <$position>::new(velocity[0], velocity[1], velocity[2]),
                    )
                }
            }

            /// A loaded, memory-mapped (or copied) container file.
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
                /// # Errors
                ///
                /// Returns [`LoadError`] when the file cannot be resolved,
                /// opened or mapped.
                #[cfg(feature = "mmap")]
                pub fn open(root: &octant_data::DataRoot) -> Result<Self, LoadError> {
                    Ok(Self {
                        data: crate::file::FileData::open_mmap(root, Self::FILE_NAME)?,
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
                    Ok(Self {
                        data: crate::file::FileData::open_path_mmap(root, path)?,
                    })
                }

                /// Opens the variant by copying it into memory.
                ///
                /// # Errors
                ///
                /// Returns [`LoadError`] when the file cannot be read.
                #[cfg(feature = "copy-fallback")]
                pub fn open_copy(root: &octant_data::DataRoot) -> Result<Self, LoadError> {
                    Ok(Self {
                        data: crate::file::FileData::open_copy(root, Self::FILE_NAME)?,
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
                    Ok(Self {
                        data: crate::file::FileData::open_path_copy(root, path)?,
                    })
                }

                /// Opens the variant from `OCTANT_VSOP87*_FILE` or
                /// `OCTANT_DATA_DIR`.
                ///
                /// # Errors
                ///
                /// Returns [`LoadError::DataDirNotSet`] when neither the
                /// variant-specific variable nor `OCTANT_DATA_DIR` is set.
                pub fn open_from_env() -> Result<Self, LoadError> {
                    Ok(Self {
                        data: crate::file::FileData::open_from_env(Self::FILE_NAME, $env)?,
                    })
                }

                /// Returns the loaded bytes.
                #[must_use]
                pub fn as_bytes(&self) -> &[u8] {
                    self.data.as_bytes()
                }

                /// Parses the loaded file.
                ///
                /// The payload SHA-256 is verified once per [`File`]; later
                /// calls reuse that result. Structural validation still runs on
                /// every call, so bind the returned [`Dataset`] once and reuse
                /// it instead of calling this method in a hot loop.
                ///
                /// # Errors
                ///
                /// Returns [`DataError`] when the payload checksum fails or the
                /// container is malformed.
                pub fn dataset(&self) -> Result<Dataset<'_>, DataError> {
                    self.data.ensure_verified()?;
                    Dataset::from_verified_bytes(self.data.as_bytes())
                }

                /// Parses the loaded file and prepares a SoA copy.
                ///
                /// Equivalent to [`File::dataset`] followed by
                /// [`Dataset::prepare`]; the payload checksum is verified once
                /// per [`File`].
                ///
                /// # Errors
                ///
                /// See [`File::dataset`].
                #[cfg(feature = "prepared")]
                pub fn prepared(&self) -> Result<PreparedDataset<'_>, DataError> {
                    Ok(self.dataset()?.prepare())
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
                fn evaluates_alpha_one_velocity() {
                    let mut sections = fixture::basic_sections(BODY_IDS, VALIDITY);
                    sections.push(SectionSpec::new(
                        BODY_IDS[0],
                        1,
                        1,
                        VALIDITY,
                        vec![(1.0, 0.0, 0.0)],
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
            }
    };
}
