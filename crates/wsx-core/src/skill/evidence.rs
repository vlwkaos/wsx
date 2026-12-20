//! Evidence that a workflow repeats. The unified workstream store records proposal summaries and
//! changed paths, not per-command agent logs, so the legacy command-run candidate finder is
//! retired and returns no candidates until a provider-neutral workflow event stream exists.

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Candidate {
    pub steps: Vec<String>,
    pub sources: Vec<String>,
}

/// Find repeated workflow command runs in `project_id`. No legacy task log is read; candidates
/// are empty while the unified store has no command-level evidence.
pub fn find(_project_id: &str, _min_sources: usize) -> Vec<Candidate> {
    Vec::new()
}
