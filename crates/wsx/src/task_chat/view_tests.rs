//! The chat's view state: where a thread opens, what its head is, what a drag selects. Each test
//! reads the layout and the anchor the frame keeps, not the words of a screen.
use super::tests::{drawn, short_chat};
use super::*;
use crate::ui::chat_head::Head;

fn areas() -> crate::chat_areas::Areas {
    let areas = crate::chat_areas::Areas::default();
    areas.composer_lines.set(5);
    areas.window_margin.set(40);
    areas
}

/// A thread of 30 messages whose root says where it opens, with the head of its task.
fn thread_chat(opens: Opens) -> ChatScreen {
    let (mut chat, _) = short_chat(30);
    let root = chat.all[0].key.clone();
    chat.all[0].opens = Some(opens);
    chat.all[0].tasks = vec![TaskChip {
        id: 7,
        title: "Fix it".into(),
        word: needs::Word::Live,
    }];
    for row in chat.all.iter_mut().skip(1) {
        row.thread = Some(root.clone());
    }
    chat.set_heads(HashMap::from([(
        7,
        Head {
            id: 7,
            title: "Fix it".into(),
            state: "landed".into(),
            muted: "claude · sonnet".into(),
            changed: vec!["The thread opens on its head".into()],
            proof: vec!["cargo nextest run".into()],
            left_open: Vec::new(),
        },
    )]));
    chat.open_thread(Some(root));
    chat
}

/// A landed task's thread opens at its head, the top of the log; one that is still going, and
/// one that asks, open at the newest line. The head is the first lines of the first row either way.
#[test]
fn a_thread_opens_where_its_task_state_says() {
    let areas = areas();
    for (opens, top) in [(Opens::Top, true), (Opens::End, false), (Opens::Ask, false)] {
        let chat = thread_chat(opens);
        drawn(&chat, &areas);
        let lines = chat.wrapped(58).0;
        assert_eq!(lines[0].to_string(), "Fix it", "{opens:?}: the head is first");
        assert_eq!(
            chat.drawn.get() > 0,
            top,
            "{opens:?}: opens at the top only for a task that ended"
        );
        if top {
            assert_eq!(chat.drawn.get(), chat.max_scroll.get());
        }
    }
}

/// The head is lines above the first row's own, which are the same lines under it.
#[test]
fn a_head_sits_above_the_first_rows_lines() {
    let areas = areas();
    let with = thread_chat(Opens::End);
    drawn(&with, &areas);
    let mut without = thread_chat(Opens::End);
    without.set_heads(HashMap::new());
    drawn(&without, &areas);
    let (with, without) = (with.wrapped(58).0, without.wrapped(58).0);
    let head = with.len() - without.len();
    assert!(head >= 5, "the head has its title, state, parts and rule");
    assert_eq!(with[head].to_string(), without[0].to_string());
}
