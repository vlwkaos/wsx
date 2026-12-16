// The words of a Home row's second line, apart from the screen: the same for every chat.
// Imports nothing, so a unit test loads it without the screens; `words` brings the two
// phrasings (`needTone` of task-words.js, `notApplied` of copy.js).
// The row's one status line, the same for every chat: the unread message, else the most urgent
// need, else the changes not applied, else the goal, else the newest message (`chat.message`), else whether the chat
// has any task. Agent sessions are not the chat's news: their states show in the Sessions list.
// The line says what the row says; where the row opens is `rowThread`, whatever the line.
export function statusLine({ chat, news }, words) {
  if (news) return { text: news.text.split("\n")[0] };
  if (chat.first) return { text: chat.first.line, tone: words.needTone(chat.first) };
  // ^ A private chat's changes wait for Apply or Drop.
  if (chat.unapplied) return { text: words.notApplied(chat.unapplied) };
  if (chat.goal) return { text: chat.goal };
  if (chat.message) return { text: chat.message.text };
  return { text: chat.counts?.open ? "Nothing needs you" : "No tasks yet" };
}

// The thread a Home row opens, the same for every line: the unread news's, else the one the chat's
// newest message is in (`chat.message`, wsx-core `chats_home::row_message`: the same entry the
// line quotes); none opens the main chat, where that message is.
export const rowThread = ({ chat, news }) => news?.thread ?? chat.message?.thread ?? null;
