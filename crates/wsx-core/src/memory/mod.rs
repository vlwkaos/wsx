//! The `memory` contract's built-in store and its search. ref: docs/memory.md

pub mod backend;
pub mod index;
mod ir;
pub mod manage;
mod record;
pub mod start;
mod store;

pub use backend::{Engines, KindFilter, Query};
pub use record::{Kind, Record, Status};
pub use store::{known_scopes, validate_scope, Error, NewRecord, Patch, Store};
