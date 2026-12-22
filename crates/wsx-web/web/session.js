// A session owns the full height: one top row (back, label with its state in words,
// Chat | Terminal), then the chat or the terminal.
import { html, Loading, tokensShort, useEffect, useRef, useState } from "./lib.js";
import { can, isAgent, listedSessions, loadPush, markSeen, replaceRoute, sessionLink, setMuted, shows, stateOf, useStore } from "./store.js";
import { Back, MoreMenu, toast } from "./ui.js";
import { Chat } from "./chat.js";
import { FindButton } from "./find.js";
import { terminalView } from "./terminal.js";

// The existing imperative terminal, mounted into this screen. Its size toggle goes
// into the top row.
function Terminal({ session, tools }) {
  const mount = useRef();
  useEffect(() => terminalView(mount.current, session, tools.current).close, [session]);
  return html`<div class="terminal-mount" ref=${mount}></div>`;
}

// The top row's ⋯ while this device gets notifications: mute or unmute this session
// (docs/web-client.md "Notifications").
function SessionMore({ session }) {
  const store = useStore();
  useEffect(() => { loadPush().catch(() => {}); }, []);
  const choices = store.push?.choices;
  if (!choices?.agents) return null;
  const muted = store.push?.muted.includes(session.id) ?? false;
  const change = () => setMuted(session.id, !muted).then(
    () => toast(muted ? `Notifications about ${session.label} are back on.` : `No more notifications about ${session.label} on this device.`),
    (failure) => toast(failure.message, { failure: true }),
  );
  return html`
    <${MoreMenu}>
      <button role="menuitem" type="button" onClick=${change}>${muted ? "Unmute notifications" : "Mute notifications"}</button>
    </${MoreMenu}>`;
}

// "84k/200k": a context's tokens over its model's window, in the header's few characters.
const contextWords = (tokens, window) => `${tokensShort(tokens)}${window ? `/${tokensShort(window)}` : ""}`;

export function Session({ id, tab }) {
  const store = useStore();
  const tools = useRef();
  // Kept while the terminal is shown: only the chat reads the saved conversation.
  /** @type {State<{ model: string | null, tokens: number | null, window: number | null } | null>} */
  const [model, setModel] = useState(null);
  const [finding, setFinding] = useState(false);
  const session = store.sessions.find((candidate) => candidate.id === id);
  // A shell has no chat; it becomes one when an agent starts in it, and keeps it after the
  // agent exits while the server remembers the conversation.
  const tabs = [session && (isAgent(session) || session.conversation) && shows("chat") && "chat", shows("terminal") && can("terminal_view") && "terminal"].filter(Boolean);
  const active = tabs.includes(tab) ? tab : tabs[0];
  useEffect(() => { if (session && active === "chat") markSeen(session); });
  if (!session) {
    return html`
      <div class="page">
        <header class="bar"><${Back} fallback="#/" /></header>
        ${store.daemon && !store.loaded ? html`<${Loading} />` : html`<p class="empty">${!store.daemon ? "wsx is not running on the host." : "This session is closed."}</p>`}
      </div>`;
  }
  const status = stateOf(session);
  return html`
    <div class="page session">
      <header class="bar">
        <${Back} fallback="#/" />
        <div class="bar-title">
          <span class="bar-name"><span class="bar-label">${session.label}</span></span>
          <span class="bar-line">
            ${status.key === "working"
              ? html`<span class="bar-state" data-tone=${status.tone} title=${status.word}><span class="visually-hidden">${status.word}</span><span class="typing-dots" aria-hidden="true"><span class="typing-dot"></span><span class="typing-dot"></span><span class="typing-dot"></span></span></span>`
              : html`<span class="bar-state" data-tone=${status.tone}>${status.word}</span>`}
            ${session.agent?.provider && html`<span class="bar-model" title="Harness">${session.agent.provider}</span>`}
            ${model?.model && html`<span class="bar-model" title="Model">${model.model}</span>`}
            ${model?.tokens && html`<span class="bar-model" title=${`Context: ${model.tokens.toLocaleString()} tokens${model.window ? ` of ${model.window.toLocaleString()}` : ""}`}>${contextWords(model.tokens, model.window)}</span>`}
          </span>
        </div>
        ${active === "chat" && html`<${FindButton} open=${finding} onClick=${() => setFinding(!finding)} />`}
        <div class="bar-tools" ref=${tools}></div>
        ${tabs.length > 1 && html`
          <nav class="switch" aria-label="View">
            ${tabs.map((name) => html`
              <a key=${name} href=${sessionLink(session, name)} aria-current=${active === name ? "page" : null}
                onClick=${(event) => replaceRoute(event, sessionLink(session, name))}>
                ${name === "chat" ? "Chat" : "Terminal"}</a>`)}
          </nav>`}
        ${can("push") && isAgent(session) && listedSessions([session]).length > 0 && html`<${SessionMore} session=${session} />`}
      </header>
      ${active === "terminal" ? html`<${Terminal} key="terminal" session=${id} tools=${tools} />`
        : active === "chat" ? html`<${Chat} key="chat" session=${session} onModel=${setModel} finding=${finding} onFindClose=${() => setFinding(false)} />`
        : html`<p class="empty">This session is a shell, and this site does not show terminals.</p>`}
    </div>`;
}
