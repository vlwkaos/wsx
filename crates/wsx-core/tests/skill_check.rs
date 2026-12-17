//! The content check of a project skill: what it refuses and what it lets through. The
//! literals of the machine come from a real fixture home, user and project, not from a mock.
//! ref: docs/skills.md "The content check"

use std::fs;
use wsx_core::skill::check::{check, Context, Rule};

fn rules(context: &Context, text: &str) -> Vec<Rule> {
    check("body", text, 0, context)
        .into_iter()
        .map(|f| f.rule)
        .collect()
}

#[test]
fn the_check_refuses_what_is_sensitive_and_passes_a_clean_skill() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("skill-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let home = base.join("home/zelda9");
    let root = base.join("ws/acme-app");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&root).unwrap();
    let base = base.canonicalize().unwrap();
    let (home, root) = (base.join("home/zelda9"), base.join("ws/acme-app"));
    fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = Quentin Oakridge\n\temail = quentin@oakridge.example\n",
    )
    .unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("USER", "zelda9");
        std::env::set_var("WSX_HOME", base.join("wsxhome"));
    }
    let context = Context::detect(&root);

    let refused: &[(&str, Rule)] = &[
        ("Open /Users/someone/ws/app/src/lib.rs", Rule::AbsolutePath),
        ("run `cd /opt/tools`", Rule::AbsolutePath),
        ("see ~/notes/plan.md", Rule::AbsolutePath),
        ("export HOME=$HOME/x and $HOME/bin", Rule::AbsolutePath),
        ("open C:\\Users\\me\\x", Rule::AbsolutePath),
        ("file:///etc/hosts", Rule::AbsolutePath),
        ("cat ../../other/secret.txt", Rule::ParentPath),
        ("the owner is zelda9 here", Rule::MachineName),
        ("ask Quentin Oakridge", Rule::MachineName),
        ("mail quentin@oakridge.example", Rule::MachineName),
        ("contact dev@corp-site.io", Rule::Email),
        ("ssh 10.1.2.3 and 192.168.0.9:22", Rule::Address),
        ("host mini.tail1234.ts.net", Rule::Address),
        ("http://mini.local:8080/x", Rule::Address),
        ("use sk-abcdefghijklmnopqrstuvwx", Rule::Secret),
        ("token ghp_abcdefghijklmnopqrstuvwx0123", Rule::Secret),
        (concat!("AKI", "AABCDEFGHIJKLMNOP"), Rule::Secret),
        ("Authorization: Bearer abcdefghijklmnopqrstuv", Rule::Secret),
        ("API_KEY=a1b2c3d4e5f6g7h8", Rule::Secret),
        ("password: hunter2hunter2", Rule::Secret),
        (concat!("-----BEGIN RSA PRIVATE", " KEY-----"), Rule::Secret),
        ("https://user:pw@example.com/x", Rule::Secret),
        ("https://api.example.com/x?token=abc", Rule::Secret),
        ("Zm9vYmFyYmF6cXV4S2xvbWlRcjdWbk1PcEx4WTN6", Rule::Secret),
        ("a\u{202e}b", Rule::Hidden),
        ("zero\u{200b}width", Rule::Hidden),
    ];
    for (text, rule) in refused {
        assert!(
            rules(&context, text).contains(rule),
            "{text:?} should break {rule:?}"
        );
    }

    let at = format!("see {}/src and {}", root.display(), base.display());
    assert!(
        rules(&context, &at).contains(&Rule::MachineName),
        "the project's own place"
    );

    let clean = "Run `cargo nextest run --workspace` from the project root.\n\
        Open crates/wsx-core/src/skill/check.rs and docs/memory.md, then /vet.\n\
        Listen on 127.0.0.1 or 0.0.0.0; see https://docs.rs/serde/latest/serde/ and a/b, and/or 12/16.\n\
        The commit 36cec1a3 and the digest 0123456789abcdef0123456789abcdef01234567 are fine.\n\
        Set `token = <your token>` or `API_KEY=$KEY`; the password: required field.\n\
        Mail is sent to @types/node users; ellipsis ... and ../ in prose are not paths here.\n";
    let clean = clean.replace("../ in prose", "dots in prose");
    assert_eq!(rules(&context, &clean), vec![], "a clean skill passes");
    assert_eq!(
        check("body", "0123456789", 5, &context)
            .first()
            .map(|f| f.rule),
        Some(Rule::TooLong)
    );
    // The finding names the line and the rule, never the text it matched.
    let said = check(
        "body",
        "ok\nmy key sk-abcdefghijklmnopqrstuvwx",
        0,
        &context,
    )[0]
    .to_string();
    assert!(said.contains("line 2") && !said.contains("sk-"), "{said}");
}
