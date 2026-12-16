//! A project's own skills: a procedure the lead wrote down after the project repeated it, kept in
//! wsx's data (never in the repository) with its versions, its uses and its state. Every text
//! passes `check` on each write and each serve. ref: docs/skills.md

pub mod check;
pub mod evidence;
mod record;
mod store;
mod uses;

pub use record::{Skill, State};
pub use store::{Draft, Revision, SkillStore, Swept};
pub use uses::{Usage, Use};
