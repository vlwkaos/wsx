//! Unified workstream architecture replacing the separate chat-lead and task-host modes.
//!
//! One project Front conversation and a single active worker lane over durable workstreams.
//! Requests queue by context affinity and are grouped into batches; each batch yields a proposal
//! with checks/evidence and a landing decision. Threads are conversation views, never stored
//! topic containers. See `docs/design/unified-workstreams.md`.

pub mod coordinator;
pub mod evidence;
pub mod knowledge;
pub mod land;
pub mod lanes;
pub mod migrate;
pub mod model;
pub mod scheduler;
pub mod stand_in;
pub mod store;

pub use coordinator::{
    BatchResult, Completion, Destination, DispatchOutcome, LandOutcome, LandTarget,
};
pub use migrate::{legacy_orchestration_session, Plan, Report, SchemaState};
pub use model::*;
pub use store::{Lease, StateLock, Store, SCHEMA_VERSION};
