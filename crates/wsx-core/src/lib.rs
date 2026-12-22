//! Composable project, Git worktree, terminal-runtime, hook, and model primitives.
//!
//! [`runtime`] defines wsx-owned provider-neutral daemon contracts. Runtime
//! implementations and vendor adapters depend on these contracts, not vice versa.

#![recursion_limit = "256"]

pub mod agent;
pub mod cache;
pub mod config;
pub mod folders;
pub mod fs_util;
pub mod git;
pub mod hooks;
pub mod integration;
pub mod jsonl_log;
pub mod local;
pub mod media;
pub mod media_store;
pub mod memory;
pub mod model;
pub mod ops;
pub mod panel;
pub mod pictures;
pub mod policy;
pub mod process;
pub mod profile;
pub mod project_ops;
pub mod project_search;
pub mod provider;
pub mod routine;
pub mod runtime;
pub mod saved;
pub mod secret;
pub mod session_news;
pub mod skill;
pub mod stale;
pub mod text;
pub mod usage;
pub mod workspace;
pub mod workstream;
