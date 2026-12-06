// The TUI mockups of docs/design/task-asks/README.md as text: `frame(name, cols)` gives the lines,
// `{class|words}` marks a colored run (render.mjs draws them; `--text` prints them plain).
// A picture is a name in the TUI (it has no way to draw one): `o` opens the file in the viewer.
const plain = (text) => text.replace(/\{[a-z]+\|([^}]*)\}/g, "$1");
// `left` and `right` on one line of `cols` cells, the left cut with an ellipsis when it does not fit.
const fit = (left, right, cols) => {
  const room = cols - plain(right).length - 2;
  const words = plain(left);
  if (words.length > room) left = `${words.slice(0, room - 1)}…`;
  return `${left}${" ".repeat(Math.max(1, cols - plain(left).length - plain(right).length))}${right}`;
};
const wrap = (text, cols, pad = "  ") => {
  const lines = [];
  let line = pad;
  for (const word of text.split(" ")) {
    if (line.length + word.length + 1 > cols && line.trim()) { lines.push(line); line = pad; }
    line += (line.trim() ? " " : "") + word;
  }
  return [...lines, line];
};
const bar = (keys, cols) => `{key|${keys.padEnd(cols)}}`;

function chat(cols) {
  const row = (todo, id, title, state, age, mark, kind) => {
    const left = kind === "ask" ? `${mark} {ask|#${id}: ${todo}}` : `${mark} {dim|${title} #${id}}`;
    return fit(left, kind === "ask" ? `{ask|${state}}  {dim|${age}}` : `{dim|${state}  ${age}}`, cols);
  };
  return [
    "{blue|wsx} · opus high",
    "{dim|Lead of wsx}",
    "",
    "{you|You}  {dim|09:40}",
    "  What is left on the settings work?",
    "",
    "{lead|wsx}  {dim|09:41}",
    ...wrap("Two tasks need you, #598 and #601. My pick is in the thread of #598.", cols),
    "",
    row("", 581, "Lead chat: one row per task", "Working · build", "now", "{ok|●}"),
    row("", 579, "Open at the first unread", "Live · all checked", "9m", "{dim|○}"),
    row("look at the settings mockups", 601, "Settings mockups", "asks you", "2h", "{ask|!}", "ask"),
    `{sel|${fit("▸ #598: pick 4 layout choices", "asks you  5m", cols)}}`,
    "",
    "{dim|> press i to write a message}",
    bar("CHAT (i)message (/)find (r)reply (d)ismiss Enter: open", cols),
  ];
}

function thread(cols) {
  const pic = (key, file, words) => `  {dim|▣} {blue|${key}}  ${file.padEnd(14)} ${words}`;
  return [
    "{blue|wsx} › {blue|#598} Settings page layout · {ask|pick one}",
    "",
    "{lead|#598}  {dim|09:30}",
    ...wrap("Four layouts for the settings page. Pick one; the build starts at once.", cols),
    pic("A", "layout-a.png", "One column, groups as tabs"),
    pic("B", "layout-b.png", "One list, group names as headers"),
    pic("C", "layout-c.png", "Cards in a grid"),
    pic("D", "layout-d.png", "Side menu and one pane"),
    "",
    "  {key| 1 A }  {key| 2 B }  {key| 3 C }  {key| 4 D }   {dim|a key sends the option as your reply}",
    "",
    "{lead|wsx}  {dim|09:41}",
    ...wrap("I recommend B: the group names are enough, and it fits a phone.", cols),
    "",
    "{dim|> press i to reply in the thread}",
    bar("THREAD (1-4)pick (o)pen picture (i)reply Esc: back", cols),
  ];
}

function look(cols) {
  return [
    "{blue|wsx} › {blue|#601} Settings mockups · {ask|to check}",
    "",
    "{lead|#601}  {dim|07:55}",
    ...wrap("Look at the two settings mockups, then pass, fail or reply on each.", cols),
    "",
    "  {blue|1} The settings page reads as one list on a phone",
    "    {dim|▣ layout-a.png  layout-b.png}",
    "    {dim|passes if no setting needs a sideways scroll}",
    "  {blue|2} The wide page keeps the groups visible",
    "    {dim|▣ layout-d.png}",
    "    {dim|passes if every group name shows without a tap}",
    "",
    "{dim|> press i to reply in the thread}",
    bar("THREAD (p)ass (f)ail (r)eply (o)pen picture (j/k)item Esc: back", cols),
  ];
}

function forYou(cols) {
  const item = (mark, label, words) => fit(`${mark} {ask|${label}}`, `{dim|${words}}`, cols);
  return [
    "{blue|For you} · 3 tasks",
    "",
    "{dim|wsx › wsx lead}",
    `{sel|${fit("▸ #598: pick 4 layout choices", "5m", cols)}}`,
    item("  ", "#601: look at the settings mockups", "2 to check  2h"),
    item("  ", "#483: approve the release", "release 0.45  1 d"),
    "",
    bar("FOR YOU (j/k)move Enter: open the thread Esc: back", cols),
  ];
}

const FRAMES = { chat, thread, look, "for-you": forYou };
export const NAMES = Object.keys(FRAMES);
export const frame = (name, cols) => FRAMES[name](cols);
export { plain };

if (process.argv[1] && import.meta.url.endsWith(process.argv[1].split("/").pop())) {
  for (const name of NAMES) console.log(`--- ${name} 80\n${frame(name, 80).map(plain).join("\n")}`);
}
