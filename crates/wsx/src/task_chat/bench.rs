//! The frame time of the chat screen on a long chat. Run by hand, it prints the median and the
//! slowest tenth of each case:
//! `cargo nextest run -p wsx --run-ignored only chat_frame_times --no-capture`
//! `WSX_BENCH_LOG=<a chat's log.jsonl>` times a real chat in place of the made-up one.
//!
//! Medians in us (dev build, 40 rounds), before the retained transcript (452913c9) and after it:
//!
//! | frame | made up, 3000 entries | wsx chat, 3064 entries |
//! |---|---|---|
//! | nothing changed | 1120 / 1077 | 1544 / 1501 |
//! | a link moved | 2157 / 1233 | 2573 / 1580 |
//! | the wheel, 3 lines | 1930 / 1253 | 1825 / 1570 |
//! | deep: a link moved | 2176 / 1233 | 2840 / 1546 |
//! | a width change | 2011 / 1261 | 2688 / 1743 |
//! | append: the frame alone | 1615 / 1060 | 1953 / 1185 |
use super::*;
use std::time::Instant;

const ROUNDS: usize = 40;

fn made_up(count: u64) -> String {
    let reply = "## Plan\n\nThe **view** reads `chat_rows` and draws:\n\n- one item for each row\n- a cache for each width\n\n| part | owner |\n|---|---|\n| lines | view |\n| rows | model |\n\n```rust\nfn draw(rows: &[ChatRow]) -> usize { rows.len() }\n```\n\nSee https://example.com/a and #12 for more words that wrap past a narrow pane.";
    (1..=count)
        .map(|id| match id % 2 {
            1 => serde_json::json!({ "unix_ms": 1_700_000_000_000u64 + id * 60_000, "kind": "message", "id": id, "from": "owner", "text": format!("message {id}: what is the state of the work?") }),
            _ => serde_json::json!({ "unix_ms": 1_700_000_000_000u64 + id * 60_000, "kind": "reply", "id": id, "answers": [id - 1], "text": reply }),
        })
        .map(|line| line.to_string() + "\n")
        .collect()
}

fn time(name: &str, mut each: impl FnMut()) {
    let mut took: Vec<u128> = (0..ROUNDS)
        .map(|_| {
            let started = Instant::now();
            each();
            started.elapsed().as_micros()
        })
        .collect();
    took.sort_unstable();
    println!(
        "{name:<34} median {:>8} us   p90 {:>8} us",
        took[ROUNDS / 2],
        took[ROUNDS * 9 / 10]
    );
}

type Screen = ratatui::Terminal<ratatui::backend::TestBackend>;

#[test]
#[ignore = "a timing, run by hand"]
fn chat_frame_times() {
    let tmp = tempfile::tempdir().unwrap();
    let main = tmp.path().join("repo");
    std::fs::create_dir_all(&main).unwrap();
    // SAFETY: nextest runs this test in its own process; nothing else reads the environment.
    unsafe { std::env::set_var("WSX_HOME", tmp.path()) };
    let dir = ChatDir::open_as(&store::project_id("demo", &main), "bench").unwrap();
    let log = match std::env::var("WSX_BENCH_LOG") {
        Ok(path) => std::fs::read_to_string(path).unwrap(),
        Err(_) => made_up(3000),
    };
    std::fs::write(dir.path.join("log.jsonl"), &log).unwrap();
    let mut chat = ChatScreen::new("demo".into(), main, Some("bench".into()));
    let started = Instant::now();
    while !chat.loaded {
        assert!(started.elapsed() < Duration::from_secs(60), "no read");
        chat.poll(Due::default());
        std::thread::sleep(Duration::from_millis(2));
    }
    println!(
        "read: {} us, {} entries, {} rows",
        started.elapsed().as_micros(),
        log.lines().count(),
        chat.rows.len()
    );
    let areas = crate::chat_areas::Areas::default();
    areas.composer_lines.set(5);
    areas.window_margin.set(40);
    areas.page_entries.set(40);
    let mut width = 100u16;
    let mut screen: Screen =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 40)).unwrap();
    let draw = |screen: &mut Screen, chat: &ChatScreen| {
        areas.urls.borrow_mut().clear();
        screen
            .draw(|frame| crate::ui::task_chat::render(frame, frame.area(), chat, &areas))
            .unwrap();
    };
    let started = Instant::now();
    draw(&mut screen, &chat);
    println!("first frame: {} us", started.elapsed().as_micros());
    time("frame, nothing changed", || draw(&mut screen, &chat));
    let links = chat.links();
    println!("links: {}", links.len());
    if links.len() > 1 {
        let (a, b) = (links[0].clone(), links[links.len() - 1].clone());
        let mut flip = false;
        time("frame after a link moved", || {
            flip = !flip;
            let at = if flip { &a } else { &b };
            chat.link = Some((at.0, at.1));
            draw(&mut screen, &chat);
        });
        chat.link = None;
    }
    time("frame after the wheel, 3 lines", || {
        chat.scroll_by(3);
        draw(&mut screen, &chat);
    });
    chat.scroll = 0;
    // ^ Scrolled to the oldest row read, every row read is laid out.
    chat.scroll_by(1_000_000);
    draw(&mut screen, &chat);
    let (mut flip, a, b) = (false, links.first().cloned(), links.last().cloned());
    if let (Some(a), Some(b)) = (a, b) {
        time("deep: frame after a link moved", || {
            flip = !flip;
            let at = if flip { &a } else { &b };
            chat.link = Some((at.0, at.1));
            draw(&mut screen, &chat);
        });
        chat.link = None;
    }
    time("deep: frame after the wheel", || {
        chat.scroll_by(-3);
        draw(&mut screen, &chat);
        chat.scroll_by(3);
    });
    chat.scroll = 0;
    time("frame after a width change", || {
        width = if width == 100 { 99 } else { 100 };
        screen.backend_mut().resize(width, 40);
        screen
            .resize(ratatui::layout::Rect::new(0, 0, width, 40))
            .unwrap();
        draw(&mut screen, &chat);
    });
    let mut next = 10_000_000u64;
    let mut frame_us = Vec::new();
    time("append: read, then the frame", || {
        next += 1;
        let line = serde_json::json!({ "unix_ms": 1_800_000_000_000u64 + next, "kind": "message", "id": next, "from": "owner", "text": "one more" });
        dir.append(serde_json::from_value(line).unwrap()).unwrap();
        chat.stamp = None;
        chat.read_now = true;
        let started = Instant::now();
        while chat.rows.last().and_then(|row| row.id) != Some(next) {
            assert!(started.elapsed() < Duration::from_secs(20), "no read");
            chat.poll(Due::default());
        }
        let drawn = Instant::now();
        draw(&mut screen, &chat);
        frame_us.push(drawn.elapsed().as_micros());
    });
    frame_us.sort_unstable();
    println!(
        "append: the frame alone          median {:>8} us",
        frame_us[frame_us.len() / 2]
    );
}
