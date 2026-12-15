// Page shell: pairing gate, event stream, routes, and the two layouts.
// Phone: top-level screens share a bottom tab bar; a session owns the full height.
// Wide (900 px and more): a left rail with the home list (the inbox or the projects without
// task_view), the rest beside it.
import { ApiError, api, openEvents, pageId, QUIET_MS, messageOf } from "./api.js";
import { html, Icon, render, useEffect, useLayoutEffect, useRef } from "./lib.js";
import { forgetSnapshot, goLive, restoreSnapshot, askPlace, can, chatHash, events, openNotified, leaveFor, noteBuild, parseRoute, replaceRoute, restorePlace, shownTabs, shows, sheetSuffix, state, tabs, trace, trackHistory, update, useRoute, useStore } from "./store.js";
import { placesOf } from "./places.js";
import { Home } from "./home.js";
import { applyBar, applyScheme, applyTabs, Notices, toast, useWide } from "./ui.js";
import { Pair, takePairCode } from "./pair.js";
import { Inbox } from "./inbox.js";
import { Project, Projects, ProjectSessions } from "./projects.js";
import { loadTasks, noteDecisions } from "./task-api.js";
import { Manager } from "./tasks.js";
import { Session } from "./session.js";
import { Files } from "./files.js";
import { MachineScreen, PanelsScreen } from "./panels.js";
import { Settings } from "./settings.js";
import { viewImageLinks } from "./viewer.js";
import { listen } from "./interact.js";


// ^ A form's field takes the caret after its value, nothing selected, also when Tab brings it (the
// browser selects all then). A click or a tap keeps the place it points at.
document.addEventListener("focusin", ({ target }) => {
  if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) if (target.matches(".field :is(input[type=text], textarea)")) target.setSelectionRange(target.value.length, target.value.length);
});

// ^ iOS Safari and an installed PWA keep the layout viewport when the keyboard opens:
// only the visual viewport shrinks, and it can move down the page. While a field takes
// typing, the page is pinned to the visual viewport, so a composer or key row sits on the
// keyboard's top edge. Otherwise the page is the full screen (100dvh): iOS does not always
// tell the page that the keyboard closed (a route change, a return from the background, a
// page from the back-forward cache), and a pinned page then kept half the screen empty.
const SHORT_HEIGHT = 560;
const TYPING = "textarea, select, [contenteditable=''], [contenteditable=true], input:not([type]), "
  + "input[type=text], input[type=search], input[type=email], input[type=url], input[type=tel], input[type=password], input[type=number]";
function followViewport() {
  const viewport = window.visualViewport;
  if (!viewport) return;
  const changed = () => {
    const style = document.documentElement.style;
    const typing = !!document.activeElement?.matches(TYPING);
    if (typing) {
      style.setProperty("--viewport-height", `${viewport.height}px`);
      style.setProperty("--viewport-top", `${viewport.offsetTop}px`);
    } else {
      style.removeProperty("--viewport-height");
      style.removeProperty("--viewport-top");
    }
    // The keyboard covers the bottom safe area, so its inset must not stay as a gap.
    const keyboard = typing && viewport.scale <= 1.01 && document.documentElement.clientHeight - viewport.height > 120;
    document.body.toggleAttribute("data-keyboard", keyboard);
    // Little visible height, with the keyboard up or on a short screen: the `/` list keeps
    // to fewer rows so the conversation stays in view (docs/web-client-chat.md "Commands").
    document.body.toggleAttribute("data-short", viewport.height < SHORT_HEIGHT);
  };
  // The focus has moved only after focusout, and the keyboard closes over about 300 ms.
  const settle = () => { setTimeout(changed, 0); setTimeout(changed, 400); };
  viewport.addEventListener("resize", changed);
  viewport.addEventListener("scroll", changed);
  window.addEventListener("resize", changed);
  window.addEventListener("pageshow", changed);
  document.addEventListener("visibilitychange", changed);
  document.addEventListener("focusin", changed);
  document.addEventListener("focusout", settle);
  changed();
}

// ^ With task_view home lists the projects, one row each, and Sessions (the inbox, shells
// too) stays one tap away beside it, so work that no task owns is never hidden. A project's
// worktrees are in its chat's ⋯ menu (docs/web-client.md "Screens").
// The bar is a floating pill of equal-width tabs, an icon over its label, the current one on a
// highlight; the count is on the icon (`data-count`, drawn by app.css, so the name stays the label).
// The wide rail lists every tab: it switches the list beside it.
// ^ --tabbar-space is the bar's measured height (its safe area included) while the bar is shown;
// it is removed with the bar, so a screen without the bar pads nothing (app.css ".tabbar").
const Tabs = ({ current, rail }) => {
  const bar = useRef(null);
  // ^ A layout effect: App's restorePlace runs after it in the same commit, so a returning list is
  // restored with its final bottom padding (an effect would set the space a frame later).
  useLayoutEffect(() => {
    const node = bar.current;
    if (!node) return;
    const root = document.documentElement.style;
    const measure = () => root.setProperty("--tabbar-space", `${node.offsetHeight}px`);
    const observer = new ResizeObserver(measure);
    observer.observe(node, { box: "border-box" }); // ^ padding (the safe area) is outside the default content box
    measure();
    return () => { observer.disconnect(); root.removeProperty("--tabbar-space"); };
  }, [rail]);
  return rail ? html`
  <nav class="rail-tabs segmented segmented-fill" aria-label="Screens">
    ${tabs().map(([name, href, label]) => html`
      <a class="button button-quiet button-sm" href=${href} aria-current=${current === name ? "page" : null} onClick=${(event) => replaceRoute(event, href)}>${label}</a>`)}
  </nav>` : html`
  <nav class="tabbar" aria-label="Screens" ref=${bar}>
    <div class="tabbar-pill">
      ${shownTabs().map(([name, href, label, icon, count]) => html`
        <a key=${name} href=${href} aria-current=${current === name ? "page" : null} onClick=${(event) => replaceRoute(event, href)}
          aria-label=${count ? `${label}, ${count} ${count === 1 ? "needs" : "need"} you` : null}>
          <span class="tab-icon" data-count=${count ? (count > 99 ? "99+" : count) : null}><${Icon} name=${icon} /></span>
          <span class="tab-label">${label}</span>
        </a>`)}
    </div>
  </nav>`;
};

function Screen({ route }) {
  if (route.screen === "session") return html`<${Session} key=${route.id} id=${route.id} tab=${route.tab} />`;
  if (route.screen === "files") return html`<${Files} key=${`${route.id}:${route.file ?? ""}`} project=${route.id} file=${route.file} />`;
  if (route.screen === "project" && !can("task_view")) return route.sheet === "panels" ? html`<${PanelsScreen} key=${route.id} project=${route.id} />` : html`<${Project} key=${route.id} id=${route.id} />`;
  // ^ One Manager is the chat window: a project's chat or another one, whatever
  // sheet is over it, so opening a sheet keeps the composer and its draft
  // (docs/web-client-tasks.md "Routes"). The project's own route and its sheets are the main chat's.
  if ((route.screen === "project" || route.screen === "chat") && can("task_view") && route.id != null) {
    return html`<${Manager} key=${`${route.id}/${route.room ?? ""}`} project=${route.id} chat=${route.room} sheet=${route.sheet} task=${route.task} item=${route.item} tray=${route.tray} />`;
  }
  if (route.screen === "sessions") return html`<${ProjectSessions} key=${route.id} id=${route.id} />`;
  if (route.screen === "settings") return html`<${Settings} sub=${route.sub} add=${route.add} />`;
  if (route.screen === "projects") return html`<${Projects} />`;
  if (route.screen === "machine") return html`<${MachineScreen} />`;
  if (route.screen === "inbox" || !can("task_view")) return html`<${Inbox} />`;
  return html`<${Home} />`;
}

function App() {
  useStore();
  const route = useRoute();
  const wide = useWide();
  const lastList = useRef("home");
  // ^ An old bookmark, #/p/<id>/c/<chat> or the project's #/p/<id>, is replaced by its chat's own route.
  useEffect(() => {
    // ^ The hash now, not the one drawn: a Back between the render and this effect left that entry,
    // and its replacement would put the deep link's sheet back over the chat beneath.
    const now = parseRoute(location.hash);
    const tasks = now.screen === "project" && can("task_view") && now.id != null ? state.tasks[now.id] : null;
    // ^ A project with no main chat (the owner set none) has no screen of its own: Home lists its chats.
    const to = now.old ? chatHash(now.chat) : tasks ? (tasks.main_chat ? chatHash(tasks.main_chat) + sheetSuffix(now) : "#/") : null;
    if (to) leaveFor(to);
  });
  // ^ A link to #/machine keeps the bar on a device without the tab (no right to read panels), so the way out stays.
  const top = tabs().some(([name]) => name === route.screen) || route.screen === "machine" || (route.screen === "inbox" && !can("task_view"));
  useEffect(() => {
    const titles = { home: can("task_view") ? "Home" : "Inbox", inbox: can("task_view") ? "Sessions" : "Inbox",
      projects: "Projects", machine: "Machine", settings: "Settings", files: "Files" };
    const session = route.screen === "session" && state.sessions.find((candidate) => candidate.id === route.id);
    const project = ["project", "sessions", "chat"].includes(route.screen) && state.projects.find((candidate) => candidate.id === route.id);
    document.title = `${session ? session.label : project ? project.name : titles[route.screen] ?? "Session"} - ${state.site?.name}`;
  });
  useLayoutEffect(restorePlace);
  if (!wide) {
    return html`
      <div class="app">
        <${Notices} />
        <main class="screen" id="main"><${Screen} route=${route} /></main>
        ${top && html`<${Tabs} current=${route.screen} />`}
      </div>`;
  }
  // The rail keeps the list the main area was reached from. With task_view a session or the
  // files keep the list they were opened from, and a project's chat has home.
  let list;
  if (!can("task_view")) list = ["projects", "project", "files", "sessions", "chat"].includes(route.screen) ? "projects" : "inbox";
  else if (["home", "project", "chat", "projects", "sessions"].includes(route.screen)) list = "home";
  else if (route.screen === "inbox") list = "inbox";
  else list = lastList.current;
  lastList.current = list;
  const railList = { home: html`<${Home} rail />`, projects: html`<${Projects} rail />`, inbox: html`<${Inbox} rail />` }[list];
  const listScreen = route.screen === "home" || route.screen === "projects" || route.screen === "inbox";
  const railTab = can("task_view") || list !== "inbox" ? list : "home";
  return html`
    <div class="app" data-wide>
      <aside class="rail">
        <div class="rail-head"><span class="rail-name">${state.site?.name}</span><${Tabs} current=${top ? route.screen : railTab} rail /></div>
        <div class="rail-body">${railList}</div>
      </aside>
      <div class="stage">
        <${Notices} />
        <main class="screen" id="main">
          ${listScreen
            ? html`<p class="placeholder">${(!can("task_view") || list === "inbox") && (shows("chat") || shows("terminal")) ? "Choose a session." : "Choose a project."}</p>`
            : html`<${Screen} route=${route} />`}
        </main>
      </div>
    </div>`;
}

// What this page shows while it is visible, a chat or one thread, so the server pushes nothing
// of that place to this device. Sent when it changes and when the stream reopens.
// ^ Only while the stream is up: the server knows a page by its open stream, and `up` sends it.
let shown, streamUp = false;
function tellPresence(force) {
  if (!streamUp || !can("task_view") || !can("push")) return;
  const route = parseRoute(location.hash);
  const places = document.visibilityState === "visible" ? placesOf(route) : [];
  if (places.join() === shown && !force) return;
  shown = places.join();
  api("api/presence", { method: "POST", json: { page: pageId, places } }).catch(() => { shown = undefined; });
}

// A failed upgrade of the running wsxd: said once per reason, and it stays until dismissed.
// Sessions keep running on the old daemon (docs/web-client.md "Notices").
let upgradeSaid = null;
function noteUpgrade(reason) {
  if (!reason || reason === upgradeSaid) return;
  upgradeSaid = reason;
  toast(`wsxd upgrade failed: ${reason}; sessions keep running`, { failure: true });
}

// ^ WebKit can leave a page's looping CSS animations standing still after an iOS swipe back or a
// return from the background or the back-forward cache. The working pulses and the typing dots
// start again after every route change and every return (docs/web-client.md "Motion").
function restartLoops() {
  for (const animation of document.getAnimations()) {
    if (animation.effect?.getTiming().iterations !== Infinity) continue;
    animation.cancel();
    animation.play();
  }
}

// A stream event to the page's own listeners.
const relay = (name, detail = {}) => events.dispatchEvent(new CustomEvent(name, { detail }));

// The open chats, sheets and task overviews read again, after events may have been missed.
// An event without a session or a project is for every one.
function reread() {
  relay("history");
  if (!can("task_view")) return;
  loadTasks();
  for (const name of ["manager", "task"]) relay(name);
}

// ^ index.html's "Loading…" placeholder is not Preact's: a first render adopts an
// existing child only of the same element type, and the app's root is a div, so the
// placeholder would stay beside the app and take half of the screen.
let mounted = false;
function mount() {
  if (mounted) return;
  mounted = true;
  const root = document.getElementById("app");
  if (!root) throw new Error("the page has no #app");
  root.replaceChildren();
  render(html`<${App} />`, root);
}

function start(session) {
  /** @type {number | null} */
  let offline = null;
  update({ site: session.site, device: session.device, build: session.build });
  goLive();
  noteBuild(session.build?.id);
  noteUpgrade(session.upgrade_failed);
  const resume = openEvents({
    ...Object.fromEntries(["history", "exchange", "task", "manager"].map((name) => [name, (data) => relay(name, data)])),
    workspace: (data) => {
      update({ projects: data.projects, sessions: data.sessions, loaded: true, daemon: true });
      noteBuild(data.build);
    },
    daemon: (data) => {
      update(data.available ? { daemon: true } : { daemon: false, sessions: [], projects: [], loaded: true });
      noteUpgrade(data.upgrade_failed);
    },
    resync: reread,
    tasks: (data) => {
      noteDecisions(data);
      update({ tasks: { ...state.tasks, [data.project]: data } });
    },
    revoked: () => { forgetSnapshot(); location.reload(); },
    // ^ docs/web-client.md "Notices": a deploy restarts the server in about 3 s; the page says
    // "Connection lost" only when the stream stays away longer.
    down: () => {
      streamUp = false;
      offline ??= setTimeout(() => update({ online: false }), QUIET_MS);
    },
    // Everything is read again once the stream is open, so no change falls between the read
    // and the stream; a reconnected or resumed stream may have missed changes.
    up: () => {
      streamUp = true;
      clearTimeout(offline ?? undefined);
      offline = null;
      update({ online: true });
      reread();
      tellPresence(true);
    },
  });
  // ^ iOS suspends a PWA in the background, and a stream that was down drops its events.
  const back = () => {
    if (document.visibilityState !== "visible") return;
    streamUp = false;
    resume();
    restartLoops();
  };
  // ^ The first load's pageshow is not a return: the stream's first `up` reads everything.
  addEventListener("pageshow", (event) => { if (event.persisted) back(); });
  // ^ A swipe back and the top bar's Back both go through history: one popstate, one hashchange.
  addEventListener("hashchange", restartLoops);
  addEventListener("online", back);
  document.addEventListener("visibilitychange", back);
  addEventListener("hashchange", () => tellPresence(false));
  document.addEventListener("visibilitychange", () => tellPresence(false));
  mount();
  if ("serviceWorker" in navigator) {
    navigator.serviceWorker.register("sw.js", { scope: "./" }).catch(() => {});
    // ^ A tap on a notification keeps its place in the worker (sw.js `notificationclick`); the page
    // asks for it as it starts and returns, and when the worker says a tap happened.
    navigator.serviceWorker.addEventListener("message", (event) => {
      if (event.data?.taken) openNotified(event.data);
      else {
        trace("tapped", {});
        askPlace();
      }
    });
    trace("boot", { href: location.href });
    askPlace();
    document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") askPlace(); });
    addEventListener("focus", askPlace);
  }
}

async function boot() {
  const root = document.getElementById("app");
  if (!root) throw new Error("the page has no #app");
  // ^ Home from the last lists this device kept, before the server answers (docs/web-client.md "First
  // paint"); a pairing link means this device is not paired, so it has none to show.
  if (!linked && restoreSnapshot()) mount();
  // Only the session request decides between the app, pairing and the error page: a
  // fault inside the started app must not draw a second screen beside it.
  let session;
  try {
    session = await api("api/session");
  } catch (error) {
    if (mounted) { render(null, root); mounted = false; }
    if (error instanceof ApiError && error.status === 401) {
      forgetSnapshot();
      render(html`<${Pair} linked=${linked} onPaired=${() => { render(null, root); boot(); }} />`, root);
    } else {
      render(html`
        <main class="screen pair" id="main">
          <p class="error" role="alert">${messageOf(error)}</p>
          <button class="button" type="button" onClick=${() => location.reload()}>Try again</button>
        </main>`, root);
    }
    return;
  }
  start(session);
}

applyScheme();
applyBar();
applyTabs();
followViewport();
listen();
// ^ Before trackHistory and the first route: a pairing link's fragment is no route.
const linked = takePairCode();
trackHistory();
viewImageLinks();
boot();
