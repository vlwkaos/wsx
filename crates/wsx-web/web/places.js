// The links a push names the open place with (the server builds the same: workstream_notify.rs
// for a project's Front, epics and work chats, events.rs for a session): the chat by its name, a
// main chat also by its project; with a thread open, the thread.
/** @param {import("./store.js").Route} route */
export function placesOf({ screen, chat, id, room, sheet, item, workstream, companion }) {
  if (screen === "workstreams") {
    if (workstream != null) return [`#/w/${id}/ws/${workstream}`];
    if (companion != null) return [`#/w/${id}/companion/${companion}`];
    return [`#/w/${id}`];
  }
  if (screen !== "chat") return [];
  const at = [`#/c/${chat}`, !room && id != null && `#/p/${id}`].filter(Boolean);
  return sheet === "thread" ? at.map((place) => `${place}/thread/${item}`) : at;
}
