// Which rows a thread page holds. A task is data of its topic thread: its card (the row `task-<n>`,
// whose `thread` is the topic) is a row of the topic's page like any other, so a task's
// conversation is read inside the topic it belongs to.

// The root of the thread a key names: the key of a root, of a row in it (a task's card too), or of
// a task of it that has no row in the window (its chip on the root, `row.tasks`).
export function rootKey(rows, key) {
  const above = rows.find((row) => row.key === key)?.thread;
  if (above) return rootKey(rows, above);
  return rows.find((row) => row.tasks?.some((task) => `task-${task.id}` === key))?.key ?? key;
}

// The rows of the thread `key` names: its root, then its rows in time order.
export function rowsOf(rows, key) {
  const root = rootKey(rows, key);
  return rows.filter((row) => row.key === root || row.thread === root)
    .sort((left, right) => Number(left.key !== root) - Number(right.key !== root) || left.at - right.at);
}
