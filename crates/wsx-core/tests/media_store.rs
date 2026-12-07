//! The media store is shared by processes (`wsx web serve` and the TUI): no add and no
//! cleanup pass may lose another process's files.
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};
use wsx_core::media_store::{Limits, Media};

const ADDS: usize = 40;
const ROOT: &str = "WSX_TEST_MEDIA_ROOT";
const TAG: &str = "WSX_TEST_MEDIA_TAG";

fn add(media: &Media, text: &str) -> String {
    let mut upload = media.begin().unwrap();
    upload.write(text.as_bytes()).unwrap();
    media.finish(upload, "note.txt").unwrap().hash
}

/// One of the two adding processes: this test binary run again with `ROOT` set.
#[test]
fn another_process_adds_files() {
    let (Ok(root), Ok(tag)) = (std::env::var(ROOT), std::env::var(TAG)) else {
        return;
    };
    let root = PathBuf::from(root);
    while !root.join("go").exists() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let media = Media::open(&root, Limits::default()).unwrap();
    let hashes: Vec<String> = (0..ADDS)
        .map(|number| add(&media, &format!("{tag} {number}")))
        .collect();
    fs::write(root.join(&tag), hashes.join("\n")).unwrap();
}

fn aged(path: &Path) {
    fs::write(path, "left behind").unwrap();
    let past = SystemTime::now() - Duration::from_secs(2 * 3600);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(past)
        .unwrap();
}

#[test]
fn two_processes_add_files_while_a_cleanup_runs_and_none_is_lost() {
    let root = std::env::temp_dir().join(format!("wsx-media-shared-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    // The long-lived one, as the web server's: open before the others write.
    let server = Media::open(&root, Limits::default()).unwrap();
    let dir = root.join("media");
    // A file being received across every pass, one a copy's maker has not listed yet, and one
    // a dead process left.
    let mut slow = server.begin().unwrap();
    slow.write(b"the first half, ").unwrap();
    fs::write(dir.join("0000.pdf.md"), "being made").unwrap();
    aged(&dir.join("upload-dead.part"));

    let mut children: Vec<_> = ["one", "two"]
        .into_iter()
        .map(|tag| {
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "another_process_adds_files"])
                .env(ROOT, &root)
                .env(TAG, tag)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    fs::write(root.join("go"), "").unwrap();
    let mut own = Vec::new();
    while children
        .iter_mut()
        .any(|child| child.try_wait().unwrap().is_none())
    {
        server.sweep();
        if own.len() < ADDS {
            own.push(add(&server, &format!("server {}", own.len())));
        }
    }
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    server.sweep();
    slow.write(b"then the rest").unwrap();
    own.push(server.finish(slow, "slow.txt").unwrap().hash);

    for tag in ["one", "two"] {
        let theirs = fs::read_to_string(root.join(tag)).unwrap();
        assert_eq!(theirs.lines().count(), ADDS);
        own.extend(theirs.lines().map(str::to_owned));
    }
    for hash in &own {
        let entry = server.by_hash(hash).expect("listed");
        assert!(server.path(&entry).is_file(), "{hash} lost its file");
    }
    assert!(dir.join("0000.pdf.md").is_file());
    assert!(!dir.join("upload-dead.part").exists());

    // An index that cannot be read takes no file with it.
    fs::write(dir.join("index.json"), "not json").unwrap();
    aged(&dir.join("old.txt"));
    server.sweep();
    assert!(Media::open(&root, Limits::default()).is_ok());
    assert!(dir.join("old.txt").is_file());
    let mut upload = server.begin().unwrap();
    upload.write(b"more").unwrap();
    assert!(server.finish(upload, "more.txt").is_err());
    let _ = fs::remove_dir_all(&root);
}
