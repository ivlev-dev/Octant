//! Compile-time auto-trait checks for the public Octant API.
//!
//! The workspace exposes parsed datasets, file stores and batch evaluators
//! across threads (rayon, `OnceLock` verification caches, caller-owned
//! `SystemBatch` matrices). These assertions fail to compile if a public type
//! accidentally gains an `Rc`, `RefCell` or other non-thread-safe member.

use std::sync::Arc;

use octant::elp2000::{Elp82b, Extrapolating as ElpExtrapolating, LunarCartesianState, LunarState};
use octant::planetary::{Elements, Planetary, Workspace};
use octant_data::{
    Container, DataError, DataRoot, DataStore, Header, LoadError, MmapStore, Section, Store,
};
use octant_vsop87::vsop87::a::{Dataset, Extrapolating as VsopExtrapolating};

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn public_types_are_send_and_sync() {
    // Container and data-loading layer.
    assert_send_sync::<Container<'static>>();
    assert_send_sync::<Header>();
    assert_send_sync::<Section<'static>>();
    assert_send_sync::<DataRoot>();
    assert_send_sync::<MmapStore>();
    assert_send_sync::<Store>();
    assert_send_sync::<DataError>();
    assert_send_sync::<LoadError>();

    // VSOP87.
    assert_send_sync::<Dataset<'static>>();
    assert_send_sync::<octant_vsop87::vsop87::a::File>();
    assert_send_sync::<VsopExtrapolating<'static>>();
    assert_send_sync::<octant_vsop87::vsop87::a::Body>();

    // ELP2000-82B.
    assert_send_sync::<Elp82b<'static>>();
    assert_send_sync::<octant::elp2000::File>();
    assert_send_sync::<ElpExtrapolating<'static>>();
    assert_send_sync::<LunarState>();
    assert_send_sync::<LunarCartesianState>();
    assert_send_sync::<octant::elp2000::SeriesAudit<'static>>();

    // Planetary theories.
    assert_send_sync::<Planetary<'static>>();
    assert_send_sync::<octant::planetary::File>();
    assert_send_sync::<Workspace>();
    assert_send_sync::<Elements>();
    assert_send_sync::<octant::planetary::Body>();
    assert_send_sync::<octant::planetary::Theory>();

    // Facade and mixed-system evaluation.
    assert_send_sync::<octant::Vsop87>();
    assert_send_sync::<octant::JulianDate<octant::Tdb>>();
    assert_send_sync::<octant::system::System<'static>>();
    assert_send_sync::<octant::system::SystemBatch>();
    assert_send_sync::<octant::system::SystemState>();
    assert_send_sync::<octant::system::Target>();
    assert_send_sync::<octant::system::SystemError>();
    assert_send_sync::<octant::system::Parallelism>();

    // Shared ownership is the intended way to move a loaded store or parsed
    // container/value into worker threads.
    assert_send_sync::<Arc<Container<'static>>>();
    assert_send_sync::<Arc<MmapStore>>();
    assert_send_sync::<Arc<Elp82b<'static>>>();
    assert_send_sync::<Arc<Planetary<'static>>>();

    // Trait object compatibility: `DataStore` can be shared across threads.
    assertion_data_store::<MmapStore>();
    assertion_data_store::<Store>();
}

fn assertion_data_store<T: DataStore + Send + Sync>() {}
