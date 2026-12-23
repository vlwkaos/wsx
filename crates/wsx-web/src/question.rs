//! What a blocked agent asks, and the keys that answer it (docs/web-client-chat.md "Answering").
//! ^ wsxd knows that an agent is blocked, not what it asks. The question is the dialog
//! the agent drew, so this is the one place of the web server that reads a pane's
//! screen. No provider dialog is modelled here: the page shows the rows and sends keys.
use crate::{
    chat::{call, Fault, Outcome},
    devices::hex,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;
use wsx_core::{
    integration::memory::{Item, ToolStatus},
    runtime::{self, Client, KeyCode, KeyEvent, PaneId, Request, Response},
};

const MAX_ROWS: usize = 24;
const MAX_BYTES: usize = 4096;
const MAX_ROW_CHARS: usize = 240;
const MAX_LABEL_CHARS: usize = 120;
const MAX_TEXT_CHARS: usize = 2000;

/// The end of the pane's screen as plain text: at most 24 rows and 4 KiB, without
/// control characters, without empty rows at either end.
fn screen(client: &Client, pane: PaneId) -> Outcome<Vec<String>> {
    let frame = match call(
        client,
        &Request::View {
            pane_ids: vec![pane],
        },
    )? {
        Response::View { mut frames, .. } => frames.pop(),
        _ => None,
    }
    .ok_or_else(|| Fault::protocol("the terminal frame is unavailable"))?;
    let mut rows: Vec<String> = frame
        .cells
        .chunks(usize::from(frame.cols).max(1))
        .map(|row| {
            let text: String = row
                .iter()
                .flat_map(|cell| cell.symbol.chars())
                .filter(|character| !character.is_control())
                .take(MAX_ROW_CHARS)
                .collect();
            text.trim_end().to_owned()
        })
        .collect();
    while rows.last().is_some_and(String::is_empty) {
        rows.pop();
    }
    let mut rows = rows.split_off(rows.len().saturating_sub(MAX_ROWS));
    while rows.iter().map(|row| row.len() + 1).sum::<usize>() > MAX_BYTES {
        rows.remove(0);
    }
    let first = rows.iter().position(|row| !row.is_empty()).unwrap_or(0);
    Ok(rows.split_off(first))
}

/// The last `count` rows of the screen, for a hold the chat cannot name
/// (docs/web-client-chat.md "Timeline"). `None` when the screen cannot be read.
pub fn tail(client: &Client, pane: PaneId, count: usize) -> Option<Vec<String>> {
    let mut rows = screen(client, pane).ok()?;
    // ^ Claude draws its editor between two borders with a footer under it: the rows above
    // the editor say what holds it. A screen without that box is taken from its end.
    let border = |row: &String| {
        let row = row.trim();
        row.chars().count() >= 8 && row.chars().all(|character| matches!(character, '─' | '━'))
    };
    let borders: Vec<usize> = (0..rows.len())
        .filter(|&index| border(&rows[index]))
        .collect();
    if let [.., top, bottom] = borders[..] {
        if rows[top + 1..bottom]
            .first()
            .is_some_and(|row| row.trim_start().starts_with('❯'))
        {
            rows.truncate(top);
            while rows.last().is_some_and(|row| row.trim().is_empty()) {
                rows.pop();
            }
        }
    }
    Some(rows.split_off(rows.len().saturating_sub(count)))
}

fn stamp_of(rows: &[String]) -> String {
    hex(&Sha256::digest(rows.join("\n"))[..16])
}

/// A hash of the screen as a question would show it now. `None` when it cannot be read.
pub fn stamp(client: &Client, pane: PaneId) -> Option<String> {
    screen(client, pane).ok().map(|rows| stamp_of(&rows))
}

/// One generic rule for numbered dialogs: a row that starts, after a box edge and an
/// optional cursor mark, with `1.` to `9.` and a label. Only the last list that counts
/// up from 1 is taken, so a numbered list in the agent's earlier text is not offered.
fn options(rows: &[String]) -> Vec<QuestionOption> {
    listed(rows)
        .into_iter()
        .map(|(_, key, label)| {
            let (checked, label) = checkbox(&label);
            QuestionOption {
                key: key.to_string(),
                label: label.to_owned(),
                checked,
            }
        })
        .collect()
}

/// A row with its box edge and cursor mark taken off the front.
fn unmarked(row: &str) -> &str {
    row.trim_start_matches(|character: char| {
        character.is_whitespace() || "│┃|❯›>▶▸●◉→*".contains(character)
    })
}

/// A multi-select option's box (`[ ] Apple`, `[✔] Apple`): whether it is checked, and the
/// label without it. `None` for an option without a box.
fn checkbox(label: &str) -> (Option<bool>, &str) {
    for (mark, checked) in [
        ("[ ] ", false),
        ("[✔] ", true),
        ("[✓] ", true),
        ("[x] ", true),
        ("[X] ", true),
    ] {
        if let Some(rest) = label.strip_prefix(mark) {
            return (Some(checked), rest.trim_start());
        }
    }
    (None, label)
}

/// How many rows a multi-select dialog's cursor moves to reach its `Submit` row (below the
/// boxed options, unnumbered); negative moves up. `None` when the dialog has no such row or
/// no cursor on the options.
fn submit_moves(rows: &[String]) -> Option<i64> {
    let listed = listed(rows);
    let (last, _, _) = *listed.last()?;
    if !listed
        .iter()
        .any(|(_, _, label)| checkbox(label).0.is_some())
    {
        return None;
    }
    let submit = (last + 1..rows.len()).find(|&index| unmarked(&rows[index]).trim() == "Submit")?;
    let stops: Vec<usize> = listed
        .iter()
        .map(|(index, _, _)| *index)
        .chain([submit])
        .collect();
    let cursor = stops.iter().position(|&index| {
        rows[index]
            .trim_start()
            .trim_start_matches(['│', '┃', '|'])
            .trim_start()
            .starts_with('❯')
    })?;
    Some(stops.len() as i64 - 1 - cursor as i64)
}

/// The rows of the last list that counts up from 1: screen index, number and label.
fn listed(rows: &[String]) -> Vec<(usize, u32, String)> {
    let numbered = |row: &String| -> Option<(u32, String)> {
        let text = unmarked(row);
        let mut characters = text.chars();
        let key = characters.next()?.to_digit(10).filter(|key| *key >= 1)?;
        let rest = characters.as_str().strip_prefix('.')?;
        let label: String = rest
            .trim_end_matches(|character: char| {
                character.is_whitespace() || "│┃|".contains(character)
            })
            .trim()
            .chars()
            .take(MAX_LABEL_CHARS)
            .collect();
        (rest.starts_with(' ') && !label.is_empty()).then_some((key, label))
    };
    let found: Vec<(usize, u32, String)> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| numbered(row).map(|(key, label)| (index, key, label)))
        .collect();
    let Some(start) = found.iter().rposition(|(_, key, _)| *key == 1) else {
        return Vec::new();
    };
    found
        .into_iter()
        .skip(start)
        .zip(1..)
        .take_while(|((_, key, _), expected)| key == expected)
        .map(|(row, _)| row)
        .collect()
}

/// The timeline's `question`: the dialog rows, the choices found in them, and the tool
/// call that waits, when the saved conversation ends with one.
/// The timeline's `question`.
#[derive(Serialize, TS)]
pub struct Question {
    stamp: String,
    options: Vec<QuestionOption>,
    /// A multi-select dialog: its options are boxes a number toggles, and `submit` sends them.
    submit: bool,
    screen: Vec<String>,
    request: Option<QuestionRequest>,
}

#[derive(Serialize, TS)]
struct QuestionOption {
    key: String,
    label: String,
    /// A multi-select option's box, checked or not; absent on a plain choice.
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    checked: Option<bool>,
}

#[derive(Serialize, TS)]
struct QuestionRequest {
    name: String,
    title: String,
}

pub fn view(client: &Client, pane: PaneId, last: Option<&Item>) -> Option<Question> {
    let rows = screen(client, pane).ok()?;
    let request = last
        .and_then(|item| item.tool.as_ref())
        .filter(|tool| tool.status == ToolStatus::Running)
        .map(|tool| QuestionRequest {
            name: tool.name.clone(),
            title: tool.title.clone(),
        });
    Some(Question {
        stamp: stamp_of(&rows),
        options: options(&rows),
        submit: submit_moves(&rows).is_some(),
        screen: rows,
        request,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    stamp: String,
    key: String,
    #[serde(default)]
    text: Option<String>,
}

enum Keys {
    Key(KeyEvent),
    /// Typed text, then Enter, as one write.
    Bytes(Vec<u8>),
    /// A multi-select dialog's Submit: the cursor goes to its row, then Enter.
    Submit,
}

impl Answer {
    /// One plain key press, no modifiers.
    fn key_event(code: KeyCode, text: &str) -> KeyEvent {
        KeyEvent {
            code,
            text: text.to_owned(),
            shift: false,
            control: false,
            alt: false,
            super_key: false,
            repeat: false,
        }
    }

    fn keys(&self) -> Outcome<Keys> {
        let invalid = || {
            Fault::new(
                400,
                "invalid_answer",
                "key must be 1 to 9, enter, escape, up, down, tab, submit, or text with at most 2000 characters",
            )
        };
        let key = Self::key_event;
        if (self.key == "text") != self.text.is_some() {
            return Err(invalid());
        }
        Ok(match self.key.as_str() {
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                Keys::Key(key(KeyCode::Text, &self.key))
            }
            "enter" => Keys::Key(key(KeyCode::Enter, "")),
            "escape" => Keys::Key(key(KeyCode::Escape, "")),
            "up" => Keys::Key(key(KeyCode::Up, "")),
            "down" => Keys::Key(key(KeyCode::Down, "")),
            "tab" => Keys::Key(key(KeyCode::Tab, "")),
            "submit" => Keys::Submit,
            "text" => {
                // One line: a control character could be a key nobody chose.
                let text: String = self
                    .text
                    .as_deref()
                    .unwrap_or_default()
                    .chars()
                    .filter(|character| !character.is_control())
                    .collect();
                let text = text.trim();
                if text.is_empty() || text.chars().count() > MAX_TEXT_CHARS {
                    return Err(invalid());
                }
                Keys::Bytes(format!("{text}\r").into_bytes())
            }
            _ => return Err(invalid()),
        })
    }
}

/// Send one answer to a blocked agent's pane. The caller checked the grant, the
/// capability and that the agent is blocked.
/// ^ The lease comes first, so nobody else types between the check of the stamp and the
/// write. It takes the pane from a terminal or a wsx window that holds it: answering is
/// the person's own action, and the displaced controller says that control moved.
/// `POST api/chat/<session>/answer`.
#[derive(Serialize, TS)]
pub struct Sent {
    sent: bool,
}

pub fn answer(client: &Client, pane: PaneId, answer: &Answer) -> Outcome<Sent> {
    let keys = answer.keys()?;
    with_lease(client, pane, |client_id| {
        let rows = screen(client, pane)?;
        if stamp_of(&rows) != answer.stamp {
            return Err(Fault::new(
                409,
                "question_changed",
                "the question changed; read it again",
            ));
        }
        let press = |key: KeyEvent| {
            call(
                client,
                &Request::TerminalKey {
                    pane_id: pane,
                    client_id,
                    key,
                },
            )
        };
        match keys {
            Keys::Key(key) => press(key)?,
            Keys::Bytes(bytes) => call(
                client,
                &Request::TerminalInput {
                    pane_id: pane,
                    client_id,
                    bytes,
                },
            )?,
            // ^ Read from the screen the stamp names: every arrow lands where it was counted.
            Keys::Submit => {
                let moves = submit_moves(&rows).ok_or_else(|| {
                    Fault::new(409, "no_submit", "the question has no Submit to send")
                })?;
                let arrow = if moves < 0 {
                    KeyCode::Up
                } else {
                    KeyCode::Down
                };
                for _ in 0..moves.unsigned_abs() {
                    press(Answer::key_event(arrow, ""))?;
                }
                press(Answer::key_event(KeyCode::Enter, ""))?
            }
        };
        Ok(Sent { sent: true })
    })
}

/// Take the pane's lease for one person's action, run `act` with it, then let it go. It
/// takes the pane from a terminal or a wsx window that holds it.
pub fn with_lease<T>(
    client: &Client,
    pane: PaneId,
    act: impl FnOnce(u64) -> Outcome<T>,
) -> Outcome<T> {
    let client_id = runtime::new_client_id();
    match client.call(&Request::TerminalAcquire {
        pane_id: pane,
        client_id,
        takeover: true,
    }) {
        Ok(Response::Ack { .. }) => {}
        Ok(Response::Error(error)) => {
            return Err(Fault::new(
                409,
                "daemon_refused",
                format!("{}: {}", error.code, error.message),
            ))
        }
        Ok(_) => return Err(Fault::protocol("unexpected lease response")),
        Err(error) => {
            return Err(Fault::new(
                503,
                "daemon_unavailable",
                format!("wsxd is not reachable: {error}"),
            ))
        }
    }
    let done = act(client_id);
    let _ = client.call(&Request::TerminalRelease {
        pane_id: pane,
        client_id,
    });
    done
}
