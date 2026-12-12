// The one fetch wrapper and the one event stream. Every URL is relative to
// <base href>, so the same files work at a sub-path and at an alt-port root.

export class ApiError extends Error {
  constructor(status, code, message) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

// How soon a lost stream or terminal opens again. A lost connection is said only after
// QUIET_MS: a deploy restarts the server in about 3 s, and an open page shows nothing for it.
export const RETRY_MS = [250, 500, 1000, 2000, 5000];
export const QUIET_MS = 5000;

/** What a failed call says, whatever was thrown. */
export const messageOf = (error) => (error instanceof Error ? error.message : String(error));

export const resolve = (path) => new URL(path, document.baseURI).href;

// `timeout`: a request on a connection that went silent (a phone back from sleep) would
// wait for minutes, and a chat waits for its read; a read gives up after READ_MS.
const READ_MS = 20_000;
const RATE_TRIES = 2;
/**
 * The one place a server reply enters the page: its type is the reply of the route that `method` and
 * `path` name (`web-types/routes.d.ts`, written from the server's Rust route table).
 * @template {import("../web-types/api").Patterns<M>} P
 * @template {import("../web-types/api").Method} [M="GET"]
 * @param {P} path
 * @param {{ method?: M, json?: unknown, body?: BodyInit, query?: Record<string, string | number | boolean | undefined>, timeout?: number }} [options]
 * @returns {Promise<import("../web-types/api").Reply<M, P>>}
 */
export async function api(path, options = {}) {
  const { method = "GET", json, body, query } = options;
  const timeout = options.timeout ?? (method === "GET" ? READ_MS : 0);
  const url = new URL(path, document.baseURI);
  for (const [key, value] of Object.entries(query ?? {})) if (value !== undefined) url.searchParams.set(key, String(value));
  /** @type {RequestInit & { headers: Record<string, string> }} */
  const init = { method, credentials: "same-origin", headers: {} };
  if (json !== undefined) {
    init.headers["content-type"] = "application/json";
    init.body = JSON.stringify(json);
  } else if (body !== undefined) {
    init.body = body;
  }
  if (timeout) init.signal = AbortSignal.timeout(timeout);
  let response, text;
  try {
    // ^ A read the server refused for its budget (429) waits the `Retry-After` hint and asks again,
    // twice at most (docs/web-client.md "Event stream"); a write or a third refusal fails.
    for (let tries = 0; ; tries += 1) {
      response = await fetch(url, init);
      text = await response.text();
      if (response.status !== 429 || method !== "GET" || tries === RATE_TRIES) break;
      await new Promise((resolve) => setTimeout(resolve, (Number(response.headers.get("retry-after")) || 1) * 1000));
    }
  } catch (error) {
    if (error instanceof Error && error.name === "TimeoutError") throw new ApiError(0, "timeout", "The server did not answer in time. Try again.");
    throw new ApiError(0, "offline", "Cannot reach the server. Check the connection.");
  }
  /** @type {any} */
  let data = null;
  try { data = JSON.parse(text); } catch { /* not JSON: the status says what happened */ }
  if (!response.ok) {
    const error = data?.error ?? {};
    throw new ApiError(response.status, error.code ?? "http_error", error.message ?? `Request failed (${response.status}).`);
  }
  return data;
}

/** @typedef {import("../web-types/replies").ServerEvent} ServerEvent */
// handlers: { workspace, history, exchange, daemon, resync, revoked, tasks, task, manager, page, down, up }
// ^ This page's id for its event stream and its presence (docs/web-client-tasks.md "Task notifications").
export const pageId = crypto.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(36).slice(2)}`;

// ^ The server sends `ping` every 10 s on a quiet stream. A stream that says nothing for
// SILENT_MS is dead without an error (a network change, a phone back from sleep): it opens again.
const SILENT_MS = 25_000;

// Returns `resume`, for a page back from the background or the network: its stream may look
// open and be dead, so it opens again, and `up` reads again what the events would have changed
// (docs/web-client.md "Event stream").
/**
 * @param {{ [K in ServerEvent["event"]]?: (data: Extract<ServerEvent, { event: K }>["data"]) => void } & { down?: () => void, up?: () => void }} handlers
 */
export function openEvents(handlers) {
  let stream, retry, silent, retries = 0;
  const heard = () => {
    clearTimeout(silent);
    silent = setTimeout(lost, SILENT_MS);
  };
  const lost = () => {
    handlers.down?.();
    // ^ The page opens the stream again itself, soon: a deploy restarts the server in about
    // 3 s, and EventSource waits its own delay or, after an HTTP error, gives up.
    stream.close();
    clearTimeout(silent);
    retry = setTimeout(open, RETRY_MS[Math.min(retries++, RETRY_MS.length - 1)]);
  };
  const open = () => {
    clearTimeout(retry);
    stream?.close();
    stream = new EventSource(resolve(`api/events?page=${encodeURIComponent(pageId)}`));
    heard();
    stream.addEventListener("ping", heard);
    /** @type {ServerEvent["event"][]} */
    const named = ["workspace", "history", "exchange", "daemon", "resync", "revoked", "tasks", "task", "manager"];
    for (const name of named) {
      stream.addEventListener(name, (event) => {
        heard();
        handlers[name]?.(JSON.parse(event.data));
      });
    }
    stream.onopen = () => {
      retries = 0;
      heard();
      handlers.up?.();
    };
    stream.onerror = lost;
  };
  open();
  return open;
}
