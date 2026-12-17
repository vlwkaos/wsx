// The mark of a thread in the Threads list, apart from the screen (imports nothing, so a unit test
// loads it): the icon and tone before the title and the short word under it, one for each state
// the list shows. A thread says wsx-core `ThreadState` (`thread_state`). The tones are the ones
// of the sessions' rows: the owner's turn amber, working the working tone, the rest muted (a done
// talk too: nothing waits in it). The
// TUI draws the same marks apart (`thread_mark`, crates/wsx/src/ui/task_chat.rs): two renderers.
const YOUR_TURN = { icon: "dot", tone: "attention", word: "Your turn" };

export const THREAD_MARKS = {
  your_turn: YOUR_TURN,
  lead_working: { icon: "working", tone: "working", word: "Working" },
  held: { icon: "routines", tone: null, word: "Waiting" },
  done: { icon: "pass", tone: null, word: "Done" },
};

// A thread with no state (a pointer) has said its last: done.
export const threadMark = (row) => THREAD_MARKS[row.thread_state] ?? THREAD_MARKS.done;
