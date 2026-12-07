//! The TUI's one clock: when each source is read again, and how long the loop waits for input.
//! Every screen reads the same `Due` of a loop pass; none keeps its own interval.
//! ref: docs/design/tui-refresh/README.md
use std::time::{Duration, Instant};
use wsx_core::config::global::RefreshConfig;

/// A source the TUI reads again on a clock (`RefreshConfig` names its interval).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    Selection,
    /// The selected worktree's network fetch: `Selection`'s interval, never asked at once, so
    /// a held key passing many worktrees starts no fetch per worktree.
    Fetch,
    Animation,
    Cursor,
    Chats,
    Panels,
    Retry,
    Probe,
    Asks,
    Review,
    Git,
    Workspace,
    Usage,
}

const READS: [Read; 13] = [
    Read::Selection,
    Read::Fetch,
    Read::Animation,
    Read::Cursor,
    Read::Chats,
    Read::Panels,
    Read::Retry,
    Read::Probe,
    Read::Asks,
    Read::Review,
    Read::Git,
    Read::Workspace,
    Read::Usage,
];

impl Read {
    fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// The reads due in one pass of the loop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Due(u16);

impl Due {
    pub fn has(self, read: Read) -> bool {
        self.0 & read.bit() != 0
    }
}

pub struct Refresh {
    config: RefreshConfig,
    last: [Instant; READS.len()],
    soon: u16,
    due: Due,
    last_input: Instant,
    answers_until: Option<Instant>,
    /// ^ Spreads the full workspace reads of several TUIs on one wsxd.
    jitter: Duration,
}

impl Refresh {
    pub fn new(config: RefreshConfig) -> Self {
        let now = Instant::now();
        Self {
            config,
            last: [now; READS.len()],
            soon: 0,
            due: Due::default(),
            last_input: now,
            answers_until: None,
            jitter: Duration::from_millis(u64::from(std::process::id() % 500)),
        }
    }

    pub fn configure(&mut self, config: RefreshConfig) {
        self.config = config;
    }

    fn every(&self, read: Read) -> Duration {
        let c = &self.config;
        let ms = match read {
            Read::Selection | Read::Fetch => c.selection_ms,
            Read::Animation => c.animation_ms,
            Read::Cursor => c.cursor_ms,
            Read::Chats => c.chats_ms,
            Read::Panels => c.panels_ms,
            Read::Retry => c.retry_ms,
            Read::Probe => c.probe_ms,
            Read::Asks => c.asks_ms,
            Read::Review => c.review_ms,
            Read::Git => c.git_ms,
            Read::Workspace => c.workspace_ms,
            Read::Usage => c.usage_ms,
        };
        let jitter = if read == Read::Workspace {
            self.jitter
        } else {
            Duration::ZERO
        };
        Duration::from_millis(ms.max(1)) + jitter
    }

    /// Read `read` in the next pass, whatever its clock says.
    pub fn soon(&mut self, read: Read) {
        debug_assert!(read != Read::Fetch, "a fetch runs on its clock only");
        self.soon |= read.bit();
    }

    /// Start `read`'s interval again from now (a resume read everything just now).
    pub fn restart(&mut self, read: Read) {
        self.last[read as usize] = Instant::now();
    }

    /// The reads due in this pass; each one's interval starts again. Every screen polls with it.
    pub fn pass(&mut self) -> Due {
        let now = Instant::now();
        let mut bits = std::mem::take(&mut self.soon);
        for read in READS {
            if now.saturating_duration_since(self.last[read as usize]) >= self.every(read) {
                bits |= read.bit();
            }
            if bits & read.bit() != 0 {
                self.last[read as usize] = now;
            }
        }
        self.due = Due(bits);
        self.due
    }

    /// Input came: the outer terminal is not asked for its modes meanwhile, and the answers of
    /// the reads the input started are drawn as soon as they come.
    pub fn input(&mut self) {
        let now = Instant::now();
        self.last_input = now;
        self.answers_until = Some(now + Duration::from_millis(self.config.answer_window_ms));
    }

    /// Whether to ask the outer terminal for its modes: its clock is due and no input came
    /// for as long.
    pub fn probe_due(&self) -> bool {
        self.due.has(Read::Probe) && self.last_input.elapsed() >= self.every(Read::Probe)
    }

    /// The most queued inputs handled before one frame.
    pub fn input_batch(&self) -> usize {
        usize::try_from(self.config.input_batch.max(1)).unwrap_or(usize::MAX)
    }

    /// How long the loop waits for input: short while a terminal streams or a key's answers
    /// are due, else the tick. At least 1 ms, so a zero in the config cannot spin the loop.
    pub fn wait(&self, streaming: bool) -> Duration {
        let answers = self
            .answers_until
            .is_some_and(|until| Instant::now() < until);
        Duration::from_millis(
            if streaming || answers {
                self.config.answer_ms
            } else {
                self.config.tick_ms
            }
            .max(1),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(ms: u64) -> RefreshConfig {
        RefreshConfig {
            selection_ms: ms,
            chats_ms: ms,
            workspace_ms: 60_000,
            ..RefreshConfig::default()
        }
    }

    #[test]
    fn a_read_is_due_once_per_interval_and_at_once_when_asked() {
        let mut refresh = Refresh::new(config(40));
        assert!(
            !refresh.pass().has(Read::Selection),
            "not before its interval"
        );
        refresh.soon(Read::Selection);
        let due = refresh.pass();
        assert!(due.has(Read::Selection) && !due.has(Read::Chats), "{due:?}");
        assert!(
            !refresh.pass().has(Read::Selection),
            "asked once, read once"
        );
        std::thread::sleep(Duration::from_millis(45));
        let due = refresh.pass();
        assert!(due.has(Read::Chats), "the interval passed: {due:?}");
        assert!(!refresh.pass().has(Read::Chats), "its clock started again");
    }

    #[test]
    fn input_waits_short_for_its_answers_and_holds_the_probe() {
        let mut refresh = Refresh::new(RefreshConfig {
            probe_ms: 30,
            answer_window_ms: 200,
            ..RefreshConfig::default()
        });
        assert_eq!(refresh.wait(false), Duration::from_millis(100));
        assert_eq!(refresh.wait(true), Duration::from_millis(4));
        refresh.configure(RefreshConfig {
            tick_ms: 0,
            answer_ms: 0,
            ..refresh.config
        });
        assert_eq!(
            refresh.wait(false),
            Duration::from_millis(1),
            "a zero tick spins"
        );
        assert_eq!(
            refresh.wait(true),
            Duration::from_millis(1),
            "a zero answer spins"
        );
        refresh.configure(RefreshConfig {
            probe_ms: 30,
            answer_window_ms: 200,
            ..RefreshConfig::default()
        });
        std::thread::sleep(Duration::from_millis(35));
        refresh.pass();
        assert!(refresh.probe_due());
        refresh.input();
        assert_eq!(refresh.wait(false), Duration::from_millis(4));
        refresh.soon(Read::Probe);
        refresh.pass();
        assert!(!refresh.probe_due(), "input just came");
    }
}
