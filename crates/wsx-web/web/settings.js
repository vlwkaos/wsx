// Settings: General (notifications, version, pairing), UI (appearance, header, bottom bar), Models, Usage, Secrets.
// The settings here are kept per device, except the reminder, which is the owner's (their config file).
import { api, messageOf } from "./api.js";
import { html, useEffect, useNow, useState } from "./lib.js";
import { can, forgetSnapshot, loadPush, MAX_TABS, shownTabs, pageBuild, reloadForBuild, replaceRoute, setMuted, state, tabs, update, useStore } from "./store.js";
import { confirmDialog, hasDarkScheme, scheme, setBar, setScheme, setTabHidden } from "./ui.js";
import { Models } from "./models.js";
import { Secrets } from "./secrets.js";
import { Usage } from "./usage.js";

// The switches of this device (docs/web-client.md "Notifications").
/** @type {[import("../web-types/replies").Switch, string, string, string?][]} */
const SWITCHES = [
  ["manager", "A chat needs me", "Asks, answers, reminders", "task_view"],
  ["agents", "An agent needs me", "Input needed or an error"],
];
const SOUNDS = [["sound", "With sound"], ["silent", "Silent"]];
// ^ No source says `silent` mutes a Home Screen app's push on iOS, so it offers no choice there
// (docs/design/notify-settings). An iPad says it is a Mac, with a touch screen.
const onIos = () => /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);

function keyBytes(base64url) {
  const text = atob(base64url.replaceAll("-", "+").replaceAll("_", "/"));
  return Uint8Array.from(text, (character) => character.charCodeAt(0));
}

// Each change saves at once; the permission prompt follows a switch the owner turned on.
// A failed save leaves the switches as stored and keeps its error until the next save.
function Push() {
  const store = useStore();
  /** @type {State<{ text: string, failed?: boolean }>} */
  const [status, setStatus] = useState({ text: "" });
  const [busy, setBusy] = useState(true);
  const supported = "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;
  useEffect(() => {
    if (!supported) {
      setStatus({ text: "This browser cannot receive notifications here. On iPhone, add the site to the Home Screen first.", failed: true });
      return;
    }
    loadPush().then(() => setBusy(false), (failure) => setStatus({ text: messageOf(failure), failed: true }));
  }, []);
  const choices = store.push?.choices ?? { manager: false, agents: false, silent: [] };
  const muted = store.push?.muted ?? [];
  const save = async (next) => {
    setBusy(true);
    try {
      const registration = await navigator.serviceWorker.ready;
      if (!SWITCHES.some(([name]) => next[name])) {
        await (await registration.pushManager.getSubscription())?.unsubscribe();
        update({ push: await api("api/push", { method: "DELETE", json: {} }) });
        setStatus({ text: "Notifications are off for this device." });
      } else {
        const permission = await Notification.requestPermission();
        if (permission === "denied") throw new Error("The browser blocks notifications for this site. Allow them in the browser's site settings, then turn the switch on again.");
        if (permission !== "granted") throw new Error("The browser did not allow notifications for this site.");
        const subscription = (await registration.pushManager.getSubscription())
          ?? (await registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(store.push?.public_key ?? "") }));
        const { endpoint, keys, expirationTime } = subscription.toJSON();
        update({ push: await api("api/push", { method: "POST", json: { subscription: { endpoint, keys, expirationTime }, choices: next } }) });
        setStatus({ text: "Saved." });
      }
    } catch (failure) {
      setStatus({ text: messageOf(failure), failed: true });
    }
    setBusy(false);
  };
  const flip = (name) => save({ ...choices, [name]: !choices[name] });
  const sound = (name, value) => save({ ...choices, silent: value === "silent" ? [...choices.silent, name] : choices.silent.filter((other) => other !== name) });
  const ios = onIos();
  const unmute = async () => {
    setBusy(true);
    try {
      for (const session of muted) await setMuted(session, false);
      setStatus({ text: "Every session is unmuted." });
    } catch (failure) {
      setStatus({ text: messageOf(failure), failed: true });
    }
    setBusy(false);
  };
  return html`
    <section aria-label="Notifications">
      <h2 class="label">Notifications</h2>
      <div class="options">
        ${SWITCHES.filter(([, , , needs]) => !needs || can(needs)).map(([name, label, hint]) => html`
          <div class="notify" key=${name}>
            <label class="option option-row">
              <span class="option-text">${label}<span class="option-hint">${hint}</span></span>
              <input type="checkbox" role="switch" name=${name} checked=${choices[name]}
                disabled=${busy} onChange=${() => flip(name)} />
            </label>
            ${choices[name] && !ios && html`
              <div class="option-sound">
                <span class="option-hint">Sound</span>
                <${Segmented} name=${`sound-${name}`} label=${`Sound of ${label}`} disabled=${busy}
                  value=${choices.silent.includes(name) ? "silent" : "sound"} items=${SOUNDS} onChange=${(value) => sound(name, value)} />
              </div>`}
          </div>`)}
        ${can("task_view") && can("task_act") && html`<${Reminder} />`}
        ${muted.length > 0 && html`
          <div class="option option-row">
            <span class="option-text">${muted.length} ${muted.length === 1 ? "session" : "sessions"} muted</span>
            <button class="button" type="button" disabled=${busy} onClick=${unmute}>Unmute all</button>
          </div>`}
      </div>
      ${status.text && html`
        <p class=${`option-status ${status.failed ? "error" : "muted"}`} role=${status.failed ? "alert" : "status"}>${status.text}</p>`}
      <p class="option-note muted">${ios
        ? `On iPhone the sound is set in iOS Settings > Notifications > ${state.site?.name}.`
        : "Silent shows the notice with no sound and no vibration. A web page cannot vibrate without a sound."}</p>
    </section>`;
}

// The owner's reminder: hours until the first and between the rest, 0 for none. It is written to
// the owner's config file when the number is set, and is the same on every device.
function Reminder() {
  /** @type {State<number | null>} */
  const [hours, setHours] = useState(null);
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  useEffect(() => {
    api("api/push/reminders").then((answer) => { setHours(answer.hours); setText(String(answer.hours)); }, (failure) => setError(failure.message));
  }, []);
  const save = async () => {
    const next = Number(text);
    if (text.trim() === "" || !Number.isInteger(next) || next < 0 || next > 720) {
      setError("A whole number of hours, 0 to 720.");
      return;
    }
    if (next === hours) return setError("");
    try {
      setHours((await api("api/push/reminders", { method: "PUT", json: { hours: next } })).hours);
      setError("");
    } catch (failure) {
      setError(messageOf(failure));
    }
  };
  if (hours === null && !error) return null;
  return html`
    <div class="option option-row">
      <span class="option-text">Remind me after<span class="option-hint">${error
        ? html`<span class="error" role="alert">${error}</span>`
        : hours ? `Then every ${hours} hours; 0 is off` : "Reminders are off"}</span></span>
      <span class="remind">
        <input class="input" type="number" inputmode="numeric" min="0" max="720" value=${text}
          aria-label="Hours until a reminder" onInput=${(event) => setText(event.target.value)}
          onChange=${save} onKeyDown=${(event) => event.key === "Enter" && event.target.blur()} /> hours
      </span>
    </div>`;
}

// A pair of choices as one segmented control: radios under the labels, so the keyboard and the checks keep the native group.
const Segmented = ({ name, label, value, items, disabled, onChange }) => html`
  <div class="segmented" role="radiogroup" aria-label=${label}>
    ${items.map(([item, label]) => html`
      <label class="button button-quiet button-sm segment" key=${item}>
        <input type="radio" name=${name} value=${item} checked=${value === item} disabled=${disabled} onChange=${() => onChange(item)} />${label}</label>`)}
  </div>`;

// Appearance and header position as segmented controls; the bottom bar's tabs one switch each, from the one list the bar reads (store.js `tabs`).
// Settings is always shown, so the way back to these switches stays (docs/web-client.md "Settings").
function Interface() {
  const store = useStore();
  const [current, setCurrent] = useState(scheme());
  return html`
    ${hasDarkScheme() && html`
      <section aria-label="Appearance">
        <h2 class="label">Appearance</h2>
        <${Segmented} name="scheme" label="Appearance" value=${current} items=${[["dark", "Dark"], ["light", "Light"]]}
          onChange=${(value) => { setScheme(value); setCurrent(value); }} />
      </section>`}
    <section aria-label="Header">
      <h2 class="label">Header</h2>
      <${Segmented} name="bar" label="Header" value=${store.bar} items=${[["top", "Top"], ["bottom", "Bottom"]]} onChange=${setBar} />
    </section>
    <section aria-label="Bottom bar">
      <h2 class="label">Bottom bar</h2>
      <div class="options">
        ${tabs().map(([name, , label]) => {
          const always = name === "settings";
          const shown = shownTabs().some(([other]) => other === name);
          const capped = !shown && shownTabs().length >= MAX_TABS;
          return html`
            <label class="option option-row" key=${name}>
              <span class="option-text">${label}${always && html`<span class="option-hint">Always shown</span>`}${capped && html`<span class="option-hint">At most ${MAX_TABS}</span>`}</span>
              <input type="checkbox" role="switch" name=${`tab-${name}`} checked=${shown} disabled=${always || capped}
                onChange=${() => setTabHidden(name, shown)} />
            </label>`;
        })}
      </div>
    </section>`;
}

// A code from this device for the next one (docs/web-client.md "Pairing"). It lives in memory
// until it expires, so leaving General and coming back does not spend another of the 5 codes.
/** @type {{ code: string, url: string, expires: number } | null} */
let issued = null;
function PairDevice() {
  const [made, setMade] = useState(issued);
  const [busy, setBusy] = useState(false);
  /** @type {State<{ text: string, failed?: boolean }>} */
  const [status, setStatus] = useState({ text: "" });
  const now = useNow(!!made && made.expires > Date.now());
  const left = made ? Math.max(0, Math.ceil((made.expires - now) / 60_000)) : 0;
  const live = made && made.expires > now;
  const link = made && `${made.url}#pair=${made.code}`;
  const show = async () => {
    setBusy(true);
    setStatus({ text: "" });
    try {
      const answer = await api("api/pair/code", { method: "POST", json: {} });
      issued = { code: answer.code, url: answer.url, expires: Date.now() + answer.expires_in_seconds * 1000 };
      setMade(issued);
    } catch (failure) {
      setStatus({ text: messageOf(failure), failed: true });
    }
    setBusy(false);
  };
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(link ?? "");
      setStatus({ text: "Link copied." });
    } catch {
      setStatus({ text: "This browser refused the clipboard. Select the code instead.", failed: true });
    }
  };
  const share = async () => {
    try {
      await navigator.share({ title: "Pair a device", url: link ?? undefined });
    } catch (failure) {
      if (!(failure instanceof Error && failure.name === "AbortError")) setStatus({ text: messageOf(failure), failed: true });
    }
  };
  return html`
    <section aria-label="Pair a new device">
      <h2 class="label">Pair a new device</h2>
      ${live && html`
        <p class="pair-code" aria-label="Pairing code">${made.code}</p>
        <p class="option-status muted">${left} ${left === 1 ? "minute" : "minutes"} left, works once</p>`}
      ${made && !live && html`<p class="option-status muted">The code expired.</p>`}
      <div class="actions">
        ${live
          ? html`
            <button class="button" type="button" onClick=${copy}>Copy link</button>
            ${"share" in navigator && html`<button class="button" type="button" onClick=${share}>Share</button>`}`
          : html`<button class="button" type="button" disabled=${busy} onClick=${show}>Show a pairing code</button>`}
      </div>
      ${status.text && html`
        <p class=${`option-status ${status.failed ? "error" : "muted"}`} role=${status.failed ? "alert" : "status"}>${status.text}</p>`}
    </section>`;
}

function General() {
  const [error, setError] = useState("");
  const unpair = async () => {
    const sure = await confirmDialog({
      title: "Unpair this device?",
      text: "You will need a new code from the owner to use this site again.",
      confirm: "Unpair",
      danger: true,
    });
    if (!sure) return;
    try {
      await api("api/logout", { method: "POST", json: {} });
      forgetSnapshot();
      location.reload();
    } catch (failure) {
      setError(messageOf(failure));
    }
  };
  return html`
    ${can("push") && html`<${Push} />`}
    ${state.build && html`
      <section aria-label="Version">
        <h2 class="label">Version</h2>
        <p class="version">wsx ${state.build.version} · <code>${state.build.commit ?? state.build.id}</code></p>
        <details class="version-more">
          <summary>Build details</summary>
          <dl class="facts">
            ${state.build.commit && html`<dt>Page files</dt><dd><code>${state.build.id}</code></dd>`}
            <dt>Server started</dt><dd>${new Date(state.build.started_unix * 1000).toLocaleString()}</dd>
          </dl>
        </details>
        ${state.build.id !== pageBuild && html`
          <div class="actions">
            <span class="muted">This page is still the older version <code>${pageBuild}</code>.</span>
            <button class="button" type="button" onClick=${reloadForBuild}>Reload</button>
          </div>`}
      </section>`}
    ${can("terminal_input") && html`<${PairDevice} />`}
    <section aria-label="This device">
      <h2 class="label">This device</h2>
      <p class="muted device">Paired as "${state.device?.name}" (device ${state.device?.id}).</p>
      <div class="actions">
        <button class="button button-danger" type="button" onClick=${unpair}>Unpair this device</button>
        ${error && html`<span class="error" role="alert">${error}</span>`}
      </div>
    </section>
`;
}

// ^ #/settings/<sub>: General is the bare route. Models and Usage need task_view, as their routes do; Secrets
// either secrets capability (docs/secrets.md "Web").
/** @type {[string, string, string[]?][]} */
const SUBS = [["general", "General"], ["ui", "UI"], ["models", "Models", ["task_view"]], ["usage", "Usage", ["task_view"]], ["secrets", "Secrets", ["secrets_read", "secrets_write"]]];
export function Settings({ sub, add }) {
  const subs = SUBS.filter(([, , needs]) => !needs || needs.some(can));
  const current = subs.find(([name]) => name === sub)?.[0] ?? "general";
  return html`
    <div class="page">
      <h1 class="title">Settings</h1>
      <nav class="subtabs segmented" aria-label="Settings sections">
        ${subs.map(([name, label]) => {
          const href = name === "general" ? "#/settings" : `#/settings/${name}`;
          return html`<a class="button button-quiet button-sm" key=${name} href=${href} aria-current=${current === name ? "page" : null} onClick=${(event) => replaceRoute(event, href)}>${label}</a>`;
        })}
      </nav>
      <div class="scroll settings">
        ${current === "general" ? html`<${General} />` : current === "ui" ? html`<${Interface} />` : current === "models" ? html`<${Models} />` : current === "usage" ? html`<${Usage} />` : html`<${Secrets} add=${add} />`}
      </div>
    </div>`;
}
