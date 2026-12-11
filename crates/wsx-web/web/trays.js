// The trays of a project (Tasks, Threads, Routines): their icon, count and
// tone. The composer shows them as pills that open lists (tasks.js `Pills`), Home as icons beside
// a row's name (`TrayIcons`): one definition, so the two agree (docs/web-client-tasks.md
// "Project screen", "Home").
import { html, Icon, plural, useEffect, useState } from "./lib.js";
import { routineCounts, routineWords } from "./routines.js";

// A count of 0 has no pill, except none: Routines shows only while a run needs a look (its count is
// the enabled ones; its tone is the worst last run).
export const TRAYS = [
  // ^ Threads: every open thread, the owner's turn and the lead's (wsx-core `thread::open_count`).
  // The accent only while one is the owner's turn (`turns`), which For you counts.
  // ^ A chat with only quiet threads still has its list (`listed`).
  { key: "threads", icon: "reply", label: "Threads", count: (c) => c.threads, shown: (c) => c.threads > 0 || c.listed > 0, words: (c) => `${c.threads} ${c.threads === 1 ? "thread" : "threads"}${c.turns ? `, ${c.turns} for you` : ""}`, tone: (c) => c.turns ? "attention" : null },
  { key: "routines", icon: "routines", label: "Routines", count: (c) => c.routines.on, shown: (c) => Boolean(c.routines.tone), words: (c) => routineWords(c.routines), tone: (c) => c.routines.tone },
];
export const present = (counts, tray) => tray.shown ? tray.shown(counts) : tray.count(counts) > 0;
export const shownTrays = (counts) => TRAYS.filter((tray) => present(counts, tray));
export const trayWords = (tray, counts) => tray.words(counts);

// The open list's name, or null; one list is open at a time. A list whose count fell to 0 closes.
// A tap on the open pill closes it; a tap on another pill switches to its list. A list a link asks
// for waits until the chat is read (`loaded`): until then it counts nothing.
export function useTray(counts, loaded) {
  const [tray, setTray] = useState(null);
  const open = tray && present(counts, TRAYS.find((each) => each.key === tray)) ? tray : null;
  useEffect(() => { if (loaded && tray && !open) setTray(null); }, [loaded, tray, open]);
  return [open, (key) => setTray(open === key ? null : key), setTray];
}

// The counts of the trays: the server's `counts` of a project's overview or of a chat's row
// (wsx-core `ChatCounts`), and the project's `routines` counts, newer ones when the caller has
// them. A chat's row has no routines.
const NONE = { running: 0, open: 0, turns: 0, needs: 0, check: 0 };
export const trayCounts = (source, routines = source?.routines) => {
  const counts = source?.counts ?? NONE;
  return { ...counts, threads: counts.threads ?? counts.turns, routines: routineCounts(routines) };
};

// The icons beside a Home row's name: no button, the row is the link.
export function TrayIcons({ counts }) {
  const shown = shownTrays(counts);
  if (!shown.length) return null;
  return html`
    <span class="trays">
      ${shown.map((tray) => html`
        <span class="tray" key=${tray.key} data-kind=${tray.key} data-tone=${tray.tone?.(counts) ?? null} role="img" aria-label=${trayWords(tray, counts)}>
          <${Icon} name=${tray.icon} /><span class="tray-count" key=${tray.count(counts)}>${tray.count(counts)}</span>
        </span>`)}
    </span>`;
}

// What Home's For you row says: the threads that wait for the owner in every chat (`api/tasks/for-you`,
// one entry for each chat that has any: its `for_you` rows, wsx-core `needs::rows`). The row's
// words sort them by what the owner does.
const WORD = { question: ["question", "questions"], fix: ["to fix", "to fix"], stopped: ["stopped", "stopped"],
  approval: ["approval", "approvals"], land: ["to land", "to land"], unchanged: ["to close", "to close"], check: ["check", "checks"] };
export function forYouWords(chats) {
  const kinds = new Map();
  let total = 0;
  for (const chat of chats) {
    for (const item of chat.for_you) {
      // ^ A ready task that changed nothing is closed, not landed.
      const [one, many] = WORD[item.kind === "land" && item.close ? "unchanged" : item.kind];
      const at = kinds.get(one) ?? { one, many, count: 0 };
      at.count += 1;
      kinds.set(one, at);
      total += 1;
    }
  }
  const parts = [...kinds.values()].map(({ one, many, count }) => (count === 1 ? `1 ${one}` : `${count} ${many}`));
  return { total, words: `${plural(total, "item")} in ${plural(chats.length, "chat")}${parts.length ? `: ${parts.join(", ")}` : ""}` };
}
