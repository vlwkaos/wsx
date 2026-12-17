//! The check slots: per lane, flock files and a queue of tickets for every task host of this wsx
//! state folder. `wsx_core::task::schedule` decides who may start (the load, memory and disk of the
//! Mac, urgency); this file holds the runs. The `checks` lane takes plain checks, one at a
//! time; the `scenarios` lane the slow end-to-end ones, up to `schedule::MAX_SCENARIO_RUNS` at once.
//! The disk and limit queues (`tasks/disk-slot/`) use the same tickets with one slot and no rule:
//! one task resumes at a time, and holds the slot for a short settle time. The `turns` lane
//! holds one slot per running worker turn, for the turn's life (`schedule::decide_turn`).
//! ref: docs/tasks.md "Checks, revisions and report", docs/design/scheduler.md
//!
//! A slot is an `flock` on `tasks/<queue>/slot.lock`, which the kernel drops with the process,
//! so a killed host never blocks the queue. A waiter queues as a ticket file that it keeps
//! locked; a ticket whose lock is free belongs to a dead waiter and is removed. Ticket names
//! sort the queue: by `Priority`, then first come, first served.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};
use wsx_core::fs_util::{write_atomic, AtomicWrite};
use wsx_core::model::workspace::TurnGate;
pub use wsx_core::task::schedule::Priority;
use wsx_core::task::schedule::{self, Running, TurnLane, Verdict};
use wsx_core::task::{now_unix_ms, procs, store};

const POLL: Duration = Duration::from_millis(250);
const SLOT_FILE: &str = "slot.lock";

/// Which machine-wide queue a check run waits in. ref: docs/tasks.md "Check slot"
#[derive(Clone, Copy)]
pub enum Lane {
    /// `tasks.checks` runs. The directory keeps its old name, so older hosts still serialize.
    Checks,
    /// A worker's `check-run` that names a scenario.
    Scenarios,
    /// A worker turn, from its start to its end, while the Mac has room (`schedule::decide_turn`).
    Turns,
}

impl Lane {
    fn queue(self) -> &'static str {
        match self {
            Lane::Checks => "check-slot",
            Lane::Scenarios => "scenario-slot",
            Lane::Turns => "turn-slot",
        }
    }

    /// The most runs of the lane at once; `WSX_SCENARIO_SLOTS` lowers it (a fixture sets 1). The
    /// turns lane's width is `tasks.turns.max` (`Want::width`).
    fn max(self) -> usize {
        match self {
            Lane::Checks | Lane::Turns => 1,
            Lane::Scenarios => std::env::var("WSX_SCENARIO_SLOTS")
                .ok()
                .and_then(|n| n.parse().ok())
                .filter(|n| *n > 0)
                .map_or(schedule::MAX_SCENARIO_RUNS, |n: usize| {
                    n.min(schedule::MAX_SCENARIO_RUNS)
                }),
        }
    }

    fn what(self) -> &'static str {
        match self {
            Lane::Checks => "the check slot",
            Lane::Scenarios => "the scenario test slot",
            Lane::Turns => "the turn slot",
        }
    }
}

/// Whether the machine rules (load, memory, disk, PTYs, turn gate) apply: they do unless the owner fixed
/// the width (`WSX_SCENARIO_SLOTS`, which every fixture sets); then each lane is first come, first served.
pub fn ruled() -> bool {
    std::env::var_os("WSX_SCENARIO_SLOTS").is_none()
}

/// A run's place in a lane.
pub struct Want {
    pub lane: Lane,
    pub priority: Priority,
    /// `tasks.minFreeGb` in MiB, which a second run leaves free.
    pub min_free_mb: u64,
    /// `tasks.turns`, for the turns lane.
    pub gate: TurnGate,
}

impl Want {
    pub fn new(lane: Lane, priority: Priority) -> Want {
        Want {
            lane,
            priority,
            min_free_mb: 0,
            gate: TurnGate::default(),
        }
    }

    /// A place in the lane's queue.
    pub fn ticket(&self) -> io::Result<Ticket> {
        let width = match self.lane {
            Lane::Turns => self.gate.max,
            lane => lane.max(),
        };
        Ticket::join(self.lane.queue(), self.lane.what(), width, self.priority)
    }
}

/// The held slot; dropping it frees the slot.
pub struct Slot {
    #[allow(dead_code)]
    file: File,
}

fn try_lock(file: &File) -> bool {
    // SAFETY: the descriptor is open for the life of `file`.
    unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

/// Wait for a slot. `label` names the holder to the waiters (`demo t3`); `queued` hears each new
/// reason this run waits, never when the slot is free at once.
pub fn take(want: &Want, label: &str, mut queued: impl FnMut(String)) -> io::Result<Slot> {
    let ticket = want.ticket()?;
    let mut load_since = None;
    let mut said = String::new();
    loop {
        let decided = admit(&ticket, want, label, &mut load_since);
        match decided {
            Ok(slot) => return Ok(slot),
            Err(reason) if schedule::wait_key(&reason) != schedule::wait_key(&said) => {
                queued(reason.clone());
                said = reason;
            }
            Err(_) => {}
        }
        std::thread::sleep(POLL);
    }
}

/// Ask the lane's rule (`schedule::decide`) whether `ticket`'s run starts now: the slot, else the
/// reason it waits. `load_since` is the run's load clock (`schedule::load_waited`).
pub fn admit(
    ticket: &Ticket,
    want: &Want,
    label: &str,
    load_since: &mut Option<Instant>,
) -> Result<Slot, String> {
    let lane = want.lane;
    if matches!(lane, Lane::Turns) {
        return admit_turn(ticket, want, label, load_since);
    }
    ticket.try_take_by(label, true, |held| {
        schedule::decide(&schedule::Lane {
            machine: schedule::sample(&store::state_dir()),
            holders: held.holders,
            fresh: held.fresh,
            ahead: held.ahead,
            waited: schedule::load_waited(load_since, held.holders + held.ahead == 0),
            ptys: ruled(),
            paced: matches!(lane, Lane::Scenarios) && ruled(),
            max: lane.max(),
            min_free_mb: want.min_free_mb,
        })
    })
}

/// The turns lane: a turn starts when the Mac has room now (`schedule::decide_turn`). Only the
/// head of the queue reads the Mac; the running turns' CPU comes from the reading by their
/// holder labels, and each admission folds the cores the older ones use into the learned cost.
fn admit_turn(
    ticket: &Ticket,
    want: &Want,
    label: &str,
    load_since: &mut Option<Instant>,
) -> Result<Slot, String> {
    let gate = want.gate;
    ticket.try_take_by(label, false, |held| {
        let waited = schedule::load_waited(load_since, held.ahead == 0);
        if held.ahead > 0 {
            return Verdict::Wait(None);
        }
        let machine = schedule::sample(&store::state_dir());
        let usage = procs::usage(Duration::from_secs(gate.poll_secs));
        let cost = turn_cost(&gate);
        let lane = TurnLane {
            machine,
            gate,
            in_use: usage
                .as_ref()
                .map_or(machine.load1.min(machine.cores as f64), |usage| usage.total),
            running: held
                .running
                .iter()
                .map(|(holder, age)| Running {
                    age: *age,
                    cores: usage.as_ref().map_or(0.0, |usage| usage.cores_of(holder)),
                })
                .collect(),
            cost,
            ahead: held.ahead,
            waited,
        };
        let verdict = schedule::decide_turn(&lane);
        if verdict == Verdict::Go {
            let seen: Vec<f64> = lane
                .running
                .iter()
                .filter(|turn| turn.age >= Duration::from_secs(gate.watch_secs))
                .map(|turn| turn.cores)
                .collect();
            let next = schedule::learned(&gate, cost, &seen, machine.cores);
            if next != cost {
                let _ = write_atomic(
                    &cost_file(),
                    next.to_string().as_bytes(),
                    AtomicWrite::replace(),
                );
            }
        }
        verdict
    })
}

/// The learned cost of a turn in cores: one number in `tasks/turn-slot/cost`, the setting's seed
/// while the file is missing or unreadable.
fn turn_cost(gate: &TurnGate) -> f64 {
    fs::read_to_string(cost_file())
        .ok()
        .and_then(|text| text.trim().parse::<f64>().ok())
        .filter(|cost| cost.is_finite() && *cost > 0.0)
        .unwrap_or(gate.cost_cores)
}

fn cost_file() -> PathBuf {
    store::state_dir()
        .join("tasks")
        .join(Lane::Turns.queue())
        .join("cost")
}

/// The slots of a lane as a waiter sees them.
pub struct Held {
    pub holders: usize,
    /// The holders and how long each has held its slot.
    pub running: Vec<(String, Duration)>,
    /// The holders that took their slot less than `schedule::SETTLE` ago.
    pub fresh: usize,
    pub ahead: usize,
}

/// A place in the queue of `tasks/<queue>/`, kept while this value lives.
pub struct Ticket {
    dir: PathBuf,
    name: String,
    /// Locked while it lives, so the waiters behind it know it is not a dead one.
    #[allow(dead_code)]
    file: File,
    slots: Vec<File>,
    what: &'static str,
}

impl Ticket {
    /// Join the queue of `tasks/<queue>/`; `what` names its slot in the reasons.
    pub fn join(
        queue: &str,
        what: &'static str,
        slots: usize,
        priority: Priority,
    ) -> io::Result<Ticket> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let dir = store::state_dir().join("tasks").join(queue);
        DirBuilder::new().mode(0o700).recursive(true).create(&dir)?;
        let slots = (0..slots)
            .map(|n| {
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(dir.join(slot_file(n)))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let name = ticket_name(
            priority,
            now_unix_ms(),
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed),
        );
        // ^ Locked before it gets its name, so no other waiter takes a new ticket for a dead one.
        let staged = dir.join(format!(".{name}"));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)?;
        let renamed = match try_lock(&file) {
            true => fs::rename(&staged, dir.join(&name)),
            false => Err(io::Error::other("cannot lock a new queue ticket")),
        };
        if let Err(error) = renamed {
            let _ = fs::remove_file(&staged);
            return Err(error);
        }
        Ok(Ticket {
            dir,
            name,
            file,
            slots,
            what,
        })
    }

    /// The slot when no live ticket is ahead and nobody holds it, else the reason it waits.
    /// The disk and limit queues take it this way: one slot, no rule.
    pub fn try_take(&self, label: &str) -> Result<Slot, String> {
        self.try_take_by(label, true, |held| match held.ahead + held.holders {
            0 => Verdict::Go,
            _ => Verdict::Wait(None),
        })
    }

    /// The slot when `decide` says go and a slot is free, else the reason the run waits:
    /// "queued for <slot> behind <holders>[ and <n> more][; <note>]"; a lane whose holders do not
    /// block the run (`names_holders` false: turns) names none.
    pub fn try_take_by(
        &self,
        label: &str,
        names_holders: bool,
        decide: impl FnOnce(&Held) -> Verdict,
    ) -> Result<Slot, String> {
        let ahead = live_ahead(&self.dir, &self.name);
        let held: Vec<(String, SystemTime)> = (0..self.slots.len())
            .map(|n| self.dir.join(slot_file(n)))
            .filter(|path| File::open(path).is_ok_and(|file| !try_lock(&file)))
            .filter_map(|path| {
                let at = fs::metadata(&path).and_then(|meta| meta.modified()).ok()?;
                Some((fs::read_to_string(path).ok()?, at))
            })
            .collect();
        let fresh = held
            .iter()
            .filter(|(_, at)| at.elapsed().unwrap_or_default() < schedule::SETTLE)
            .count();
        let running = held
            .iter()
            .map(|(label, at)| (label.clone(), at.elapsed().unwrap_or_default()))
            .collect();
        let note = match decide(&Held {
            holders: held.len(),
            running,
            fresh,
            ahead,
        }) {
            Verdict::Go => {
                if let Some(slot) = self.slots.iter().find(|slot| try_lock(slot)) {
                    // ^ A clone shares the lock, which lasts until its last descriptor closes.
                    let mut holder = slot
                        .try_clone()
                        .map_err(|error| format!("cannot hold {}: {error}", self.what))?;
                    let _ = holder
                        .set_len(0)
                        .and_then(|()| holder.write_all(label.as_bytes()));
                    return Ok(Slot { file: holder });
                }
                None
            }
            Verdict::Wait(note) => note,
        };
        // ^ A slot whose lock is free names no holder: its file keeps the last one's label.
        let holders = held
            .into_iter()
            .filter(|_| names_holders)
            .map(|(label, _)| label)
            .collect::<Vec<_>>()
            .join(", ");
        let mut reason = format!("queued for {}", self.what);
        if !holders.is_empty() {
            reason.push_str(&format!(" behind {holders}"));
            if ahead > 0 {
                reason.push_str(&format!(" and {ahead} more"));
            }
        }
        if holders.is_empty() && ahead > 0 {
            reason.push_str(&format!("; {ahead} more ahead"));
        }
        if let Some(note) = note {
            reason.push_str(&format!("; {note}"));
        }
        Err(reason)
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.dir.join(&self.name));
    }
}

/// A ticket's name; the queue sorts by it: urgency first, then arrival.
fn ticket_name(priority: Priority, unix_ms: u64, pid: u32, sequence: u64) -> String {
    format!("q-{}-{unix_ms:016}-{pid:010}-{sequence:06}", priority as u8)
}

/// The lock file of slot `n`; the first keeps the name older hosts use.
fn slot_file(n: usize) -> String {
    match n {
        0 => SLOT_FILE.to_string(),
        n => format!("slot-{n}.lock"),
    }
}

/// Live tickets before `name`; dead ones (their lock free) are removed.
fn live_ahead(dir: &Path, name: &str) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            let other = entry.file_name();
            let other = other.to_string_lossy();
            if !other.starts_with("q-") || *other >= *name {
                return false;
            }
            match File::open(entry.path()) {
                Ok(file) if try_lock(&file) => {
                    let _ = fs::remove_file(entry.path());
                    false
                }
                Ok(_) => true,
                Err(_) => false,
            }
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickets_sort_by_urgency_then_arrival() {
        let mut queue = [
            ticket_name(Priority::Normal, 1, 1, 0),
            ticket_name(Priority::Asked, 2, 1, 1),
            ticket_name(Priority::Urgent, 3, 1, 2),
            ticket_name(Priority::Land, 4, 1, 3),
            ticket_name(Priority::Urgent, 2, 1, 4),
        ];
        queue.sort();
        let order: Vec<u8> = queue.iter().map(|name| name.as_bytes()[2] - b'0').collect();
        assert_eq!(order, [1, 2, 2, 3, 4]);
        // Within a priority the earlier arrival goes first.
        assert!(queue[1] < queue[2] && queue[1].contains("0000000000000002"));
    }

    #[test]
    fn a_turn_slot_is_held_per_turn_and_no_holder_blocks_the_next() {
        let state = std::env::temp_dir().join(format!("wsx-turn-slot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&state);
        fs::create_dir_all(&state).unwrap();
        // SAFETY: this test is the only one that reads the environment, in its own process under nextest.
        unsafe { std::env::set_var("XDG_STATE_HOME", &state) };
        let want = Want::new(Lane::Turns, Priority::Normal);
        let tickets: Vec<Ticket> = (0..4).map(|_| want.ticket().unwrap()).collect();
        // Three turns take a slot each, one after the other, and each sees the ones before it.
        let slots: Vec<Slot> = tickets[..3]
            .iter()
            .enumerate()
            .map(|(n, ticket)| {
                ticket
                    .try_take_by(&format!("demo t{n}"), false, |held| {
                        assert_eq!(held.running.len(), n);
                        Verdict::Go
                    })
                    .unwrap()
            })
            .collect();
        // The fourth is told to wait by the rule; the running turns are not named as the cause.
        let reason = tickets[3]
            .try_take_by("demo t3", false, |_| Verdict::Wait(None))
            .err()
            .unwrap();
        assert_eq!(reason, "queued for the turn slot; 3 more ahead");
        drop(slots);
        let _ = fs::remove_dir_all(&state);
    }
}
