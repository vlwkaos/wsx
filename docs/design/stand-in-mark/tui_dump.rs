    /// Not a check: the pictures of docs/design/stand-in-mark. Appended by hand to `task_chat.rs`'s tests, run with
    /// `DUMP=<file> cargo test -p wsx --bin wsx dump_stand_in_screens -- --ignored`, never committed there. It draws
    /// the chat pane through the real `ui::task_chat::render` on a `TestBackend` and writes each cell (symbol, colors,
    /// modifiers) as JSON for `tui-render.mjs`.
    #[test]
    #[ignore]
    fn dump_stand_in_screens() {
        use ratatui::{backend::TestBackend, Terminal};
        let base: u64 = 1_765_000_000_000;
        let min = |m: u64| base + m * 60_000;
        let model = serde_json::json!({ "model": "lfm3-1.7b" });
        let limited = vec![
            serde_json::json!({ "unix_ms": min(0), "kind": "reply", "id": 10, "answers": [], "text": "The deploy is queued behind the home rows." }),
            serde_json::json!({ "unix_ms": min(20), "kind": "limit", "until": "14:00", "agent": "claude", "stand_in": true }),
            serde_json::json!({ "unix_ms": min(25), "kind": "message", "id": 13, "from": "owner", "text": "which model is answering?" }),
            serde_json::json!({ "unix_ms": min(26), "kind": "reply", "id": 14, "answers": [13], "provisional": "Lfm", "usage": model, "text": "I am a small local model standing in while Claude is limited. I cannot start tasks or read files. The lead reads your message when it returns." }),
            serde_json::json!({ "unix_ms": min(80), "kind": "message", "id": 15, "from": "owner", "text": "any news on the deploy?", "quote": 10, "thread": "reply-10" }),
            serde_json::json!({ "unix_ms": min(81), "kind": "reply", "id": 16, "answers": [15], "thread": "reply-10", "provisional": "Lfm", "usage": model, "text": "I do not know: the last note says it is queued." }),
            serde_json::json!({ "unix_ms": min(110), "kind": "message", "id": 17, "from": "owner", "text": "and the web tests?" }),
        ];
        let mut back = limited.clone();
        back.extend([
            serde_json::json!({ "unix_ms": min(150), "kind": "limit", "agent": "claude" }),
            serde_json::json!({ "unix_ms": min(151), "kind": "reply", "id": 18, "answers": [13, 17], "usage": {}, "text": "Both answered: the stand-in was a small local model; the deploy is queued and the web tests are green." }),
            serde_json::json!({ "unix_ms": min(152), "kind": "reply", "id": 19, "answers": [15], "thread": "reply-10", "usage": {}, "text": "The deploy goes live next." }),
        ]);
        let mut out = Vec::new();
        for (name, thread, lines) in [
            ("limit-main", None, &limited),
            ("limit-thread", Some("reply-10"), &limited),
            ("back-main", None, &back),
            ("back-thread", Some("reply-10"), &back),
        ] {
            let log: Vec<ChatEntry> = lines
                .iter()
                .map(|line| serde_json::from_value(line.clone()).unwrap())
                .collect();
            for (width, height) in [(81u16, 40u16), (60, 30)] {
                let refs: Vec<&ChatEntry> = log.iter().collect();
                let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
                chat.name = "Rowan".into();
                chat.loaded = true;
                chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Rowan" });
                chat.paused_until = wsx_core::task::chat::paused_until(&log);
                chat.limit_line = wsx_core::task::chat::limit_line(&log, "Rowan");
                chat.thread = thread.map(String::from);
                chat.show_rows();
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                let areas = crate::chat_areas::Areas::default();
                terminal
                    .draw(|frame| crate::ui::task_chat::render(frame, frame.area(), &chat, &areas))
                    .unwrap();
                let buffer = terminal.backend().buffer();
                let cells: Vec<serde_json::Value> = (0..height)
                    .map(|y| {
                        (0..width)
                            .map(|x| {
                                let cell = &buffer[(x, y)];
                                serde_json::json!([cell.symbol(), format!("{:?}", cell.fg), format!("{:?}", cell.bg), format!("{:?}", cell.modifier)])
                            })
                            .collect()
                    })
                    .collect();
                out.push(serde_json::json!({ "name": format!("{name}-{width}x{height}"), "rows": cells }));
            }
        }
        std::fs::write(std::env::var("DUMP").unwrap(), serde_json::to_string(&out).unwrap()).unwrap();
    }
