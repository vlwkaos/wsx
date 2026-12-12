// Names the page's JSDoc uses without importing them.
import type { Dispatch, StateUpdater } from "preact/hooks";

declare global {
  /** What `useState` answers: the value and its setter. */
  type State<T> = [T, Dispatch<StateUpdater<T>>];
  // The terminal screen and its fit addon are loaded as classic scripts (terminal.js `library`).
  var Terminal: typeof import("@xterm/xterm").Terminal;
  var FitAddon: { FitAddon: typeof import("@xterm/addon-fit").FitAddon };
}
export {};
