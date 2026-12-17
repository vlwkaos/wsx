//! Browser files embedded in the binary. No build step: `web/` is served as written.
//! ^ Only three documents are filled in at serve time, from the validated site file:
//! index.html (base path, name), the manifest and the service worker. The theme's
//! stylesheet is built in theme.rs.
use crate::{devices::hex, site::Site};
use flate2::{write::GzEncoder, Compression};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{io::Write, sync::LazyLock, sync::OnceLock};

const JS: &str = "text/javascript; charset=utf-8";
const FILES: &[(&str, &str, &str)] = &[
    (
        "terminal-fonts.css",
        "text/css; charset=utf-8",
        include_str!("../web/terminal-fonts.css"),
    ),
    (
        "app.css",
        "text/css; charset=utf-8",
        include_str!("../web/app.css"),
    ),
    ("main.js", JS, include_str!("../web/main.js")),
    ("lib.js", JS, include_str!("../web/lib.js")),
    ("store.js", JS, include_str!("../web/store.js")),
    ("api.js", JS, include_str!("../web/api.js")),
    ("dom.js", JS, include_str!("../web/dom.js")),
    ("ui.js", JS, include_str!("../web/ui.js")),
    ("interact.js", JS, include_str!("../web/interact.js")),
    ("pair.js", JS, include_str!("../web/pair.js")),
    ("inbox.js", JS, include_str!("../web/inbox.js")),
    ("home.js", JS, include_str!("../web/home.js")),
    ("home-line.js", JS, include_str!("../web/home-line.js")),
    ("thread-mark.js", JS, include_str!("../web/thread-mark.js")),
    ("thread-rows.js", JS, include_str!("../web/thread-rows.js")),
    ("projects.js", JS, include_str!("../web/projects.js")),
    ("session.js", JS, include_str!("../web/session.js")),
    ("chat.js", JS, include_str!("../web/chat.js")),
    ("tasks.js", JS, include_str!("../web/tasks.js")),
    ("asks.js", JS, include_str!("../web/asks.js")),
    ("places.js", JS, include_str!("../web/places.js")),
    ("task-words.js", JS, include_str!("../web/task-words.js")),
    ("task-api.js", JS, include_str!("../web/task-api.js")),
    ("task.js", JS, include_str!("../web/task.js")),
    ("story.js", JS, include_str!("../web/story.js")),
    ("copy.js", JS, include_str!("../web/copy.js")),
    ("usage.js", JS, include_str!("../web/usage.js")),
    ("media.js", JS, include_str!("../web/media.js")),
    ("deploy.js", JS, include_str!("../web/deploy.js")),
    ("routines.js", JS, include_str!("../web/routines.js")),
    ("trays.js", JS, include_str!("../web/trays.js")),
    ("panels.js", JS, include_str!("../web/panels.js")),
    ("bubbles.js", JS, include_str!("../web/bubbles.js")),
    ("threads.js", JS, include_str!("../web/threads.js")),
    ("find.js", JS, include_str!("../web/find.js")),
    ("reply.js", JS, include_str!("../web/reply.js")),
    ("markdown.js", JS, include_str!("../web/markdown.js")),
    ("diagram.js", JS, include_str!("../web/diagram.js")),
    ("viewer.js", JS, include_str!("../web/viewer.js")),
    ("reader.js", JS, include_str!("../web/reader.js")),
    ("file-read.js", JS, include_str!("../web/file-read.js")),
    ("files.js", JS, include_str!("../web/files.js")),
    ("settings.js", JS, include_str!("../web/settings.js")),
    ("secrets.js", JS, include_str!("../web/secrets.js")),
    ("terminal.js", JS, include_str!("../web/terminal.js")),
    // Pinned by scripts/vendor-preact.sh. Every license text of web/vendor: THIRD-PARTY-NOTICES.md.
    ("preact.js", JS, include_str!("../web/vendor/preact.js")),
    (
        "preact-hooks.js",
        JS,
        include_str!("../web/vendor/preact-hooks.js"),
    ),
    ("htm.js", JS, include_str!("../web/vendor/htm.js")),
    // Pinned by scripts/vendor-markdown.sh.
    (
        "markdown-it.js",
        JS,
        include_str!("../web/vendor/markdown-it.js"),
    ),
    (
        "highlight.js",
        JS,
        include_str!("../web/vendor/highlight.js"),
    ),
    // Pinned and patched by scripts/vendor-xterm.sh.
    ("xterm.js", JS, include_str!("../web/vendor/xterm.js")),
    (
        "xterm-addon-fit.js",
        JS,
        include_str!("../web/vendor/addon-fit.js"),
    ),
    (
        "xterm.css",
        "text/css; charset=utf-8",
        include_str!("../web/vendor/xterm.css"),
    ),
];

// ^ docs/web-client-terminal.md "Terminal fonts": pinned by scripts/vendor-fonts.sh. The names
// carry the upstream version; they are not part of the offline shell.
const FONTS: &[(&str, &[u8])] = &[
    (
        "JetBrainsMono-2.304-Regular.woff2",
        include_bytes!("../web/vendor/fonts/JetBrainsMono-Regular.woff2"),
    ),
    (
        "JetBrainsMono-2.304-Bold.woff2",
        include_bytes!("../web/vendor/fonts/JetBrainsMono-Bold.woff2"),
    ),
    (
        "JetBrainsMono-2.304-Italic.woff2",
        include_bytes!("../web/vendor/fonts/JetBrainsMono-Italic.woff2"),
    ),
    (
        "SymbolsNerdFontMono-3.4.0.woff2",
        include_bytes!("../web/vendor/fonts/SymbolsNerdFontMono-Regular.woff2"),
    ),
];

// ^ docs/web-client-chat.md "Diagrams": pinned and patched by scripts/vendor-mermaid.sh.
// Stored gzip-compressed and served that way. The page
// asks for it when a message holds a diagram; it is not part of the offline shell.
const MERMAID: &str = "mermaid-11.17.2.js";
const MERMAID_GZIP: &[u8] = include_bytes!("../web/vendor/mermaid.js.gz");

pub struct Asset {
    pub content_type: &'static str,
    pub body: &'static [u8],
    /// The name carries the version, so the response never changes.
    pub pinned: bool,
    /// The body is gzip-compressed and is sent as it is.
    pub gzip: bool,
    /// The place of the file in `FILES`, for `packed`.
    text: Option<usize>,
}

impl Asset {
    /// The body depends on the request's `Accept-Encoding`.
    pub fn compressible(&self) -> bool {
        self.gzip || self.text.is_some()
    }

    /// The text gzip-compressed, for a browser that accepts it: built once, on the first ask.
    pub fn packed(&self) -> Option<&'static [u8]> {
        let at = self.text?;
        Some(PACKED[at].get_or_init(|| gzip(FILES[at].2)).as_slice())
    }
}

/// One slot per `FILES` entry, so a file is compressed the first time a browser asks for it and never again.
static PACKED: LazyLock<Vec<OnceLock<Vec<u8>>>> =
    LazyLock::new(|| FILES.iter().map(|_| OnceLock::new()).collect());

fn gzip(text: &str) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    // ^ Writing to a Vec cannot fail.
    let _ = encoder.write_all(text.as_bytes());
    encoder.finish().unwrap_or_default()
}

pub fn find(name: &str) -> Option<Asset> {
    let asset = |content_type, body, pinned, gzip| Asset {
        content_type,
        body,
        pinned,
        gzip,
        text: None,
    };
    if name == MERMAID {
        return Some(asset(JS, MERMAID_GZIP, true, true));
    }
    let text = FILES
        .iter()
        .position(|(file, _, _)| *file == name)
        .map(|at| {
            let (_, content_type, body) = FILES[at];
            Asset {
                text: Some(at),
                ..asset(content_type, body.as_bytes(), false, false)
            }
        });
    text.or_else(|| {
        FONTS
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, body)| asset("font/woff2", body, true, false))
    })
}

/// The files a module imports from `./` (`import … from "./x.js"` and `import "./x.js"`, not `import("./x.js")`
/// or a mention), by name: a `vendor/` path keeps its file name only.
fn imports(body: &'static str) -> impl Iterator<Item = &'static str> {
    body.match_indices("\"./").filter_map(|(at, _)| {
        let before = body[..at].trim_end_matches(' ');
        let static_import =
            body[..at].ends_with(' ') && (before.ends_with("from") || before.ends_with("import"));
        let rest = &body[at + 3..];
        let file = rest.split('"').next().unwrap_or_default();
        static_import.then(|| file.rsplit('/').next().unwrap_or(file))
    })
}

/// A `modulepreload` link for every module `main.js` imports, however deep. The browser finds an import
/// only once its importer has arrived, so without these a phone waits one round trip per level.
fn preload(build: &str) -> String {
    let mut seen = vec!["main.js"];
    let mut at = 0;
    while let Some(name) = seen.get(at).copied() {
        at += 1;
        let Some((_, _, body)) = FILES.iter().find(|(file, _, _)| *file == name) else {
            continue;
        };
        for file in imports(body) {
            if !seen.contains(&file) {
                seen.push(file);
            }
        }
    }
    seen.iter()
        .skip(1)
        .map(|name| format!("<link rel=\"modulepreload\" href=\"assets/{build}/{name}\">"))
        .collect()
}

pub struct Assets {
    pub index: String,
    pub manifest: String,
    pub service_worker: String,
    /// The digest of every shell byte. Module URLs carry it (`assets/<build>/main.js`), so
    /// no cache serves an old module beside a new one, and a page compares it with the
    /// server's to offer a reload (docs/web-client.md "Build").
    pub build: String,
}

/// The git commit the binary was built from, when it was built from git (build.rs).
pub const COMMIT: Option<&str> = option_env!("WSX_BUILD_COMMIT");

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl Assets {
    pub fn build(site: &Site) -> Self {
        let theme = &site.theme;
        let index = include_str!("../web/index.html")
            .replace("__WSX_BASE__", &site.base)
            .replace("__WSX_NAME__", &escape(&site.name))
            .replace("__WSX_THEME_CSS__", &format!("theme/{}", theme.stylesheet))
            .replace("__WSX_ICON__", &format!("theme/{}", theme.icon_192))
            .replace("__WSX_THEME_COLOR__", &theme.chrome_color)
            .replace("__WSX_THEME__", &escape(&theme.name))
            // A light-only theme must not get dark form controls from the browser.
            .replace(
                "__WSX_SCHEMES__",
                if theme.dark { "light dark" } else { "light" },
            );
        let scope = site.scope();
        let manifest = json!({
            "id": scope, "scope": scope, "start_url": scope,
            "name": site.name, "short_name": site.name,
            "display": "standalone",
            "background_color": theme.background_color,
            "theme_color": theme.chrome_color,
            // ^ Icons are full-bleed with the mark in the central 80 %, so a launcher may mask them
            // (docs/web-themes.md "Files").
            "icons": [
                { "src": format!("theme/{}", theme.icon_192), "sizes": "192x192", "type": "image/png", "purpose": "any maskable" },
                { "src": format!("theme/{}", theme.icon_512), "sizes": "512x512", "type": "image/png", "purpose": "any maskable" },
            ],
        })
        .to_string();
        // The cache name and the module path change whenever any shell byte changes, so
        // an old cache is dropped. Theme files are named by their content hash, so the
        // index covers them. The index is digested before the build is written into it.
        let mut digest = Sha256::new();
        for part in [&index, &manifest] {
            digest.update(part.as_bytes());
        }
        for (_, _, body) in FILES {
            digest.update(body.as_bytes());
        }
        let build = hex(&digest.finalize()[..6]);
        let index = index
            .replace("__WSX_PRELOAD__", &preload(&build))
            .replace("__WSX_BUILD__", &build);
        // Offline shell: the page, the manifest, the scripts, and every theme file
        // except the large icon.
        let mut shell = vec!["./".to_owned(), "manifest.webmanifest".to_owned()];
        shell.extend(
            theme
                .files
                .iter()
                .filter(|file| file.name != theme.icon_512)
                .map(|file| format!("theme/{}", file.name)),
        );
        shell.extend(
            FILES
                .iter()
                .map(|(name, _, _)| format!("assets/{build}/{name}")),
        );
        let service_worker = include_str!("../web/sw.js")
            .replace("__WSX_CACHE__", &format!("wsx-{}-{build}", site.id))
            .replace("__WSX_SHELL__", &json!(shell).to_string())
            .replace(
                "__WSX_LAZY__",
                &json!([format!("assets/{build}/{MERMAID}")]).to_string(),
            )
            .replace("__WSX_ICON__", &format!("theme/{}", theme.icon_192))
            .replace("__WSX_TRACE__", &site.trace_taps.to_string());
        Self {
            index,
            manifest,
            service_worker,
            build,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FILES;

    /// A placeholder the service worker keeps unfilled is a ReferenceError that kills the worker, and
    /// with it every push: each `__WSX_…__` of sw.js is one `Assets::build` replaces.
    #[test]
    fn every_placeholder_of_the_service_worker_is_filled() {
        let worker = include_str!("../web/sw.js");
        let filled = include_str!("assets.rs");
        for token in worker.split("__WSX_").skip(1) {
            let name = token.split("__").next().unwrap_or_default();
            assert!(
                filled.contains(&format!("\"__WSX_{name}__\"")),
                "sw.js has __WSX_{name}__, which no replace fills"
            );
        }
    }

    /// A module left out of `FILES` is a 404 and takes every importer with it, while `node --test`
    /// and `tsc` read `web/` from disk and never see it: every browser file of `web/` is embedded,
    /// and every `./x.js` an embedded file imports is too.
    #[test]
    fn every_browser_module_is_embedded_and_every_import_resolves() {
        let names: Vec<&str> = FILES.iter().map(|(name, _, _)| *name).collect();
        let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("web");
        for entry in std::fs::read_dir(&web).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // ^ sw.js is filled in at serve time (`Pages`), not served from `FILES`.
            let browser = (name.ends_with(".js") && name != "sw.js") || name.ends_with(".css");
            assert!(
                !browser || names.contains(&name.as_str()),
                "web/{name} is not in FILES"
            );
        }
        for (name, _, body) in FILES.iter().filter(|(name, ..)| name.ends_with(".js")) {
            for file in super::imports(body) {
                assert!(
                    names.contains(&file),
                    "{name} imports ./{file}, which FILES does not serve"
                );
            }
        }
    }

    /// Home's own modules are preloaded with the build in their path, and the page's start file is the
    /// script tag, not a link.
    #[test]
    fn the_index_preloads_every_module_main_imports() {
        let links = super::preload("b1");
        for name in ["home.js", "store.js", "preact.js", "markdown-it.js"] {
            assert!(
                links.contains(&format!("href=\"assets/b1/{name}\"")),
                "{name} is not preloaded"
            );
        }
        assert!(!links.contains("main.js"));
        assert_eq!(
            links.matches("modulepreload").count(),
            links.matches("<link").count()
        );
    }

    /// The text is compressed once, and it expands to the file as written.
    #[test]
    fn a_text_file_packs_to_gzip_that_reads_back() {
        use std::io::Read;
        let asset = super::find("home.js").unwrap();
        let packed = asset.packed().unwrap();
        assert!(asset.compressible() && packed.len() < asset.body.len() / 2);
        let mut text = Vec::new();
        flate2::read::GzDecoder::new(packed)
            .read_to_end(&mut text)
            .unwrap();
        assert_eq!(text, asset.body);
        assert!(super::find("JetBrainsMono-2.304-Bold.woff2")
            .unwrap()
            .packed()
            .is_none());
    }
}
