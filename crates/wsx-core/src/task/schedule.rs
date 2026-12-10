//! The machine's scheduler: when a heavy run (a scenario round, a task's checks, a deploy's smoke
//! test) may start on this Mac, and in which order the waiting runs go. Plain rules over plain
//! facts; the lock files and tickets that hold the runs are `crates/wsx/src/task/slot.rs`.
//! ref: docs/design/scheduler.md, docs/tasks.md "Check slot"

use super::status::Waiter;
use super::{Actor, TaskRecord};
use std::path::Path;
use std::time::{Duration, Instant};

/// The most scenario rounds at once; the load, memory and disk of the moment decide how many.
pub const MAX_SCENARIO_RUNS: usize = 3;

// ^ Measured limits (docs/design/scheduler.md "Measured"). Load is the 1-minute average per core.
/// A first run starts under this load; a run that waited `LOAD_WAIT` starts anyway.
const START_LOAD: f64 = 2.5;
const LOAD_WAIT: Duration = Duration::from_secs(15 * 60);
/// A run beside another starts under this load, with this much memory and disk free, and when the
/// newest run is older than `SETTLE`: the load average shows a new run only after a minute.
const WIDEN_LOAD: f64 = 1.5;
pub const SETTLE: Duration = Duration::from_secs(90);
const RUN_RAM_MB: u64 = 3 * 1024;
const RUN_DISK_MB: u64 = 3 * 1024;
// ^ PTYs a run adds at its peak (docs/design/scheduler.md "Measured"): the Mac has `kern.tty.ptmx_max`
// of them for every process, and a run that finds none fails with `failed to openpty`.
/// A task's checks (nextest).
pub const CHECK_PTYS: u64 = 60;
const TASK_ROUND_PTYS: u64 = 222;
/// The larger round: what a scenarios-lane run takes until its command says, and what a holder that
/// has just started may still open.
pub const WEB_ROUND_PTYS: u64 = 274;
const SMOKE_PTYS: u64 = 71;

/// The PTYs a command of the scenarios lane needs free to start: its peak. The rounds are
/// `scenario.py task` and `web`; `runtime-smoke.py` has its own; any other command takes a check's.
pub fn run_ptys(command: &str) -> u64 {
    match scenario_of(command) {
        "task" => TASK_ROUND_PTYS,
        "web" => WEB_ROUND_PTYS,
        _ if command.contains("runtime-smoke.py") => SMOKE_PTYS,
        _ => CHECK_PTYS,
    }
}

/// The order of the runs that wait: a deploy or release, a land's checks, a task others wait for, a
/// task the owner asked for, the rest. The queue sorts tickets by it, then by arrival.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// A deploy's or a release's gate (`wsx task slot`): it makes landed work live, so no task
    /// round goes before it.
    Deploy = 0,
    /// The checks of a rebased revision that lands when they pass: closest to main.
    Land = 1,
    /// Another open task waits for this one to land (`after`).
    Urgent = 2,
    /// The owner opened the task.
    Asked = 3,
    Normal = 4,
}

/// The priority of a task's run. Read from the record and `status::waiters`; nothing else stores
/// urgency.
pub fn urgency(record: &TaskRecord, waiters: &[Waiter]) -> Priority {
    match waiters.first() {
        Some(_) => Priority::Urgent,
        None if record.created_by == Actor::Owner => Priority::Asked,
        None => Priority::Normal,
    }
}

/// What the Mac has now.
#[derive(Clone, Copy, Debug)]
pub struct Machine {
    pub load1: f64,
    pub cores: usize,
    pub free_ram_mb: Option<u64>,
    pub free_disk_mb: Option<u64>,
    /// `kern.tty.ptmx_max` minus the PTYs in use, and `kern.tty.ptmx_max`.
    pub free_ptys: Option<u64>,
    pub total_ptys: Option<u64>,
}

/// The 1, 5 and 15 minute load averages. The one reader: `sample` and wsxd's `this-mac` panel use it.
pub fn load_average() -> Option<[f64; 3]> {
    extern "C" {
        // ^ POSIX on macOS and Linux; libc declares it for Linux only.
        fn getloadavg(loadavg: *mut f64, nelem: std::ffi::c_int) -> std::ffi::c_int;
    }
    let mut load = [0f64; 3];
    // SAFETY: room for the 3 values asked for.
    (unsafe { getloadavg(load.as_mut_ptr(), 3) } == 3).then_some(load)
}

/// The Mac's load, free memory and free disk (on the volume of `disk`) now.
pub fn sample(disk: &Path) -> Machine {
    let load1 = load_average().map_or(0.0, |load| load[0]);
    let (total_ptys, free_ptys) = pty_pool().unzip();
    Machine {
        load1,
        cores: std::thread::available_parallelism().map_or(1, usize::from),
        free_ram_mb: free_ram_mb(),
        free_disk_mb: super::store::free_mb(disk),
        free_ptys,
        total_ptys,
    }
}

/// The Mac's PTY pool: its size and the PTYs left, the size minus the slave devices that exist (one
/// per PTY in use; `/dev/ttysNNN` on macOS, `/dev/pts/N` on Linux).
fn pty_pool() -> Option<(u64, u64)> {
    #[cfg(target_os = "macos")]
    let (max, dir, prefix) = {
        let mut max: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>();
        // SAFETY: `max` and `len` are the int and its size the sysctl writes.
        let status = unsafe {
            libc::sysctlbyname(
                c"kern.tty.ptmx_max".as_ptr(),
                (&mut max as *mut libc::c_int).cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        (
            u64::try_from(max).ok().filter(|_| status == 0)?,
            "/dev",
            "ttys",
        )
    };
    #[cfg(not(target_os = "macos"))]
    let (max, dir, prefix) = {
        let max = std::fs::read_to_string("/proc/sys/kernel/pty/max").ok()?;
        (max.trim().parse::<u64>().ok()?, "/dev/pts", "")
    };
    let used = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            name.to_str()
                .and_then(|name| name.strip_prefix(prefix))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .count() as u64;
    Some((max, max.saturating_sub(used)))
}

#[cfg(target_os = "macos")]
fn free_ram_mb() -> Option<u64> {
    use std::sync::OnceLock;
    // ^ Each mach_host_self() adds a reference to the port: ask once in the process's life.
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    #[allow(deprecated)]
    // SAFETY: no arguments; the port stays valid for the process.
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    // SAFETY: the out-parameter is HOST_VM_INFO64's struct and the count its size.
    let mut stats: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    let status = unsafe {
        libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            (&mut stats as *mut libc::vm_statistics64).cast(),
            &mut count,
        )
    };
    // SAFETY: no arguments.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(0) as u64;
    // ^ What the kernel gives back without swapping: free, inactive and purgeable pages.
    let pages = u64::from(stats.free_count)
        + u64::from(stats.inactive_count)
        + u64::from(stats.purgeable_count);
    (status == libc::KERN_SUCCESS).then_some(pages * page / (1024 * 1024))
}

#[cfg(not(target_os = "macos"))]
fn free_ram_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb = text
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?;
    Some(kb / 1024)
}

/// A lane of runs as it stands when a waiter asks.
pub struct Lane {
    pub machine: Machine,
    /// Runs that hold a slot, and how many of them took it less than `SETTLE` ago.
    pub holders: usize,
    pub fresh: usize,
    /// Waiters in front of this one.
    pub ahead: usize,
    /// How long the run has waited for the load with the lane free (`load_waited`).
    pub waited: Duration,
    /// PTYs a run of the lane needs free; 0 when the machine rules are off for it.
    pub ptys: u64,
    /// The load, memory and disk rule sets the width. Off, the lane is first come, first served with
    /// its `max` slots: the checks lane, and a scenarios lane whose width the owner fixed
    /// (`WSX_SCENARIO_SLOTS`, which every fixture sets).
    pub paced: bool,
    /// The slots the lane has.
    pub max: usize,
    /// `tasks.minFreeGb` in MiB: a run beside another leaves it free.
    pub min_free_mb: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Take a slot now.
    Go,
    /// Wait here; the note says why, for the reason line.
    Wait(Option<String>),
}

/// A wait reason without its list of the busiest groups: the CPU figures change at each reading, and
/// a waiter says its reason again only when the rest changes.
pub fn wait_key(reason: &str) -> String {
    match (reason.find(" ("), reason.find("), ")) {
        (Some(from), Some(to)) if from < to => format!("{}{}", &reason[..from], &reason[to + 1..]),
        _ => reason.to_string(),
    }
}

/// How long a run has waited for the load: the clock runs only while the lane is free for it (no
/// holder, none ahead), so a run that queued behind a long scenario round still waits the whole
/// `LOAD_WAIT` for a quieter Mac once its turn comes, not none (the deploy's smoke test failed on a
/// timed assert that way).
pub fn load_waited(since: &mut Option<Instant>, lane_free: bool) -> Duration {
    if !lane_free {
        *since = None;
        return Duration::ZERO;
    }
    since.get_or_insert_with(Instant::now).elapsed()
}

/// Why the run waits for PTYs, if it does: a run that starts without one fails with `failed to
/// openpty`. The holders' open PTYs are already missing from `free`; a holder that took its slot
/// less than `SETTLE` ago may still open a round's worth, so each of them counts one. A need above the
/// pool never comes free, so it waits for the lane instead, or starts when the lane is empty.
fn pty_wait(lane: &Lane, free: Option<u64>, total: Option<u64>) -> Option<String> {
    // ^ `lane.ptys` 0 is the rule off for the lane (the turn lane, fixtures): holders add nothing.
    if lane.ptys == 0 {
        return None;
    }
    let (free, total) = (free?, total.unwrap_or(u64::MAX));
    let need = lane.ptys + lane.fresh as u64 * WEB_ROUND_PTYS;
    match (free >= need, need > total) {
        (true, _) => None,
        (false, false) => Some(format!(
            "waiting for PTYs: {free} free, a round needs ~{need}"
        )),
        (false, true) if lane.holders == 0 => None,
        (false, true) => Some(format!(
            "waiting for the lane: a round needs ~{} PTYs, the pool has {total}",
            lane.ptys
        )),
    }
}

/// Whether the run starts now or waits for the lane. A lane starts a first run when the load
/// allows (a loaded Mac does not starve it: past `LOAD_WAIT` it starts), and a run beside another
/// only when load, memory, disk and the settle time allow.
pub fn decide(lane: &Lane) -> Verdict {
    let Machine {
        load1,
        cores,
        free_ram_mb,
        free_disk_mb,
        free_ptys,
        total_ptys,
    } = lane.machine;
    let cores_f = cores as f64;
    if let Some(note) = pty_wait(lane, free_ptys, total_ptys) {
        return Verdict::Wait(Some(note));
    }
    if !lane.paced && lane.ahead == 0 {
        return Verdict::Go;
    }
    if lane.paced && lane.ahead == 0 && lane.holders == 0 {
        return match load1 < START_LOAD * cores_f || lane.waited >= LOAD_WAIT {
            true => Verdict::Go,
            false => {
                // ^ Read only when a wait shows the load (`procs::top_groups` reads once per 10 s).
                let blame = super::procs::blame(3).map_or_else(String::new, |b| format!(" ({b})"));
                Verdict::Wait(Some(format!(
                    "load {load1:.0} on {cores} cores{blame}, it starts under {:.0}",
                    START_LOAD * cores_f
                )))
            }
        };
    }
    if lane.paced && lane.ahead == 0 && lane.holders < lane.max {
        let settled = lane.fresh == 0;
        let roomy = free_ram_mb.is_none_or(|free| free >= RUN_RAM_MB)
            && free_disk_mb.is_none_or(|free| free >= lane.min_free_mb + RUN_DISK_MB);
        if load1 < WIDEN_LOAD * cores_f && roomy && settled {
            return Verdict::Go;
        }
    }
    Verdict::Wait(None)
}

/// Whether the load leaves a timing run (`wsx task slot --alone`) room to measure: the headroom a
/// run beside another needs, or `LOAD_WAIT` waited, so a Mac that stays loaded does not starve it.
pub fn has_room(load1: f64, cores: usize, waited: Duration) -> bool {
    load1 < WIDEN_LOAD * cores as f64 || waited >= LOAD_WAIT
}

/// The scenario a command runs: the word after `scenario.py`, else the command.
fn scenario_of(command: &str) -> &str {
    let mut words = command
        .split_whitespace()
        .skip_while(|w| !w.ends_with("scenario.py"));
    words.nth(1).unwrap_or(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(holders: usize, ahead: usize, load1: f64) -> Lane {
        Lane {
            machine: Machine {
                load1,
                cores: 10,
                free_ram_mb: Some(16 * 1024),
                free_disk_mb: Some(40 * 1024),
                free_ptys: Some(10_000),
                total_ptys: Some(511),
            },
            holders,
            fresh: 0,
            ahead,
            waited: Duration::ZERO,
            ptys: TASK_ROUND_PTYS,
            paced: true,
            max: 3,
            min_free_mb: 3 * 1024,
        }
    }

    #[test]
    fn width_follows_load_ram_and_disk() {
        assert_eq!(decide(&lane(0, 0, 18.0)), Verdict::Go);
        assert!(matches!(
            decide(&lane(0, 0, 30.0)),
            Verdict::Wait(Some(_))
        ));
        // A run that waited past the load wait starts on a loaded Mac.
        let mut late = lane(0, 0, 30.0);
        late.waited = LOAD_WAIT;
        assert_eq!(decide(&late), Verdict::Go);
        // A second run needs headroom; at load 18 the lane stays at one.
        assert_eq!(decide(&lane(1, 0, 8.0)), Verdict::Go);
        assert_eq!(decide(&lane(1, 0, 18.0)), Verdict::Wait(None));
        let mut few = lane(1, 0, 8.0);
        few.machine.free_ram_mb = Some(1024);
        assert_eq!(decide(&few), Verdict::Wait(None));
        let mut fresh = lane(1, 0, 8.0);
        fresh.fresh = 1;
        assert_eq!(decide(&fresh), Verdict::Wait(None));
        // The lane's slots are a ceiling.
        assert_eq!(decide(&lane(3, 0, 1.0)), Verdict::Wait(None));
        // A lane that is not paced starts at once, whatever the load.
        let mut fixed = lane(0, 0, 90.0);
        fixed.paced = false;
        assert_eq!(decide(&fixed), Verdict::Go);
    }

    #[test]
    fn the_load_wait_counts_only_while_the_lane_is_free() {
        // A deploy's smoke test (`wsx task slot python3 -B scripts/runtime-smoke.py`) behind a round.
        let mut since = None;
        assert_eq!(load_waited(&mut since, false), Duration::ZERO);
        assert!(since.is_none());
        // The round ends; the Mac is still loaded: the smoke test waits, with the load as reason.
        let mut free = lane(0, 0, 50.0);
        free.waited = load_waited(&mut since, true);
        assert!(
            matches!(decide(&free), Verdict::Wait(Some(note)) if note.starts_with("load 50"))
        );
        // A holder again (another run took the slot) resets the clock; only a full `LOAD_WAIT` of
        // a free lane lets it start.
        assert_eq!(load_waited(&mut since, false), Duration::ZERO);
        assert!(since.is_none());
        free.waited = LOAD_WAIT;
        assert_eq!(decide(&free), Verdict::Go);
    }

    #[test]
    fn a_run_waits_for_the_ptys_its_round_needs() {
        let mut few = lane(0, 0, 1.0);
        few.machine.free_ptys = Some(TASK_ROUND_PTYS - 1);
        assert_eq!(
            decide(&few),
            Verdict::Wait(Some(format!(
                "waiting for PTYs: {} free, a round needs ~{TASK_ROUND_PTYS}",
                TASK_ROUND_PTYS - 1
            )))
        );
        // The deploy of ef4f396d: the smoke test behind an older round, 421 free. The round's PTYs
        // are open and missing from `free`; the smoke test needs only its own peak.
        let mut deploy = lane(1, 0, 1.0);
        deploy.machine.free_ptys = Some(421);
        deploy.ptys = run_ptys("python3 -B scripts/runtime-smoke.py");
        assert_eq!(decide(&deploy), Verdict::Go);
        // A holder that took its slot 10 s ago may still open its round: wait, with the reason.
        let mut new = lane(1, 0, 1.0);
        new.machine.free_ptys = Some(421);
        new.fresh = 1;
        assert_eq!(
            decide(&new),
            Verdict::Wait(Some(
                "waiting for PTYs: 421 free, a round needs ~496".to_string()
            ))
        );
        // Peak plus the holder's above the pool never comes free: it waits for the lane.
        new.ptys = WEB_ROUND_PTYS;
        assert_eq!(
            decide(&new),
            Verdict::Wait(Some(
                "waiting for the lane: a round needs ~274 PTYs, the pool has 511".to_string()
            ))
        );
        // A need that fits the pool but not the free PTYs waits for them.
        new.ptys = CHECK_PTYS;
        new.machine.free_ptys = Some(300);
        assert_eq!(
            decide(&new),
            Verdict::Wait(Some(format!(
                "waiting for PTYs: 300 free, a round needs ~{}",
                CHECK_PTYS + WEB_ROUND_PTYS
            )))
        );
        // A peak above the pool never comes free: it starts on an empty lane, else waits for it.
        let mut big = lane(0, 0, 1.0);
        big.machine.total_ptys = Some(200);
        big.machine.free_ptys = Some(100);
        assert_eq!(decide(&big), Verdict::Go);
        big.holders = 1;
        assert!(matches!(decide(&big), Verdict::Wait(Some(_))));
        // No wait names a need above the pool, whatever the lane holds.
        for (holders, fresh) in [(0, 0), (1, 0), (1, 1), (3, 3)] {
            for free in [0, 100, 300, 511] {
                let mut lane = lane(holders, 0, 1.0);
                lane.fresh = fresh;
                lane.machine.free_ptys = Some(free);
                if let Verdict::Wait(Some(note)) = decide(&lane) {
                    let need = note.rsplit_once('~').and_then(|(_, n)| {
                        n.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
                    });
                    assert!(need.is_none_or(|need: u64| need <= 511), "{note}");
                }
            }
        }
        // The pool counts for an unpaced lane too.
        few.paced = false;
        assert!(matches!(decide(&few), Verdict::Wait(Some(_))));
        // A pool that is not known, or a lane with the rule off, does not hold a run.
        few.machine.free_ptys = None;
        assert_eq!(decide(&few), Verdict::Go);
        let mut off = lane(0, 0, 1.0);
        off.machine.free_ptys = Some(0);
        off.ptys = 0;
        off.holders = 1;
        off.fresh = 1;
        off.paced = false;
        assert_eq!(decide(&off), Verdict::Go);
        assert_eq!(run_ptys("python3 -B scripts/scenario.py task"), 222);
        assert_eq!(run_ptys("python3 -B scripts/scenario.py web"), 274);
        assert_eq!(run_ptys("python3 -B scripts/foo.py"), CHECK_PTYS);
        // The deploy gate: both steps in one command, its peak is the smoke test's.
        let gate =
            "sh -c python3 -B scripts/runtime-smoke.py && sh scripts/terminal-context-check.sh";
        assert_eq!(run_ptys(gate), SMOKE_PTYS);
    }
}
