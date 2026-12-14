// The service worker is a classic script that reaches its own scope as `self`. The worker library
// types `self` as a `WorkerGlobalScope`, so what a service worker's scope adds is declared on that
// interface here, from the library's own `ServiceWorkerGlobalScope` types. The two names in
// capitals are filled in by the server (assets.rs `service_worker`).
declare const __WSX_SHELL__: string[];
declare const __WSX_LAZY__: string[];
declare const __WSX_TRACE__: boolean;

interface WorkerGlobalScope {
  readonly registration: ServiceWorkerGlobalScope["registration"];
  readonly clients: ServiceWorkerGlobalScope["clients"];
  skipWaiting(): Promise<void>;
  addEventListener<K extends keyof ServiceWorkerGlobalScopeEventMap>(
    type: K,
    listener: (this: ServiceWorkerGlobalScope, event: ServiceWorkerGlobalScopeEventMap[K]) => unknown,
  ): void;
}

// Chrome's `renotify` (a notification with the same tag sounds again) is not in the library's list.
interface NotificationOptions {
  renotify?: boolean;
}
