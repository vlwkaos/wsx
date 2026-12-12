//! The JSON routes with the type of their reply. A route is added only through `Table::get`,
//! `post`, `put` or `delete`, whose handler must answer `Json<T>` with `T: TS`: the page's
//! `api()` reads its reply type from `web-types/routes.d.ts`, which `tests/types.rs` writes from
//! this record, so a route that starts answering another struct changes the file the checks compare.
use crate::{chat::Outcome, App};
use axum::{
    extract::DefaultBodyLimit,
    handler::Handler,
    http::{header::HeaderName, StatusCode},
    routing::{delete, get, post, put, MethodRouter},
    Json, Router,
};
use std::{
    any::TypeId,
    collections::{BTreeMap, HashSet},
    future::Future,
    sync::Arc,
};
use ts_rs::{Config, TypeVisitor, TS};

type Shared = Arc<App>;

/// What a handler answers with its body type: `Json<T>`, or `Json<T>` with a cookie.
pub trait Reply {
    type Body: TS + 'static;
}
impl<T: TS + 'static> Reply for Json<T> {
    type Body = T;
}
impl<T: TS + 'static> Reply for ([(HeaderName, String); 1], Json<T>) {
    type Body = T;
}
impl<T: TS + 'static> Reply for (StatusCode, Json<T>) {
    type Body = T;
}

/// `H` is an async handler of `Args` that answers `Outcome<R>`. It only names the reply type.
pub trait Answers<R, Args> {}
macro_rules! answers {
    ($($arg:ident),*) => {
        impl<F, Fut, R, $($arg),*> Answers<R, ($($arg,)*)> for F
        where
            F: Fn($($arg),*) -> Fut,
            Fut: Future<Output = Outcome<R>>,
        {
        }
    };
}
answers!();
answers!(A1);
answers!(A1, A2);
answers!(A1, A2, A3);
answers!(A1, A2, A3, A4);
answers!(A1, A2, A3, A4, A5);
answers!(A1, A2, A3, A4, A5, A6);
answers!(A1, A2, A3, A4, A5, A6, A7);
answers!(A1, A2, A3, A4, A5, A6, A7, A8);

/// A route, as the page's `api()` sees it.
pub struct Entry {
    pub method: &'static str,
    pub path: &'static str,
    ty: fn(&Config) -> String,
    declare: fn(&mut Declarations),
}

impl Entry {
    /// The reply's TypeScript name.
    pub fn reply(&self, cfg: &Config) -> String {
        (self.ty)(cfg)
    }
}

/// The routes of the server, each with the type of its reply.
pub struct Table {
    router: Router<Shared>,
    entries: Vec<Entry>,
}

impl Table {
    pub fn new() -> Self {
        Table {
            router: Router::new(),
            entries: Vec::new(),
        }
    }

    pub fn into_router(self) -> Router<Shared> {
        self.router
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// A route that does not answer JSON (the page, a file, a stream): nothing to type.
    pub fn other(mut self, path: &'static str, route: MethodRouter<Shared>) -> Self {
        self.router = self.router.route(path, route);
        self
    }

    fn add<R, A, H>(
        mut self,
        method: &'static str,
        path: &'static str,
        route: MethodRouter<Shared>,
    ) -> Self
    where
        R: Reply,
        H: Answers<R, A>,
    {
        self.router = self.router.route(path, route);
        self.entries.push(Entry {
            method,
            path,
            ty: |cfg| R::Body::name(cfg),
            declare: |declarations| declarations.visit::<R::Body>(),
        });
        self
    }

    pub fn get<R, A, H, X>(self, path: &'static str, handler: H) -> Self
    where
        R: Reply,
        H: Handler<X, Shared> + Answers<R, A>,
        X: 'static,
    {
        self.add::<R, A, H>("GET", path, get(handler))
    }

    pub fn post<R, A, H, X>(self, path: &'static str, handler: H) -> Self
    where
        R: Reply,
        H: Handler<X, Shared> + Answers<R, A>,
        X: 'static,
    {
        self.add::<R, A, H>("POST", path, post(handler))
    }

    pub fn put<R, A, H, X>(self, path: &'static str, handler: H) -> Self
    where
        R: Reply,
        H: Handler<X, Shared> + Answers<R, A>,
        X: 'static,
    {
        self.add::<R, A, H>("PUT", path, put(handler))
    }

    /// A write that carries a body larger than the default limit.
    pub fn put_limited<R, A, H, X>(self, path: &'static str, limit: usize, handler: H) -> Self
    where
        R: Reply,
        H: Handler<X, Shared> + Answers<R, A>,
        X: 'static,
    {
        self.add::<R, A, H>(
            "PUT",
            path,
            put(handler).layer(DefaultBodyLimit::max(limit)),
        )
    }

    pub fn delete<R, A, H, X>(self, path: &'static str, handler: H) -> Self
    where
        R: Reply,
        H: Handler<X, Shared> + Answers<R, A>,
        X: 'static,
    {
        self.add::<R, A, H>("DELETE", path, delete(handler))
    }
}

/// Every declaration the replies need, each once.
pub struct Declarations<'a> {
    cfg: &'a Config,
    seen: HashSet<TypeId>,
    pub declared: BTreeMap<String, String>,
    owners: BTreeMap<String, TypeId>,
}

impl TypeVisitor for Declarations<'_> {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if !self.seen.insert(TypeId::of::<T>()) {
            return;
        }
        if T::output_path().is_some() {
            let ident = T::ident(self.cfg);
            let other = self.owners.insert(ident.clone(), TypeId::of::<T>());
            assert!(
                other.is_none(),
                "two reply types are both named `{ident}` in TypeScript: give one `#[ts(rename = \"...\")]`"
            );
            self.declared.insert(ident, T::decl(self.cfg));
        }
        T::visit_dependencies(self);
    }
}

/// The route table: every JSON route with the TypeScript name of its reply, and the declarations
/// of all the reply types, sorted by name, as the files of `web-types/` (`tests/types.rs`).
#[doc(hidden)]
pub fn typescript() -> [(&'static str, String); 2] {
    let cfg = Config::default().with_large_int("number");
    let table = crate::http::routes();
    let mut declarations = Declarations {
        cfg: &cfg,
        seen: HashSet::new(),
        declared: BTreeMap::new(),
        owners: BTreeMap::new(),
    };
    for entry in table.entries() {
        (entry.declare)(&mut declarations);
    }
    // ^ The replies of `GET api/events`, which is no JSON route: the page reads them by name.
    declarations.visit::<crate::events::ServerEvent>();
    let declared = declarations.declared;
    let names = declared
        .keys()
        .map(|name| name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let types = declared
        .values()
        .map(|decl| format!("export {decl}\n"))
        .collect::<String>();
    let mut routes: Vec<(String, &'static str, String)> = table
        .entries()
        .iter()
        .filter(|entry| entry.path.starts_with("/api/"))
        .map(|entry| {
            let pattern = entry.path[1..]
                .split('/')
                .map(|segment| match segment.starts_with('{') {
                    true => "${string}",
                    false => segment,
                })
                .collect::<Vec<_>>()
                .join("/");
            (pattern, entry.method, entry.reply(&cfg))
        })
        .collect();
    // ^ The page looks a path up in this order: the pattern with the most literal text first, so
    // `api/tasks/${string}/chat` is found before `api/tasks/${string}`.
    routes.sort_by_key(|(pattern, method, _)| {
        (
            std::cmp::Reverse(pattern.replace("${string}", "").len()),
            pattern.clone(),
            *method,
        )
    });
    let rows = routes
        .iter()
        .map(|(pattern, method, reply)| format!("  [\"{method}\", `{pattern}`, {reply}],\n"))
        .collect::<String>();
    [
        (
            "replies.d.ts",
            format!("{HEADER}{types}"),
        ),
        (
            "routes.d.ts",
            format!(
                "{HEADER}import type {{ {names} }} from \"./replies\";\n\n/** Method, path pattern and reply of each JSON route, most specific path first. */\nexport type Routes = [\n{rows}];\n"
            ),
        ),
    ]
}

const HEADER: &str = "// Written by crates/wsx-web/tests/types.rs from the server's Rust types; run it with UPDATE_TYPES=1 to rewrite.\n// Do not edit.\n\n";
