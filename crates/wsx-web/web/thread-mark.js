// The mark of a thread in the Threads list, apart from the screen (imports nothing, so a unit test
// loads it): the icon and tone before the title and the short word under it, one for each state
// the list shows. A thread says wsx-core `ThreadState` (`thread_state`); a task's thread says the
// task's word (`word`, `needs::Word`). The tones are the ones of the sessions' rows: the owner's
// turn amber, working the working tone, done and live accent, stopped red, the rest muted. The
// TUI draws the same marks apart (`thread_mark`, crates/wsx/src/ui/task_chat.rs): two renderers.
const YOUR_TURN = { icon: "dot", tone: "attention", word: "Your turn" };
const WORKING = { icon: "working", tone: "working" };
const DONE = { icon: "pass", tone: "accent" };

export const THREAD_MARKS = {
  your_turn: YOUR_TURN,
  lead_working: { ...WORKING, word: "Working" },
  held: { icon: "routines", tone: null, word: "Waiting" },
  done: { ...DONE, word: "Done" },
};
export const TASK_MARKS = {
  your_turn: YOUR_TURN,
  in_progress: { ...WORKING, word: "In progress" },
  stopped: { icon: "stop", tone: "danger", word: "Stopped" },
  live: { ...DONE, word: "Live" },
  closed: { icon: "fail", tone: null, word: "Closed" },
};

// A thread with no state (a pointer) has said its last: done.
export const threadMark = (row) => (row.word ? TASK_MARKS[row.word] : THREAD_MARKS[row.thread_state]) ?? THREAD_MARKS.done;
