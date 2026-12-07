//! Mermaid source drawn as Unicode box art by `lovely-mermaid`, the renderer Pi's TUI runs: its
//! released JavaScript (`../lovely-mermaid`, unchanged) run on QuickJS, so wsx needs no node.
//! ref: docs/design/tui-mermaid/README.md
use rquickjs::loader::{BuiltinLoader, BuiltinResolver};
use rquickjs::{Context, Function, Module, Runtime};
use serde::Deserialize;
use unicode_segmentation::UnicodeSegmentation;

/// A drawing: rows of runs, each run one part of the diagram, and what the renderer gave up on.
/// It has whatever size the diagram needs; fitting it somewhere is the caller's.
#[derive(Debug, Deserialize)]
pub struct Art {
    #[serde(rename = "styled")]
    pub rows: Vec<Vec<Span>>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Span {
    pub text: String,
    pub role: Role,
}

/// The part of a diagram a run belongs to, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Border,
    Text,
    Edge,
    EdgeLabel,
    Title,
    #[serde(rename = "none")]
    Blank,
}

macro_rules! modules {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_str!(concat!("../lovely-mermaid/", $name)))),*]
    };
}

const MODULES: [(&str, &str); 24] = modules![
    "ansi.js",
    "canvas.js",
    "class-style.js",
    "css-colors.js",
    "diagrams/class.js",
    "diagrams/er.js",
    "diagrams/flowchart.js",
    "diagrams/gitgraph.js",
    "diagrams/mindmap.js",
    "diagrams/pie.js",
    "diagrams/sequence.js",
    "diagrams/state.js",
    "diagrams/timeline.js",
    "graph.js",
    "index.js",
    "labels.js",
    "layout-seq.js",
    "layout.js",
    "registry.js",
    "source-box.js",
    "statements.js",
    "types.js",
    "width-data.js",
    "width.js",
];

// ^ `width.js` makes its segmenter when it loads, so this runs before the modules.
const SEGMENTER: &str = "globalThis.Intl = { Segmenter: class {
  segment(text) { return __graphemes(text).map((segment) => ({ segment })); }
} };";
const ENTRY: &str = "import { render } from './index.js';
globalThis.draw = (source) => JSON.stringify(render(source));";

thread_local! {
    // ^ A QuickJS runtime stays on its thread; the TUI draws on one, so it loads once.
    static ENGINE: Option<Context> = engine().ok();
}

fn engine() -> rquickjs::Result<Context> {
    let runtime = Runtime::new()?;
    let mut resolver = BuiltinResolver::default();
    let mut loader = BuiltinLoader::default();
    for (name, source) in MODULES {
        resolver.add_module(name);
        loader.add_module(name, source);
    }
    runtime.set_loader(resolver, loader);
    let context = Context::full(&runtime)?;
    context.with(|ctx| {
        let graphemes = Function::new(ctx.clone(), |text: String| -> Vec<String> {
            text.graphemes(true).map(str::to_string).collect()
        })?;
        ctx.globals().set("__graphemes", graphemes)?;
        ctx.eval::<(), _>(SEGMENTER)?;
        Module::evaluate(ctx.clone(), "entry", ENTRY)?.finish::<()>()
    })?;
    Ok(context)
}

/// `source` drawn; none for a diagram type the renderer does not draw, a source in which nothing
/// parsed, or one it fails on. The source is a string handed to the renderer, never run as code.
/// A renderer failure is a thrown JavaScript error, not a Rust panic, so the caller's thread needs
/// no guard.
pub fn render(source: &str) -> Option<Art> {
    ENGINE.with(|engine| {
        engine.as_ref()?.with(|ctx| {
            let json = ctx
                .globals()
                .get::<_, Function>("draw")
                .and_then(|draw| draw.call::<_, String>((source,)));
            if json.is_err() {
                // ^ A thrown error stays pending in the context until it is taken.
                ctx.catch();
            }
            serde_json::from_str::<Option<Art>>(&json.ok()?).ok()?
        })
    })
}
