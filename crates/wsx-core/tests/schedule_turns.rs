//! The turn gate (`schedule::decide_turn`) starts a worker turn as soon as the Mac has room:
//! measured cores in use, what just-started turns still owe, memory, the starvation time. No fixed
//! hold between starts. ref: docs/design/scheduler.md "Turns"

use std::time::Duration;
use wsx_core::model::workspace::TurnGate;
use wsx_core::task::schedule::{decide_turn, learned, Machine, Running, TurnLane, Verdict};

fn lane(in_use: f64, running: Vec<Running>) -> TurnLane {
    TurnLane {
        machine: Machine {
            load1: 0.0,
            cores: 10,
            free_ram_mb: Some(16 * 1024),
            free_disk_mb: None,
            free_ptys: None,
        },
        gate: TurnGate::default(),
        in_use,
        running,
        cost: 1.0,
        ahead: 0,
        waited: Duration::ZERO,
    }
}

fn started(secs: u64, cores: f64) -> Running {
    Running {
        age: Duration::from_secs(secs),
        cores,
    }
}

#[test]
fn turns_that_fit_start_together_and_a_busy_mac_holds_them() {
    // Three turns queue on a light Mac (2 of 10 cores in use): each, once admitted, counts with its
    // expected cost until its CPU shows, and all three go in one pass.
    let mut running = Vec::new();
    for _ in 0..3 {
        assert_eq!(decide_turn(&lane(2.0, running.clone())), Verdict::Go);
        running.push(started(0, 0.0));
    }
    // Cores busy (8 of 10 in use, the headroom is 8): they wait, and the reason names the load.
    let Verdict::Wait(Some(reason)) = decide_turn(&lane(8.0, Vec::new())) else {
        panic!("a busy Mac holds the turn");
    };
    assert!(reason.contains("cores are busy"), "{reason}");
    // A turn behind another is not read against the Mac at all.
    let mut behind = lane(0.0, Vec::new());
    behind.ahead = 1;
    assert_eq!(decide_turn(&behind), Verdict::Wait(None));
}

#[test]
fn a_started_turn_counts_its_expected_cost_until_its_cpu_is_seen() {
    let mut next = lane(4.5, vec![started(1, 0.0)]);
    next.cost = 3.0;
    // 4.5 in use + 3.0 still owed by the turn started a second ago + 3.0 for this one is over 8.
    assert!(matches!(decide_turn(&next), Verdict::Wait(Some(_))));
    // Its CPU is seen (3 cores, already in the 4.5): nothing is owed, the next one fits.
    next.running = vec![started(1, 3.0)];
    assert_eq!(decide_turn(&next), Verdict::Go);
    // Past the watch time a quiet turn owes nothing either.
    next.running = vec![started(31, 0.1)];
    assert_eq!(decide_turn(&next), Verdict::Go);
}

#[test]
fn a_turn_that_waited_long_starts_and_memory_and_width_still_bound_it() {
    let mut late = lane(30.0, Vec::new());
    late.waited = Duration::from_secs(late.gate.wait_secs);
    assert_eq!(decide_turn(&late), Verdict::Go);
    // Free memory covers this turn and each one started under the watch time.
    let mut tight = lane(0.0, vec![started(1, 0.0)]);
    tight.machine.free_ram_mb = Some(1024);
    assert!(matches!(decide_turn(&tight), Verdict::Wait(Some(note)) if note.contains("memory")));
    // The most turns that run at once is a ceiling the starvation time does not lift.
    let mut full = lane(0.0, vec![started(600, 0.1); 16]);
    full.waited = Duration::from_secs(full.gate.wait_secs);
    assert!(matches!(decide_turn(&full), Verdict::Wait(Some(_))));
}

#[test]
fn the_cost_of_a_turn_follows_what_turns_use() {
    let gate = TurnGate::default();
    assert_eq!(learned(&gate, 1.0, &[], 10), 1.0);
    let up = learned(&gate, 1.0, &[3.0, 5.0], 10);
    assert!(up > 1.0 && up < 3.0, "{up}");
    assert!(learned(&gate, 1.0, &[0.0], 10) >= 0.1);
    assert_eq!(learned(&gate, 9.0, &[90.0; 8], 10), 10.0);
}
