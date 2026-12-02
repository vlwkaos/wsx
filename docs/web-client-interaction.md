# Web client interaction

How a component of the web page takes a press, a tap, a drag or a key: through one layer,
`crates/wsx-web/web/interact.js`. `main.js` calls its `listen()` once; it adds the page's only
listeners for gestures to `document`, each on the way down (capture). A component adds no
listener for a gesture: it declares the gestures it takes on its element, and the layer routes
each event to the closest element that declared that gesture.

| Declaration | Gesture | Used by |
|---|---|---|
| `doubleTap(row, point)` with `over` | two taps on one child of the element matching `over` ([web-client-chat.md](web-client-chat.md) "Replies") | the chat logs (`reply.js`) |
| `press(point)` | a touch held 500 ms within 10 px; its click does nothing and it gets no system menu | a Home row: the folder sheet |
| `slide: true` | the row's own sideways scroll goes all the way or back at the touch's end (a quarter of the way, or a flick of 0.35 px/ms) | the rows with Remove or Dismiss (`.row-slide`) |
| `drag: { move(dy), end(dy) }` | a vertical drag, with the pointer captured | a sheet's top and bar: a drag down past 80 px closes it |
| `pointers: { down, move, up }` | each pointer event as it comes | the image viewer (pinch, pan, swipe, double tap zoom), the composer row |
| `wheel(event)` | the wheel, from a listener on the declaring element only (not passive, so it may cancel); the document has no wheel listener and the page scrolls without waiting | the image viewer's ctrl+wheel zoom |
| `click(event, press)` | a click, with the press that started it (`null` when it moved); each element up from the click that takes it gets it | a sheet's tap beside it; `a[data-view]` opens the viewer |

- **Declaring.** `useGesture(spec, ref)` returns the element's ref (and fills `ref` too); `attach(element, spec)` declares on an element no component renders; `slideRow` is the ref of a sliding row in a list.
- **Closing what floats.** `useDismiss(open, node, close, { scroll })`: a press outside `node`, Escape, and with `scroll` any scroll close it. Open ones stack; Escape closes the top one only and is then the page's no more. `useKey(active, fn)` takes the other keys while `active`.
- **Where no gesture starts.** `OWN`: a link, a task chip, an attachment, a control, a quote, a table, a diagram, `pre` and `code`. Each keeps its own meaning.
- **Scroll and selection.** A tap moves at most 10 px; a press that moves farther is a scroll or a slide. The double tap is read from clicks, which a scroll or a drag does not make, so it never delays or eats a single tap. It does not count while text is selected; a long press is left to the system's selection. A mouse's double click is the system's (the click's `detail`), and the layer stops the word selection of its second press on a row that takes it.
- **`data-keep-focus`**: a press on the element does not take the focus (an option of the composer's lists keeps the field focused).
- **Stays outside.** An element's own event stays its Preact prop: a button's click, a field's input and keys, a form's submit, a list's scroll, a dialog's close, a hover. The page's own events stay with their owners: resize, visibility, focus and history (`main.js`, `store.js`), the event stream (`api.js`), the service worker (`sw.js`). The terminal's host keeps its touch scroll for xterm.js, which listens on the same element (`terminal.js`).
- **Numbers.** `LIMITS` in `interact.js` holds the slop, the double tap's window and the press time; the recognizers are plain functions, tested by `crates/wsx-web/tests/interact.test.mjs`.
