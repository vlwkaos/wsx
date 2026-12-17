# Saved formats

A change to a format wsx saves may never stop a part of wsx from opening a file an older wsx wrote. This holds for every saved file: the chat folders, the task folders, wsxd's state, the workspace cache, the config, the routines.

## The rows

`wsx_core::saved::Saved` is one saved file: its owner's folder and name, `sample()` (the file as the current code writes it, every field and every enum variant filled), `open()` (the owner's own reader, or a strict twin where the real reader falls back to a default) and how it is written. Each owner names its rows in one place (`task::chat_saved`, `task::task_saved`, `cache::saved`, `config::global::saved`, `routine::saved`, `wsx-daemon/src/saved.rs`), and a file is written through its row (`Saved::write`).

An owner that has several files lists them once: `ChatDir::files` gives each file of a chat folder with a `ChatFileKind`. A migration walks that list with a `match` on the kind and no wildcard, so a new kind of file does not compile until the migration says what it does with it.

## The corpus

`crates/<crate>/tests/saved/` holds one folder per shape ever saved:

| Folder | What it is |
|---|---|
| `current` | the samples as committed; `saved_golden` fails when a sample differs |
| `<short commit of main>` | the old `current`, kept when a shape changed |
| `legacy` | shapes older than this corpus, written by hand with synthetic data (no personal data: the repository is public) |

wsx deploys main on every land, so the files on a disk come from the last deploy, not the last release; the corpus is therefore moved per change, not per release.

When `saved_golden` fails (`the saved shape of <file> changed`), run `scripts/saved-shape.sh`: it copies `current` to `tests/saved/<short commit of main>/` and writes `current` again. Then each owner's test (`saved_folders`, `saved_chat_folder`, `saved_state`) opens every folder with the current readers after the owner's migration, and fails on the first file that does not open. Fix that with a migration that walks the owner's file list, or a tolerant read (an `alias`, a default), and never by deleting the old folder.

## Which reads drop a field and which refuse

| Read | On a field that no longer parses |
|---|---|
| chat `state.json`, `turn.json`, task `task.json` (`saved::tolerant`) | drops the field with a note on stderr; `next_id`, `id`, `project_id`, `state` and `revision` stay strict |
| global config (`saved::tolerant_toml`) | drops the key with a warning; `RETIRED` keys go without one |
| wsxd `state.json` | refuses: the backup is read, a bad primary is kept as `.corrupt.<ms>`. A session dropped silently is a lost session |
| routines | refuses and names the file: a dropped routine is a lost schedule |
| chat logs, task logs | a line that does not parse is skipped by the readers; the row's `open` is strict, so a fixture line that stops parsing fails |

## What is not a row yet

`saved_coverage` lists every place that writes a whole file other than through a row, with the reason. A new write site fails there until it has a row (sample, fixture, test) or a listed reason. The typed files still without a row are the accounts' and project's small files in `task/store.rs`, the media index, memory and skill records, a private copy's record, a routine run's `result.json` and the web server's `devices.json`.
