// What `api()` (web/api.js) answers: the reply type of the server's route that a method and a path
// name, from `routes.d.ts` (written from the Rust route table). A path no route has is a type error.
import type { Routes } from "./routes";

export type Method = Routes[number][0];

/** The path patterns of the routes that answer `M`. */
export type Patterns<M extends Method> = Extract<Routes[number], [M, string, unknown]>[1];

type Find<M, P, Rows extends unknown[]> = Rows extends [[infer Method, infer Pattern extends string, infer Reply], ...infer Rest]
  ? M extends Method
    ? P extends Pattern
      ? Reply
      : Find<M, P, Rest>
    : Find<M, P, Rest>
  : never;

/** The first route in `Routes` order (most specific path first) that `P` fits. */
export type Reply<M extends Method, P extends string> = Find<M, P, Routes>;
