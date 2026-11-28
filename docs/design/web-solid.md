# Web client on Solid 2: plan

Status: plan only, no product edit. The owner wants the whole web client moved from Preact to SolidJS 2 once the
current UI work is done.

## 1. One screen

| | |
|---|---|
| What you see | Nothing, if the measures in §5 hold. Same pages, same behavior. The page serves more JS. |
| Why | Updates touch only the DOM they change. Today a whole component runs again on each change, and the code carries guards and mirrors to cope. |
| I stop and ask if | (1) gzip JS served for the first chat paint grows by more than 60 KB; (2) the median of 5 runs of a 400-row chat render is slower; (3) a MutationObserver probe counts more remounts; (4) a check assert must change its meaning, not only a selector. |
| Not touched | The TUI, the daemon, the wire protocol. |

## 2. Solid 2

Read from the npm registry and tarballs on 2026-11-20; check again at step 0.

- `solid-js` 2.0.3 is stable (MIT); also `@solidjs/web`, `@solidjs/html`, `@solidjs/signals`. `render` is in `@solidjs/web`.
- No-build path: `@solidjs/html`, a tagged-template runtime without `eval` or `new Function`, so `script-src 'self'`
  holds. It is not tree-shakeable, and each reactive hole needs a function: `${() => count()}`; a bare `${count()}`
  is read once.
- The dist files use bare imports, which a browser cannot resolve, and an import map needs an inline script (CSP
  blocks it). A JSX compile step would break "served as written" (`crates/wsx-web/src/assets.rs`).

## 3. Inventory and mapping

36 JS files, about 465 KB, 673 `html\`` templates under `crates/wsx-web/web`.

| Preact | Solid 2 | One to one? |
|---|---|---|
| `useState` | `createSignal`; read is `x()` | Yes, but a write shows at the next flush: code that reads after a write needs `flush()` or the value held |
| `useRef` (node; mutable box) | `let node; ref=${(e) => node = e}`; a plain `let` | Yes; the latest-callback and generation boxes go |
| `useEffect(fn, deps)` | `createEffect(() => deps, (v) => { …; return cleanup })` | No: dependencies are tracked, not listed; `[]` effects become `onSettled` |
| `useLayoutEffect` | `createRenderEffect` | No: runs before paint, but a signal write inside it is deferred; check each (FLIP, scroll pin) |
| `useMemo`, `useCallback` | `createMemo`; no wrapper | Yes |
| props destructuring, early `return` | `props.x`, `Show`, `Switch`/`Match` | No: every component body is rewritten |
| `key=${id}` remount | `Show keyed` or a one-item keyed `For` | No: step 2 picks one and proves the remount count |
| `.map` with `key=` | `For each=${list}` | No: items are accessors |
| `useStore`, `useRoute` (`store.js`) | signals or `createStore`; one signal set by `hashchange` | Simpler; the "update between render and subscribe" guards go |
| own hooks (`useCoalescedLoad`, `useDraft`, `useReply`, …) | functions that return accessors | Yes, one by one |
| `useFlip`, `useFollowEnd`, `useListKeys` | `createRenderEffect` or a handler with a signal | Check each: they read layout |
| mermaid, xterm, markdown-it, highlight.js | the same libraries behind a `ref` and an effect | Yes |

## 4. Step 0: how Solid is served

| | A. Commit Solid's files, rewrite the bare imports | B. Bundle once with esbuild |
|---|---|---|
| New tool | none (`curl`, `tar`, `sed`, as `vendor-preact.sh`) | esbuild, dev-time only, pinned version and sha512, `/sec` first |
| Files served | about 49 `assets.rs` entries; `find()` takes nested names | one `vendor/solid.js` |
| Size | about 260 KB gzip against 7 KB for Preact, hooks and htm | not measured; step 0 measures it |

Pick **B**: A alone breaks stop condition (1). Step 0 ends with one number, `gzip -9` of `vendor/solid.js` plus
`@solidjs/html`; more than 60 KB over today stops the port, and the owner chooses: accept the size or stay on Preact.

## 5. Steps

A Preact root and a Solid root can share a page (`render()` is per node; step 0 proves it). A bridge that mounts one
inside the other lives only until step 7. The shell goes first, so the runtimes meet at screen boundaries
(`Screen()` in `main.js`); a screen is never half ported.

| Step | Files | Lands when |
|---|---|---|
| 0 | `scripts/vendor-solid.sh`, `web/vendor/solid.js` and license, `assets.rs`, `THIRD-PARTY-NOTICES.md`, a measure script | the baseline is recorded; the bundle is under the limit |
| 1 | `store.js`, `lib.js` (hooks to functions), `main.js` | same checks |
| 2 | leaf screens: pair, settings, projects, usage, panels, `ui.js`, trays | same checks; remount counts equal |
| 3 | files, viewer, media, find, routines | same |
| 4 | `session.js`, `terminal.js` | `web-terminal-check.mjs` unchanged |
| 5 | chat, reply, markdown, diagram, bubbles | the 400-row and remount measures pass |
| 6 | tasks, task, checks, inbox, home, task-words, the rest | same |
| 7 | delete `vendor/preact.js`, `preact-hooks.js`, `htm.js`, their licenses and notices, `scripts/vendor-preact.sh`, the bridge, the guards; move the `preact.js` probes of `web-browser-check.mjs` and `web-tasks-check.mjs` | no use of Preact or htm is left |

A check that fails because markup changed is updated in the same step; one that fails for behavior is a stop.

## 6. Verification

Same pages and fixture before step 0 and after steps 1, 4, 5, 6 and 7; headless Chrome, 5 runs, median.

| Measure | How |
|---|---|
| JS bytes served | `gzip -9` of every module the first chat paint fetches |
| First chat paint | navigation start to the first chat row |
| 400-row chat render | route change to the last row, plus a scroll to the top |
| Remounts | `MutationObserver` on the chat root while switching chats, opening a sheet, receiving a message |

Pass: no timing slower than the baseline's own spread, no higher remount count, the web checks pass with the same
asserts.

## 7. Risks

| Risk | Mitigation |
|---|---|
| A hole without `() =>` shows a value that never updates, with no error | a lint over `html\`` holes; each screen checked in a browser |
| Effect timing (microtask flush) breaks scroll pin and FLIP | `createRenderEffect` plus `flush()`; the chat scroll and settle checks |
| Remount behavior: a composer draft must survive a sheet | the step 2 probe |
| `@solidjs/html` is younger than core | pinned; the bridge keeps a screen on Preact until its check passes |
