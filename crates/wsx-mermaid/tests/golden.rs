//! The drawings are the ones `lovely-mermaid` makes under node (`golden.mjs` wrote them).
use serde_json::Value;

fn blocks() -> Vec<Value> {
    serde_json::from_str(include_str!("golden.json")).unwrap()
}

#[test]
fn draws_as_under_node() {
    for block in blocks() {
        let source = block["source"].as_str().unwrap();
        let drawn = wsx_mermaid::render(source).map(|art| {
            let plain: Vec<String> = art
                .rows
                .iter()
                .map(|row| row.iter().map(|span| span.text.as_str()).collect())
                .collect();
            serde_json::json!({ "plain": plain, "warnings": art.warnings })
        });
        assert_eq!(drawn.unwrap_or(Value::Null), block["art"], "{source}");
    }
}

/// A message's block can be anything. None may end the process or spoil the next drawing.
#[test]
fn any_source_ends() {
    let deep = format!("mindmap\n{}", {
        (1..2000)
            .map(|depth| format!("{}n\n", " ".repeat(depth)))
            .collect::<String>()
    });
    let wide: String = (0..600)
        .map(|n| format!("  n{n} --> n{}\n", n + 1))
        .collect();
    for source in [
        deep,
        format!("flowchart TD\n{wide}"),
        format!("flowchart LR\n  a[{}] --> b", "x".repeat(100_000)),
        "flowchart TD\n  a[\u{0}\u{1b}[31m] --> b".into(),
        "'); globalThis.draw = null; ('".into(),
        String::new(),
    ] {
        wsx_mermaid::render(&source);
    }
    assert!(wsx_mermaid::render("flowchart TD\n  a --> b").is_some());
}
