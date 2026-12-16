# Skill routing (t653)

wsx, not each agent's guess, picks the owner's skills for each workflow step. A step's prompt says
what to do; wsx appends the skills and why. No LLM call: BM25 over the skills' own text, the one
ranker of `wsx memory`.

## Why

A step that names `/backpressure` broke every task when the skill went (`missing_skills`). No UI task
ran `/ui-view-standards` because no step named it. Both are the same defect: the name lives in prompt text.

## Parts (`wsx-core/src/task/skills.rs`; the host only calls it)

| Part | Rule |
|---|---|
| **Index** | Scanned from `<skills>/*/SKILL.md` at each routing call (about 70 small files; nothing to refresh or go stale). A skill is `name`, `description`, and `globs`: extensions (`.tsx`) and path globs the description writes. |
| **Work kind** | Each path of `--files` and the diff (`changed_paths(copy, base, HEAD)`; `docs/` is skipped) gives a kind by one table: `.tsx .css .html` or a dir `ui web views components pages tui` → `ui` (words `ui view layout screen`); a dir `tests`, a stem `*_test`, `tests`, `*.spec` → `test` (`tests verification regression scenarios`). `ui` comes before `test`. Languages have no kind: BM25 on "rust" finds `rust-release`, not a standard. |
| **Stage** | From the step name, else its prompt: context, plan, build, review, memo, other. One small word list, no skill names. |
| **Pick** | Query = the stage's words (an unknown stage: its prompt); kind words at build and review only. BM25 on `name + description` keeps a skill at 0.2 of the best possible score and 0.7 of the best skill's; an extension a description writes (`.tsx`) takes a path that ends so. A skill whose description names another picked skill (`simplify` → `vet`) is left out. At most 3, ties by name. Each pick keeps its reason: the matched terms. |
| **Pin** | `owner:<name>` in an old prompt stays a pin and replaces the stage's picks. A pin the index lacks is dropped with a notice. Never a refusal. |
| **Flow** | At a clean land (revision ≤ 1), per kind and stage, one `fact` of the project's memory `skill-flow-<kinds>-<stage>`, a line per landing `t<id> name@digest ...`: the skills read in that stage (`skills_read`, which each adapter reports), last 5 landings. A skill in 2+ lines joins the picks even when its text misses. |
| **Renamed / removed** | `digest` is a hash of the description's words. A flow name the index lacks resolves to the skill with the same digest; none → dropped, one notice in the task log. |

```mermaid
flowchart LR
  F[--files + diff paths] --> K[work kind words]
  S[step name + prompt] --> G[stage]
  K & G --> Q[query] --> R[BM25 on index + flow bonus] --> P[picks + why]
  P --> T[step_text: Skills for this step ...]
  P --> L[task log line]
  P --> V[review proof: reviewed]
  Land[landed] --> W[skill-flow fact]
  W --> R
```

## Seams in the code

- `host.rs step_text()` (shared by the Claude and Pi adapters) calls `skills::route` and appends
  `Skills for this step, read each SKILL.md first: <link>/<name>/SKILL.md (why)`. Paths, not `/name`: every adapter reads files.
- `TaskRecord` gets `skills: Vec<StepSkills{step, picked, kinds, read}>` (serde default; `kinds` is the key the step was routed with, which its flow is saved under; a `Pick` has `own`: named by the step or of its stage); the same note is added to a rotated conversation. `reviewed` is proved by an own skill read at any step, or any picked skill read during the review step; a kind or flow pick read at build proves nothing. `review_skills()` returns own picks only.
- `settle_landed` writes the flow. `missing_skills` in `new.rs`, `workflow.rs` and its test go; `claude.rs`
  keeps `skill_names`/`skill_read` for the link and the proof.
- Project skills (`wsx_core::skill`, docs/skills.md): `Index::with_project` joins the folder `skills-plugin/project-skills`; a pick of one has `Pick.project` and `note` names its path in that folder; the host counts a pick, a read and a failed use (`skill_use`, `skills_failed`) and sweeps at a land.
- Not touched: `instructions.rs`, `docs/tasks.md` (other tasks; the lines are in the memo).

## Tests (model and one seam)

`wsx-core/tests/skill_routing.rs`: the index (a folder with no `SKILL.md` is no skill), files → skills (ui at review, not at memo; `.tsx` by extension), a pin to a missing skill left out with a notice, a flow written by clean landings and read back, a renamed skill still resolving, a removed one dropped. `wsx/tests/task_workflow.rs`: the host log says the picks and why, and a missing name no longer refuses `task new`.

## Proof: three real tasks

Run on the owner's 75 skills with the files and diff paths of each task, steps named `context plan build review memo`
(no skill in any prompt), no flows yet. Each pick: `skill [why]`.

| Task | Kinds | context · plan · memo | build | review |
|---|---|---|---|---|
| #641 Home rows (web + TUI ui, docs) | ui, test | recall · develop · memo | develop; **ui-view-standards** [ui, view, layout]; write-test | vet; **ui-view-standards**; write-test |
| #645 stale removal (Rust core + one test) | test | recall · develop · memo | develop; write-test [tests, verification, scenarios] | vet; write-test |
| #651 tests (daemon, cache, `tests/**`) | test | recall · develop · memo | develop; write-test | vet; write-test |

#641 got ui-view-standards at build and review with no step naming it; #645 got none, since no path is a view. `write-test`
follows any path under `tests/` or `tests.rs`, also an incidental one: the cost of a deterministic rule, and a flow that
landed cleanly without it would not remove it (flows only add). Calibrated with `CUTOFF 0.2`, `RELATIVE 0.7`: at 0.25 `write-test` fell out.
