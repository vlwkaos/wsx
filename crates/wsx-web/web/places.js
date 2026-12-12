// The links a push names the open place with (the server builds the same, tasks.rs): the chat
// by its name, a main chat also by its project; with a thread open, the thread.
/** @param {import("./store.js").Route} route */
export function placesOf({ screen, chat, id, room, sheet, item }) {
  if (screen !== "chat") return [];
  const at = [`#/c/${chat}`, !room && id != null && `#/p/${id}`].filter(Boolean);
  return sheet === "thread" ? at.map((place) => `${place}/thread/${item}`) : at;
}
