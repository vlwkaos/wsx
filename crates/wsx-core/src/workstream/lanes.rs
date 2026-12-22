//! Load-adaptive worker lanes: how many batches may run at once on this Mac right now.
//! There is no fixed lane count. The host samples the 1-minute load and the core count,
//! and admits a new batch when the projected load (load average plus what recently
//! started batches still owe, since the average lags) stays under the gate's headroom
//! share of cores. Two explicit-request overrides stay outside the budget: a pinned
//! (elevated) backlog item and an item that waited out the gate's wait time start anyway,
//! up to the gate's hard `max`. ref: docs/design/scheduler.md "Turns" (the lean rule the
//! retired task host used, without its process-table sampling).

use super::model::ProjectState;
use crate::model::workspace::TurnGate;

/// `(1-minute load average, online cores)` on this machine; `(0, 1)` when unreadable, so
/// admission falls back to the gate's hard max rather than deadlocking on a missing sample.
pub fn sample_load() -> (f64, usize) {
    let mut load = [0f64; 1];
    // SAFETY: getloadavg writes at most `n` doubles into the slice.
    let read = unsafe { libc::getloadavg(load.as_mut_ptr(), 1) };
    let load1 = if read >= 1 { load[0] } else { 0.0 };
    // SAFETY: sysconf with a valid _SC constant writes nothing.
    let cores = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    let cores = if cores > 0 { cores as usize } else { 1 };
    (load1.max(0.0), cores)
}

/// The host's gate under the owner's cap: at most `settings.lanes` batches run at once, the
/// wait override included. Fewer lanes than run now stops none of them; new starts wait.
pub fn owner_gate(state: &ProjectState, mut gate: TurnGate) -> TurnGate {
    gate.max = gate
        .max
        .min(state.settings.lanes.clamp(1, super::model::MAX_LANES));
    gate
}

/// The absolute lane cap admission may use right now: `gate.max` when a new batch fits
/// under the headroom projection, otherwise only the lanes already running (no new starts).
/// A machine with nothing running always admits one batch, so a busy external load cannot
/// starve the queue forever — the per-item wait override in dispatch covers the rest.
pub fn lane_budget(
    state: &ProjectState,
    gate: &TurnGate,
    load1: f64,
    cores: usize,
    now_ms: u64,
) -> usize {
    let alive = state.active_ids().len();
    if alive == 0 {
        return 1;
    }
    let watch_ms = gate.watch_secs.saturating_mul(1000);
    let owed: f64 = state
        .active_ids()
        .iter()
        .filter_map(|id| state.workstream(*id))
        .flat_map(|ws| ws.batches.iter().filter(|b| !b.done))
        .filter(|b| now_ms.saturating_sub(b.started_ms) < watch_ms)
        .map(|_| gate.cost_cores)
        .sum();
    let projected = load1 + owed;
    let headroom_cores = gate.headroom * cores as f64;
    if projected + gate.cost_cores <= headroom_cores {
        gate.max.max(alive)
    } else {
        alive
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workstream::{default_agent, Privacy};

    fn state_with_active(active: usize, started_ms: u64) -> ProjectState {
        let mut state = ProjectState::new("p", "Project");
        for i in 0..active {
            let id = state.create_workstream(
                format!("W{i}"),
                "goal",
                default_agent(),
                Privacy::Public,
                0,
            );
            let (_, _) = state
                .owner_message_workstream(id, "work", None, None, vec![], vec![], 0)
                .unwrap();
            match state.dispatch(now_ms()) {
                crate::workstream::DispatchOutcome::Started { .. } => {}
                other => panic!("dispatch {i}: {other:?}"),
            }
            let ws = state.workstream_mut(id).unwrap();
            if let Some(batch) = ws.batches.last_mut() {
                batch.started_ms = started_ms;
            }
        }
        state
    }

    fn now_ms() -> u64 {
        crate::workstream::migrate::now_ms()
    }

    #[test]
    fn an_idle_machine_admits_up_to_the_gate_max() {
        let state = state_with_active(2, now_ms());
        let gate = TurnGate::default();
        assert_eq!(lane_budget(&state, &gate, 0.1, 10, now_ms()), gate.max);
    }

    #[test]
    fn a_busy_machine_admits_no_new_lane_beyond_the_running_ones() {
        let state = state_with_active(2, now_ms());
        let gate = TurnGate::default();
        // load 9 on 10 cores: projected already over 0.8*10 headroom.
        assert_eq!(lane_budget(&state, &gate, 9.0, 10, now_ms()), 2);
    }

    #[test]
    fn nothing_running_always_admits_one() {
        let state = ProjectState::new("p", "Project");
        let gate = TurnGate::default();
        assert_eq!(lane_budget(&state, &gate, 99.0, 10, now_ms()), 1);
    }

    #[test]
    fn recently_started_batches_owe_their_cost_until_seen() {
        let now = now_ms();
        let state = state_with_active(1, now);
        let gate = TurnGate {
            cost_cores: 2.0,
            watch_secs: 30,
            ..TurnGate::default()
        };
        // load 5.5 + owed 2.0 + next cost 2.0 > 8.0 headroom of 10 cores.
        assert_eq!(lane_budget(&state, &gate, 5.5, 10, now), 1);
        // After the watch window the same load admits: 5.5 + 2.0 <= 8.0.
        let later = state_with_active(1, now - 31_000);
        assert_eq!(lane_budget(&later, &gate, 5.5, 10, now), gate.max);
    }
}
