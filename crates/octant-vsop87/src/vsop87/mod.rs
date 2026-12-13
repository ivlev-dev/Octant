//! Feature-gated VSOP87 variants.
//!
//! Each submodule is enabled by the matching feature (`vsop87a` … `vsop87e`).

#[cfg(feature = "vsop87a")]
pub mod a;
#[cfg(feature = "vsop87b")]
pub mod b;
#[cfg(feature = "vsop87c")]
pub mod c;
#[cfg(feature = "vsop87d")]
pub mod d;
#[cfg(feature = "vsop87e")]
pub mod e;
