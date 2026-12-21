//! The adapters' own read loops over streams recorded from the real CLIs
//! (`crates/wsx/tests/fixtures/agent-streams`, made by `scripts/record-agent-streams.py`): what
//! a turn's `TurnResult` holds is judged against what the CLI really sent, not against a fake's
//! idea of it. ref: docs/tasks.md "Agent stream recordings"

use super::agent::{turn_text, AgentLine, Block, TurnResult};
use wsx_core::workspace::says_nothing;

fn recording(adapter: &str, name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/agent-streams/{adapter}/{name}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The lines the host would get, and the turn's one result.
fn run(adapter: &str, name: &str, cost_base: u64) -> (Vec<AgentLine>, TurnResult) {
    let stream = recording(adapter, name);
    let mut lines = Vec::new();
    let keep = |line| {
        lines.push(line);
        true
    };
    match adapter {
        "claude" => super::claude::read_stream(stream.as_slice(), cost_base, |_| (), keep),
        "opencode" => {
            super::opencode::read_stream(stream.as_slice(), cost_base, "deepseek-v4.1-flash", keep)
        }
        _ => super::pi::read_stream(stream.as_slice(), cost_base, keep),
    }
    .expect("a recorded stream reads");
    let mut results = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| matches!(line, AgentLine::Result(_)));
    let (at, _) = results.next().expect("the recording has a result");
    assert!(results.next().is_none(), "one turn, one result");
    assert_eq!(at, lines.len() - 1, "the result ends the turn");
    let Some(AgentLine::Result(result)) = lines.pop() else {
        unreachable!()
    };
    (lines, *result)
}

/// Token counts and cost: input, output, cache read, cache write, micro USD.
fn counts(result: &TurnResult) -> (u64, u64, u64, u64, u64) {
    let usage = &result.usage;
    (
        usage.input_tokens,
        usage.output_tokens,
        usage.cache_read_tokens,
        usage.cache_creation_tokens,
        usage.cost_micro_usd,
    )
}

#[test]
fn claude_plain_turn() {
    let (lines, result) = run("claude", "plain", 0);
    assert!(matches!(lines.first(), Some(AgentLine::Init(id)) if !id.is_empty()));
    assert!(lines
        .iter()
        .any(|line| matches!(line, AgentLine::Progress { said: true, text } if text == "Hello from the fixture.")));
    assert!(!result.is_error && result.subtype == "success" && result.limit.is_none());
    assert_eq!(result.text, "Hello from the fixture.");
    assert_eq!(counts(&result), (2, 11, 11384, 7198, 1559));
    assert_eq!(result.usage.session_cost_micro_usd, 1559);
    assert_eq!(result.usage.context_tokens, 2 + 11384 + 7198);
    assert_eq!(result.usage.model, "claude-haiku-5-5");
    assert_eq!((result.usage.calls, result.usage.duration_ms), (1, 1653));
    assert!(!result.answers_nothing());
}

#[test]
fn claude_reply_leaves_out_the_progress_line_before_a_tool_call() {
    // ^ The turn said "one", used Bash, then "two": "one" is progress, logged as its own line.
    let (lines, result) = run("claude", "text-tool-text", 0);
    assert_eq!(result.text, "two");
    assert!(lines
        .iter()
        .any(|line| matches!(line, AgentLine::Progress { said: true, text } if text == "one")));
    assert_eq!(counts(&result), (4, 77, 29989, 9346, 2208));
    // ^ Two calls: the text and tool lines of the first share a message id.
    assert_eq!(result.usage.calls, 2);
    assert_eq!(result.usage.context_tokens, 2 + 18605 + 2125);
}

#[test]
fn claude_cost_counts_from_the_sessions_earlier_spend() {
    let (_, result) = run("claude", "text-tool-text", 1000);
    assert_eq!(result.usage.cost_micro_usd, 1208);
    assert_eq!(result.usage.session_cost_micro_usd, 2208);
}

#[test]
fn claude_quiet_turn_has_no_words() {
    let (_, result) = run("claude", "quiet", 0);
    assert!(!result.is_error);
    assert!(says_nothing(&result.text), "{:?}", result.text);
    assert_eq!(result.text, "");
}

#[test]
fn claude_subagent_words_are_no_reply() {
    // ^ The subagent said "ok" (parent_tool_use_id set), and its model call is another context.
    let (_, result) = run("claude", "subagent", 0);
    assert_eq!(
        result.text,
        "The subagent is still running. I'll say \"finished\" when its result comes back."
    );
    assert_eq!(result.usage.calls, 2);
    assert_eq!(result.usage.context_tokens, 2 + 18599 + 2538);
    assert_eq!(result.background, 0);
}

#[test]
fn claude_worker_result_is_the_structured_output() {
    // ^ A worker turn: `--json-schema` makes the model call StructuredOutput; the result carries it.
    let (_, result) = run("claude", "structured", 0);
    assert!(!result.is_error);
    assert_eq!(
        result.structured,
        Some(serde_json::json!({ "status": "done" }))
    );
    assert_eq!(counts(&result), (2, 197, 0, 18677, 3834));
}

#[test]
fn claude_error_result_is_an_error_without_words() {
    let (_, result) = run("claude", "error", 0);
    assert!(result.is_error && result.limit.is_none());
    assert_eq!(result.subtype, "error_max_turns");
    assert_eq!(result.text, "");
    assert_eq!(counts(&result), (2, 77, 11384, 7201, 1593));
    assert!(!result.answers_nothing());
}

#[test]
fn pi_plain_turn() {
    let (lines, result) = run("pi", "plain", 0);
    assert!(lines
        .iter()
        .any(|line| matches!(line, AgentLine::Progress { said: true, .. })));
    assert!(!result.is_error && result.subtype == "success" && result.limit.is_none());
    assert_eq!(result.text, "Hello from the fixture.");
    assert_eq!(counts(&result), (1274, 9, 0, 0, 266));
    assert_eq!(result.usage.context_tokens, 1274);
    assert_eq!(result.usage.model, "gpt-5.6-luna");
    assert_eq!(result.usage.calls, 1);
}

#[test]
fn pi_reply_leaves_out_the_progress_line_before_a_tool_call() {
    // ^ Pi ends the first message "one" with a tool call and the second "two": two message_end events.
    let (lines, result) = run("pi", "text-tool-text", 0);
    assert_eq!(result.text, "two");
    assert!(!result.ends_on_tool, "its last message is the answer");
    assert_eq!(counts(&result), (1478, 36, 1152, 0, 362));
    assert_eq!(result.usage.calls, 2);
    assert_eq!(result.usage.context_tokens, 185 + 1152);
    assert!(lines
        .iter()
        .any(|line| matches!(line, AgentLine::Progress { said: false, text } if text.starts_with("bash echo done"))));
}

#[test]
fn pi_quiet_turn_has_no_words() {
    let (_, result) = run("pi", "quiet", 0);
    assert!(!result.is_error);
    assert!(says_nothing(&result.text), "{:?}", result.text);
}

#[test]
fn pi_provider_refusal_is_an_error_with_a_limit() {
    let (_, result) = run("pi", "error", 0);
    assert!(result.is_error && result.subtype == "error");
    assert!(
        result.text.contains("credit balance is too low"),
        "{}",
        result.text
    );
    // ^ No credit will not return soon: the account counts as limited for hours.
    assert!(result.limit.is_some_and(|limit| limit.resets_at.is_some()));
}

#[test]
fn opencode_plain_turn() {
    let (lines, result) = run("opencode", "plain", 0);
    assert!(
        matches!(lines.first(), Some(AgentLine::Init(id)) if id == "ses_00000000000000000000000001")
    );
    assert!(lines
        .iter()
        .any(|line| matches!(line, AgentLine::Progress { said: true, text } if text == "Hello from the fixture.")));
    assert!(!result.is_error && result.subtype == "success" && result.limit.is_none());
    assert_eq!(result.text, "Hello from the fixture.");
    assert_eq!(counts(&result), (14814, 13, 2432, 0, 0));
    assert_eq!(result.usage.context_tokens, 14814 + 2432);
    assert_eq!(result.usage.model, "deepseek-v4.1-flash");
    assert_eq!(result.usage.adapter, "opencode");
    assert_eq!(result.usage.calls, 1);
    assert!(!result.answers_nothing());
}

#[test]
fn opencode_reply_leaves_out_the_progress_line_before_a_tool_call() {
    let (lines, result) = run("opencode", "text-tool-text", 0);
    assert_eq!(result.text, "two");
    assert!(
        !result.ends_on_tool,
        "its last step stopped after the answer"
    );
    assert_eq!(counts(&result), (15098, 27, 19584, 0, 0));
    assert_eq!(result.usage.calls, 2);
    assert_eq!(result.usage.context_tokens, 273 + 17152);
    assert!(lines.iter().any(
        |line| matches!(line, AgentLine::Progress { said: false, text } if text == "bash echo done")
    ));
}

#[test]
fn opencode_quiet_turn_has_no_words() {
    let stream = br#"{"type":"step_start","sessionID":"ses_1","part":{"type":"step-start"}}
{"type":"step_finish","sessionID":"ses_1","part":{"type":"step-finish","reason":"stop","cost":0,"tokens":{"input":10,"output":0,"reasoning":0,"cache":{"read":0,"write":0}}}}
"#;
    let mut lines = Vec::new();
    super::opencode::read_stream(stream.as_slice(), 0, "deepseek-v4.1-flash", |line| {
        lines.push(line);
        true
    })
    .unwrap();
    let Some(AgentLine::Result(result)) = lines.pop() else {
        panic!("a result");
    };
    assert!(!result.is_error);
    assert!(says_nothing(&result.text), "{:?}", result.text);
}

#[test]
fn opencode_provider_refusal_is_an_error_with_a_limit() {
    let (_, result) = run("opencode", "error", 0);
    assert!(result.is_error && result.subtype == "error");
    assert!(result.text.contains("Model unavailable"), "{}", result.text);
    assert!(result.limit.is_some_and(|limit| limit.resets_at.is_some()));
}

fn block(text: &str, tool_after: bool) -> Block {
    Block {
        text: text.into(),
        tool_after,
    }
}

#[test]
fn an_answer_before_a_tool_call_stays_in_the_reply() {
    // ^ #206: the answer is written, a tool call follows (the post), then a short closing line.
    let answer = "The gate passes.\n\n- 41 tests\n- none skipped";
    let blocks = [block(answer, true), block("Landed.", false)];
    assert_eq!(
        turn_text(&blocks, String::new()),
        format!("{answer}\n\nLanded.")
    );
    // ^ A single line over the limit is an answer too.
    let long = "x".repeat(201);
    assert_eq!(
        turn_text(&[block(&long, true), block("Done.", false)], String::new()),
        format!("{long}\n\nDone.")
    );
}

#[test]
fn progress_lines_before_markers_leave_the_reply() {
    // ^ #572: a progress line, then two answers, each opened by its marker.
    let blocks = [
        block("Reading both messages.", true),
        block(
            "> message 7\nFirst answer.\n\n> message 9\nSecond answer.",
            false,
        ),
    ];
    assert_eq!(
        turn_text(&blocks, String::new()),
        "> message 7\nFirst answer.\n\n> message 9\nSecond answer."
    );
    // ^ A line that holds a marker is the reply's, also before a tool call.
    let marked = [block("> message 7", true), block("First answer.", false)];
    assert_eq!(
        turn_text(&marked, String::new()),
        "> message 7\n\nFirst answer."
    );
}

#[test]
fn the_progress_line_of_this_capture_is_not_the_reply() {
    let blocks = [
        block(
            "Three blank lines before def store; trimming to two, then committing.",
            true,
        ),
        block("I committed the two FLUX files as befcf1e.", false),
    ];
    assert_eq!(
        turn_text(&blocks, String::new()),
        "I committed the two FLUX files as befcf1e."
    );
    // ^ Only progress lines: the last one is the reply; `-` and empty blocks are no words.
    assert_eq!(
        turn_text(
            &[block("Looking.", true), block("Still looking.", true)],
            String::new()
        ),
        "Still looking."
    );
    assert_eq!(
        turn_text(&[block("Looking.", true), block("-", false)], String::new()),
        ""
    );
    assert_eq!(turn_text(&[], "from the result".into()), "from the result");
}
