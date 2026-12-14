// The words of a Home row's second line, apart from the screen: the same for every chat.
// Imports nothing, so a unit test loads it without the screens; `words` brings the two
// phrasings (`needTone` of task-words.js, `notApplied` of copy.js).
// The row's one status line, the same for every chat: the unread message, else the most urgent
// need, else the changes not applied, else the goal, else the last reply, else whether the chat
// has any task. Agent sessions are not the chat's news: their states show in the Sessions list.
export function statusLine({ chat, news }, words) {
  if (news) return { text: news.text.split("\n")[0], thread: news.thread };
  if (chat.first) return { text: chat.first.line, tone: words.needTone(chat.first) };
  // ^ A private chat's changes wait for Apply or Drop.
  if (chat.unapplied) return { text: words.notApplied(chat.unapplied) };
  if (chat.goal) return { text: chat.goal };
  if (chat.last_reply) return { text: chat.last_reply, thread: chat.last_thread };
  return { text: chat.counts?.open ? "Nothing needs you" : "No tasks yet" };
}
