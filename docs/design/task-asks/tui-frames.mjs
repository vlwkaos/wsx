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

// The landed task's report (README "Summary report"): the stored results of #589 and #600.
const bullet = (text, cols, mark = "•") => wrap(text, cols, "    ").map((line, index) => index === 0 ? `  ${mark} ${line.trimStart()}` : line);
const REPORTS = {
  589: {
    title: "Design: threads from the owner's ping-pong problem", state: "{ok|Landed}  01:38", facts: "a7969e13 · 10 commits · 59 files · +1258 −470",
    live: "Live since 08:18 · deploy 28738643, after 3 failed deploys", talk: 3,
    changed: ["A reply or an ask opens a thread; a task shows as one row.", "A thread opens beside the chat on a wide page and over it on a phone, with its own box.",
      "An open question shows last in the chat; For you, the tray and pushes open its thread.", "The TUI does the same: a row's bar opens the thread and Esc goes back."],
    proof: [["TUI: a reload keeps scroll and link, opening a thread resets them", "cargo nextest run -p wsx a_roots_bar_opens: 1 passed"], ["Web chat journey after the routine and ask handler split", "python3 -B scripts/test-web-client.py --part chat: exit 0"]], proofMore: 2,
    left: ["Not covered by a test: tapping a routine in the tray to move the chat to its run.", "A `message <id>` mention is not drawn as a thread chip, the TUI has no To check thread, and there is no TUI capture."], leftMore: 0,
  },
  600: {
    title: "Fix two load-timing test flakes", state: "{ok|Landed}  07:35", facts: "28738643 · 2 commits · 4 files · +136 −23", live: "Live since 08:18 · deploy 28738643", talk: 2,
    changed: ["Two test flakes fixed at their cause; the third has none found yet.", "A cleanup pass no longer removes the copy of a task that is being created (the \"cannot start claude\" error).",
      "The cold-start scenario no longer races the keep-warm timer.", "The next failure of the 30 s detached-run timeout prints what is needed to trace it."],
    proof: [["The task scenario on 28738643", "python3 -B scripts/scenario.py task: exit 0"]], proofMore: 0,
    left: ["The 30 s detached-run timeout in task_deploy_records.rs: cause unknown.", "The new-inode first-start delay on macOS (about 1.2 to 13.7 s) is an unproven hazard."], leftMore: 2,
  },
};
function report(id) {
  return (cols) => {
    const r = REPORTS[id];
    return [
      `{blue|wsx} › {blue|#${id}} · {ok|landed}`,
      ...wrap(r.title, cols, "").map((line) => `{blue|${line}}`),
      "",
      `{ok|●} ${r.state}`,
      `  {dim|${r.facts}}`,
      `  {ok|✓ ${r.live}}`,
      "",
      "{blue|What changed}",
      ...r.changed.flatMap((line) => bullet(line, cols)),
      "",
      "{blue|Proof}",
      `  {ok|✓} 4 checks passed {dim|· fmt, build, clippy, tests}`,
      ...r.proof.flatMap(([check]) => bullet(check, cols, "{ok|✓}")),
      ...(r.proofMore ? [`  {dim|${r.proofMore} more proofs}`] : []),
      "",
      `{blue|Left open} {dim|· ${r.left.length + r.leftMore}}`,
      ...r.left.flatMap((line) => bullet(line, cols)),
      ...(r.leftMore ? [`  {dim|${r.leftMore} more}`] : []),
      "",
      `{dim|▸ Messages · ${r.talk}    ▸ History}`,
      bar("TASK (m)essages (h)istory (j/k)scroll (o)pen proof Esc: back", cols),
    ];
  };
}

// A running task (README "Running task"): #600 at 07:16, its worker in its own check-run.
function running(cols) {
  return [
    "{blue|wsx} › {blue|#600} · {lead|working}",
    ...wrap("Fix two load-timing test flakes", cols, "").map((line) => `{blue|${line}}`),
    "",
    "{lead|●} {lead|Working on build (2 of 3)}  {dim|5 s ago}",
    "  {ok|✓ plan}  {blue|▸ build}  {dim|review}",
    "  {dim|running wsx task check-run 1 2 3 4 2>&1 | tail -6}",
    "",
    "{blue|Waiting on}",
    ...wrap("Its own check run: checks 1-4, then the task scenario. Its result comes after.", cols),
    "",
    "{blue|Will deliver}",
    ...["Stop the cold-start scenario racing the keep-warm timer.", "Find why a task being created loses its copy (the \"cannot start claude\" error).", "Name the cause of the 30 s detached-run timeout, or make its next failure name it."].flatMap((line) => bullet(line, cols)),
    "",
    "{blue|Checks so far}",
    "  {ok|✓} 5 of 6 check runs passed {dim|· the 06:56 run failed; it passed at 07:06}",
    "",
    "{dim|▸ Messages · 2    ▸ History}",
    bar("TASK (m)essages (h)istory (j/k)scroll Esc: back", cols),
  ];
}

function landed(cols) {
  const row = (id, title, line, age) => [fit(`{dim|○} ${title} #${id}`, `{dim|Live  ${age}}`, cols), fit(`    {dim|${line}}`, "", cols)];
  return [
    "{blue|wsx} · opus high", "{dim|Lead of wsx}", "",
    "{you|You}  {dim|08:20}", "  What landed since the morning?", "",
    "{lead|wsx}  {dim|08:21}", ...wrap("Both are live. Open a row for its report.", cols), "",
    ...row(589, "Design: threads from the owner's ping-pong problem", REPORTS[589].changed[0], "08:18"),
    ...row(600, "Fix two load-timing test flakes", REPORTS[600].changed[0], "08:18"),
    "", "{dim|> press i to write a message}",
    bar("CHAT (i)message (/)find (r)reply Enter: open the report", cols),
  ];
}

const FRAMES = { chat, thread, look, "for-you": forYou, landed, report: report(589), report600: report(600), running };
export const NAMES = Object.keys(FRAMES);
export const frame = (name, cols) => FRAMES[name](cols);
export { plain };

if (process.argv[1] && import.meta.url.endsWith(process.argv[1].split("/").pop())) {
  for (const name of NAMES) console.log(`--- ${name} 80\n${frame(name, 80).map(plain).join("\n")}`);
}
