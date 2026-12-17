//! The chat's view state: where a thread opens, what its head is, what a drag selects. Each test
//! reads the layout and the anchor the frame keeps, not the words of a screen.
use super::tests::{drawn, short_chat};
use super::*;
use crate::ui::chat_head::Head;
use wsx_core::task::chat::{chat_rows, Names};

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
            status: String::new(),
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
        assert_eq!(
            lines[0].to_string(),
            "Fix it",
            "{opens:?}: the head is first"
        );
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

/// A drag copies the words under it, a row to a line and none of the indent; the frame it began on
/// stays while rows come; a key lets go of it, and a press that did not move is a click.
#[test]
fn a_drag_selects_on_its_own_frame_and_copies_only_words() {
    let (mut chat, mut log) = short_chat(30);
    let areas = areas();
    drawn(&chat, &areas);
    let shown = areas.messages.get();
    let rows = usize::from(shown.height);
    let at = |row: u16, col: u16| areas.message_cell(shown.x + col, shown.y + row).unwrap();
    let (line, col) = at(2, 0);
    chat.press(areas.first.get(), rows, line, col);
    let (line, col) = at(6, 30);
    chat.drag(line, col);
    chat.release(Some((line, col)));
    let text = chat.copied.take().expect("a drag copies");
    assert!(
        text.lines().count() >= 3,
        "a line for each row it crossed, less blank ones at its ends"
    );
    assert!(text.contains("message"), "{text:?}");
    assert!(
        text.lines().all(|line| !line.starts_with(' ')),
        "no indent is copied: {text:?}"
    );
    assert!(chat
        .notice
        .as_ref()
        .is_some_and(|(words, _)| words.starts_with("Copied ")
            && words.ends_with("Esc removes the highlight")));
    // ^ Rows that come while it is lit change nothing in its frame.
    let held = chat.select.as_ref().unwrap().paint();
    log.push(
        serde_json::from_value(serde_json::json!({ "unix_ms": 999, "kind": "message",
            "id": 99, "from": "owner", "text": "a newer message" }))
        .unwrap(),
    );
    let refs: Vec<&ChatEntry> = log.iter().collect();
    chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    chat.show_rows();
    areas.clear();
    drawn(&chat, &areas);
    assert_eq!(chat.select.as_ref().unwrap().paint(), held);
    assert_eq!(areas.first.get(), chat.select.as_ref().unwrap().first);
    // ^ Esc lets go of it and goes no further.
    assert!(chat.key(&Action::InputEscape), "the chat stays open");
    assert!(chat.select.is_none());
    // ^ A press that does not move copies nothing.
    chat.press(areas.first.get(), rows, line, col);
    chat.release(Some((line, col)));
    assert!(chat.copied.is_none() && chat.select.is_none());
    // ^ The wheel lets go too.
    chat.press(areas.first.get(), rows, line, col);
    chat.drag(line, col + 3);
    chat.wheel(1);
    assert!(chat.select.is_none());
}

/// Scrolled up from the newest, a chip says how many lines are below and takes a click to them.
#[test]
fn a_scrolled_up_chat_shows_a_chip_that_goes_to_the_newest() {
    let (mut chat, _) = short_chat(30);
    let areas = areas();
    drawn(&chat, &areas);
    assert_eq!(areas.newest.get(), ratatui::layout::Rect::default());
    chat.scroll_by(14);
    areas.clear();
    drawn(&chat, &areas);
    let chip = areas.newest.get();
    assert!(chip.width > 0);
    assert_eq!(
        areas.at(chip.x, chip.y),
        Some(crate::chat_areas::Spot::Newest)
    );
    assert_eq!(
        chip.y + 1,
        areas.messages.get().y + areas.messages.get().height
    );
    chat.go_newest();
    areas.clear();
    drawn(&chat, &areas);
    assert_eq!(areas.newest.get(), ratatui::layout::Rect::default());
}

/// A look's picture is drawn right after its paragraph, in the rows `chat.picture_rows` allows,
/// with a caption that is one link to its file; one that was not decoded is the caption alone.
#[test]
fn a_looks_picture_is_cells_after_its_paragraph_and_a_link_to_its_file() {
    let path = "/s/t/7/captures/l170-0.png";
    let (mut chat, _) = short_chat(3);
    chat.all[1].text = format!("words before\n{path}\n\nwords after");
    chat.show_rows();
    let bitmap = crate::picture::Bitmap {
        width: 1280,
        height: 800,
        kept: (64, 40),
        rgb: vec![90; 64 * 40 * 3],
    };
    let text = |chat: &ChatScreen| -> Vec<String> {
        chat.forget_layout();
        chat.wrapped(58)
            .0
            .iter()
            .map(|line| line.to_string())
            .collect()
    };
    let first = |lines: &[String], word: &str| lines.iter().position(|line| line.contains(word));
    // ^ Not decoded: the caption alone, between the two paragraphs.
    let bare = text(&chat);
    let caption = first(&bare, "picture l170-0.png").expect("the caption");
    assert!(
        first(&bare, "words before") < Some(caption) && Some(caption) < first(&bare, "words after")
    );
    assert!(!bare.iter().any(|line| line.contains('▀')));
    assert!(chat
        .links()
        .iter()
        .any(|(.., target)| *target == Target::Look(path.to_string())));
    // ^ Decoded: its rows come before the caption, as many as the setting and the width let it.
    chat.pictures.insert(path.into(), Arc::new(bitmap));
    chat.picture_rows.set(6);
    let drawn = text(&chat);
    let rows: Vec<usize> = (0..drawn.len())
        .filter(|at| drawn[*at].contains('▀'))
        .collect();
    assert_eq!(rows.len(), 6, "{drawn:?}");
    assert_eq!(
        rows.last().map(|last| last + 1),
        first(&drawn, "picture l170-0.png")
    );
    assert!(first(&drawn, "words before") < rows.first().copied());
    chat.picture_rows.set(3);
    assert_eq!(
        text(&chat).iter().filter(|line| line.contains('▀')).count(),
        3,
        "the setting changes the layout"
    );
}

/// A look's picture in a page paged in above the window is still drawn after the window is read
/// again, and one whose row is gone is dropped.
#[test]
fn a_paged_in_looks_picture_survives_the_next_read() {
    let path = "/s/t/7/captures/l170-0.png";
    let (mut chat, _) = short_chat(3);
    let bitmap = Arc::new(crate::picture::Bitmap {
        width: 8,
        height: 4,
        kept: (8, 4),
        rgb: vec![90; 8 * 4 * 3],
    });
    let mut row = chat.all[0].clone();
    row.key = "older".into();
    row.unix_ms = 1;
    row.text = format!("before\n{path}");
    let page = View {
        rows: vec![row],
        oldest: Some(1),
        pictures: HashMap::from([(path.to_string(), bitmap)]),
        ..View::default()
    };
    chat.older.from = Some(100);
    assert!(chat.add_older(Ok(page)));
    assert!(
        chat.pictures.contains_key(path),
        "the page's picture is kept"
    );
    // ^ The window's own read knows only its rows' pictures.
    let read = Read {
        searched: String::new(),
        around: None,
        status: None,
        deploying: None,
        view: Some((
            Stamp::new(),
            Ok(View {
                rows: chat.all[1..].to_vec(),
                ..View::default()
            }),
        )),
    };
    chat.apply(read);
    assert!(chat.pictures.contains_key(path), "the next read keeps it");
    // ^ Rows that left the chat take their pictures along.
    chat.all.retain(|row| row.key != "older");
    chat.add_pictures(HashMap::new());
    assert!(chat.pictures.is_empty());
}

/// A thread's head is read from its task's own folder: the ledger's size cap drops every recent
/// row when ten landed tasks carry long reports, and the thread still has its head.
#[test]
fn a_thread_gets_its_head_from_its_task_folder_whatever_the_ledgers_size() {
    use wsx_core::task::store::{self, TaskDir, RECORD_FILE, RESULT_FILE};
    let tmp = tempfile::tempdir().unwrap();
    let main = tmp.path().join("repo");
    std::fs::create_dir_all(&main).unwrap();
    // SAFETY: nextest runs this test in its own process; nothing else reads the environment.
    unsafe { std::env::set_var("WSX_HOME", tmp.path()) };
    let project_id = store::project_id("demo", &main);
    let long = |word: &str| format!("{word} {}", "words ".repeat(60));
    let mut ids = Vec::new();
    for n in 1..=10 {
        let dir = TaskDir::allocate(&project_id).unwrap();
        let record = serde_json::json!({
            "id": dir.id, "project": "demo", "project_id": project_id, "project_path": main,
            "default_branch": "main", "base": "abc", "branch": format!("wsx/t{n}"),
            "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "sonnet",
            "effort": "high", "checks": [], "agent_session": null, "state": "landed",
            "revision": 1, "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": n,
            "title": format!("Task {n}"),
        });
        let result = serde_json::json!({ "result": {
            "status": "done", "summary": "done",
            "changed": [long("changed one"), long("changed two"), long("changed three")],
            "evidence": [{ "check": long("a check"), "proof": "cargo nextest run" }],
            "left_open": [long("open one"), long("open two")],
        }});
        std::fs::write(dir.file(RECORD_FILE), record.to_string()).unwrap();
        std::fs::write(dir.file(RESULT_FILE), result.to_string()).unwrap();
        ids.push(dir.id);
    }
    let window = Window::new(Some(""), None, None);
    let view = read("demo", &project_id, &main, None, &window, &ids).unwrap();
    assert_eq!(view.heads.len(), 10, "every task asked for has its head");
    let head = &view.heads[&u64::from(ids[9])];
    assert_eq!(head.title, "Task 10");
    assert_eq!(head.muted, "sonnet high");
    assert_eq!((head.changed.len(), head.left_open.len()), (3, 2));
    // ^ And the thread shows it.
    let (mut chat, _) = short_chat(3);
    let root = chat.all[0].key.clone();
    chat.all[0].tasks = vec![wsx_core::task::chat::TaskChip {
        id: ids[9],
        title: "Task 10".into(),
        word: wsx_core::task::needs::Word::Live,
    }];
    chat.open_thread(Some(root));
    assert_eq!(chat.head_tasks(), [ids[9]]);
    assert!(chat.head().is_none(), "no read yet");
    chat.set_heads(view.heads);
    assert_eq!(chat.head().map(|head| head.id), Some(u64::from(ids[9])));
}
