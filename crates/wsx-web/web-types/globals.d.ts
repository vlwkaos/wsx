// Names the page's JSDoc uses without importing them.
import type { Dispatch, StateUpdater } from "preact/hooks";

declare global {
  /** What `useState` answers: the value and its setter. */
  type State<T> = [T, Dispatch<StateUpdater<T>>];
}
export {};
