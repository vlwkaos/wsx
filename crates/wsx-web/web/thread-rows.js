// Which rows a thread page holds. A task of a thread (a chip of its root, `row.tasks`) is in that
// thread: its root row `task-<n>` and what is written in its own thread `task-<n>` are rows of the
// topic's page, so a task's conversation is read inside the topic it belongs to.

// The root of the thread a key names: the key of a root, of a row in it, of a task of it, or of a row
// in a task's own thread (which is in the task's thread, whose task is in the root's).
export function rootKey(rows, key) {
  const above = rows.find((row) => row.key === key)?.thread;
  if (above) return rootKey(rows, above);
  return rows.find((row) => row.tasks?.some((task) => `task-${task.id}` === key))?.key ?? key;
}

// The rows of the thread `key` names: its root, then its rows in time order.
export function rowsOf(rows, key) {
  const root = rootKey(rows, key);
  const topic = new Set(rows.find((row) => row.key === root)?.tasks?.map((task) => `task-${task.id}`));
  return rows.filter((row) => row.key === root || row.thread === root || topic.has(row.key) || topic.has(row.thread))
    .sort((left, right) => Number(left.key !== root) - Number(right.key !== root) || left.at - right.at);
}
