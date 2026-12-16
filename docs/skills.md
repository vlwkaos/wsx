# Project skills

A workflow that repeats in one project becomes that project's own skill: the lead writes the procedure down once, wsx keeps it (versions, uses, state) and gives it to every task agent and chat of the project. Not a line in a prompt. The owner's own skills (`~/.claude/skills`, `~/.agents/skills`) are never touched, and a project skill never takes the name of one.

The procedure is the skill; the knowledge it needs (rules, facts) stays in [memory](memory.md). A skill names the `wsx memory search` queries it needs and never copies records: a body line that equals a line of an active rule or fact is refused with its slug.

## Store

Not in the repository: `tasks/<project-id>/skills/` of wsx's state, so a skill is private to the machine and cannot be published with the code. A land refuses a commit that adds a project skill folder to the repository (`.claude/skills/*`, `.agents/skills/*`; docs/tasks.md "Looks" for the same land rule on pictures).

```text
skills.jsonl              one line per op: the whole record after it (the fold is the last line per name)
uses.jsonl                one line per pick, read or failed use
versions/<name>/v<N>.md   the SKILL.md text of every version, written once
current/<name>/SKILL.md   the served skills (active and stale): the index; written only by wsx
```

`skills.jsonl` and `uses.jsonl` share one append and lock mechanism with the memory store (`wsx_core::jsonl_log`), one writer under `skills.lock`, owner-only files.

A record: `name` (`a-z`, `0-9`, `-`, at most 64), `state`, `version`, `description` (one line), `memory` (the search queries), `sources`, `reason` (one line: why this version), `replaced_by`, `activated_by`, `digest` (SHA-256 of the current version's file) and `updated`, `since` (unix ms).

## Lifecycle

```mermaid
stateDiagram-v2
  [*] --> draft: propose
  draft --> active: activate
  draft --> retired: retire, or idle for stale_days
  active --> active: revise (version + 1)
  active --> stale: no pick or read for stale_days
  stale --> active: read, or revise
  stale --> retired: stale for stale_days more, or retire
  active --> retired: retire
  retired --> active: restore (was activated)
  retired --> draft: restore (never activated)
```

| Op | What it needs |
|---|---|
| `propose` | `skills.evidence_sources` distinct sources, each `task:<n>` of a task of this project (exists) or `msg:<id>`; a name the owner's skills lack; the content check |
| `activate` | `owner:<message id>`, or `rule:<slug>` of an active memory `rule` whose text names skills (the owner's standing word; the store checks it, no slug is built in). Runs the check again |
| `revise` | one or more sources (the failed task or the owner's correction), a reason, the check; the old version stays |
| `retire` | a reason; `--replaced-by` names another skill of the project |
| `restore` | a retired skill; the check runs again |
| `sweep` | the host, at a land and daily: stale, retire, and `serve` |

Only active and stale skills are in `current/`. A stale one stays served, so a read can bring it back; routing does not pick it.

## Delivery

At each launch of a task or chat of the project the host runs `serve` (the index is rebuilt from the store, every file checked again) and copies `current/` to `skills-plugin/project-skills/` in the task's or chat's folder, next to the link to the owner's skills. The instructions add one sentence with the names: "This project's own skills ... read `<folder>/<name>/SKILL.md`". Every adapter reads files by path, so Claude, Codex and Pi get them the same way; panes of agents started by hand are not served.

Routing (`task::skills`, docs/design/skill-routing/README.md) scans both folders into one index and ranks them with the same words; a pick of a project skill says so (`Pick.project`) and its path is in the project folder. The owner's skill of a name wins over a project skill of the same name. A copy is what the agent reads: the agent may edit its own copy, which changes nothing in the store.

A land refuses a branch whose commits add a file under `.claude/skills/` or `.agents/skills/` (`copy::project_skills_added`, with the refusal of the look pictures): a skill written into the repository would go out with the code around the content check. Skills that were already in the repository stay.

## Evidence and retrospect

`wsx skill evidence` (`wsx_core::skill::evidence`, no model) reads the logs of the project's landed tasks: the commands of each `Bash` line, reduced to `program` or `program subcommand` (no path, flag or argument; reading and glue commands such as `cd`, `sed`, `grep` and `ls` are dropped; a command a task repeats right away counts once; a command every task runs is dropped when the project has more landed tasks than the threshold). A run of 3 to 8 commands that at least `skills.evidence_sources` tasks ran in the same order is a candidate with its `task:<n>` sources; a run inside a longer one that as many tasks ran is left out. Lead turns are not read yet.

The `retrospect` routine (`scripts/retrospect.py`) asks the model once to write a procedure for each real candidate that no existing skill covers (`scripts/retrospect-skills-prompt.md`) and runs `wsx skill propose`, which checks the sources again and the text. It writes drafts only; the lead activates one by the owner's standing rule or asks the owner.

## Commands

`wsx skill <command> [--scope <project id>] [--json]`; the project of the current folder when no scope is given. Exit codes are memory's: 1 not found, 2 refused (the cause is named), 3 store.

| Command | Who |
|---|---|
| `list [--state]`, `get <name> [--version]`, `history <name>`, `evidence`, `check <body-file>` (the check, nothing written) | every agent, also an untrusted one, and the owner |
| `propose`, `revise`, `activate --by`, `retire`, `restore`, `sweep` | the lead, a named chat and the owner, in the agent's own project only. The `skill` capability (`wsx_core::task::policy`): a worker, a reviewer and an untrusted agent have none. Commands run through the host's broker like `wsx memory` |

## Uses

Counted, not guessed, from what the host sees: a `pick` when routing chose the skill for a step, a `read` when the adapter reported that an agent read its `SKILL.md`, a `failed` when a task that read it failed or needed a revision. Only a skill that is served is counted; the owner's skills are ignored. A skill is stale when `max(since, last pick, last read)` is older than `skills.stale_days`.

## The content check

`wsx_core::skill::check`: one pure function over a text and the machine's own literals. It runs on name, description, reason, body and memory queries at every write, again at `activate` and `restore`, and over the whole file each time `current/` is built (`serve`). A skill that fails, or whose file differs from its digest, is taken out of the index (fail closed) and reported. There is no override: the text is reworded.

It refuses: an absolute or home path (`/Users/..`, `/home/..`, any `/a/b`, `~`, `$HOME`, a Windows drive, `file://`); `..` in a path; the project's folder and its parent, wsx's state folder, the home folder, and as whole words the user name, the git `user.name` and `user.email`, the host name; an email address; an IP address (not `127.*`, `0.0.0.0`) or a private host name (`.ts.net`, `.local`, `.lan`, `.internal`); a secret (known prefixes `sk-`, `ghp_`, `github_pat_`, `xox?-`, `AKIA`, JWT, a private key block, `Bearer <token>`, `key|token|secret|password = <value>`, a URL with credentials or a query, a long token of high entropy); hidden or control characters; a body over `skills.body_bytes`. A finding names the field, the line and the rule, never the matched text. Placeholders (`<token>`, `$KEY`), commit ids and digests, `/skill` commands and relative project paths pass.

## Settings

`[skills]` of the global config; no number is built in.

```toml
[skills]
stale_days = 60        # days idle before stale, and as long again before retired; 0 never
body_bytes = 8192      # the most a body holds
evidence_sources = 3   # distinct tasks or lead turns that show a workflow repeats
```
