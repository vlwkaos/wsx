// The page imports its vendored hooks as `./preact-hooks.js`; its types are the pinned package's
// own, plus two the page needs:
// - `useState(null)` takes the state's type from the declaration's `@type`
//   (`/** @type {State<Foo | null>} */ const [foo, setFoo] = useState(null)`): TypeScript cannot
//   know what a state that starts empty will hold.
// - `useRef()` and `useRef(null)` hold a DOM node the page sets with `ref=`; they are `any`, never
//   a server reply.
import type { Dispatch, MutableRef, StateUpdater } from "preact/hooks";
export * from "preact/hooks";
export function useState<S>(initial: S | (() => S)): [S, Dispatch<StateUpdater<S>>];
export function useState<S = never>(initial: null): [S | null, Dispatch<StateUpdater<S | null>>];
export function useRef(): MutableRef<any>;
export function useRef(initial: null): MutableRef<any>;
export function useRef<T>(initial: T): MutableRef<T>;
