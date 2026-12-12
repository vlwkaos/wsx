//! The browser and the server share one checked contract: `web-types/replies.d.ts` and
//! `web-types/routes.d.ts` are written from the Rust reply structs and the route table
//! (`wsx_web::typescript`), and `tsc` (`tests/typecheck.rs`) checks the page against them. A change that
//! leaves them out of date fails here; `UPDATE_TYPES=1 cargo nextest run -p wsx-web types` rewrites them.

use std::path::Path;

#[test]
fn web_types_are_the_servers() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("web-types");
    let update = std::env::var_os("UPDATE_TYPES").is_some();
    let mut stale = Vec::new();
    for (name, text) in wsx_web::typescript() {
        let path = dir.join(name);
        if update {
            std::fs::write(&path, &text).unwrap();
        } else if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            stale.push(name);
        }
    }
    assert!(
        stale.is_empty(),
        "crates/wsx-web/web-types/{stale:?} is not what the server's types give: run `UPDATE_TYPES=1 cargo nextest run -p wsx-web --test types` and commit it"
    );
}
