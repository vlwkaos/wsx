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
| **Work kind** | Each path of `--files` and the diff (`changed_paths(copy, base, HEAD)`) gives kind words by one table: `.tsx .css .html`, dirs `ui web views` → `ui view layout screen`; `tests/`, `*_test.*` → `test`; `.rs` → `rust`; `.ts .js` → `typescript`; `.md docs/` → `docs`. |
| **Stage** | From the step name, else its prompt: context, plan, build, review, memo, other. One small word list, no skill names. |
| **Pick** | Query = stage words + step prompt (every stage) and kind words (build and review only). Rank the index by BM25 on `name + description`, plus a glob hit on a path. Keep skills at or over `CUTOFF` of the score bound, at most 3, ties by name. Each pick keeps its reason: the matched terms or glob. |
| **Pin** | `owner:<name>` in an old prompt stays a pin. A pin the index lacks is matched by the name's words; none → dropped with a notice. Never a refusal. |
| **Flow** | At land, per kind and stage, one `fact` of the project's memory `skill-flow-<kind>-<stage>` (source `wsx:land`): the skills read per step (`skills_read`, which each adapter already reports), last 5 landings, each marked clean or not. Clean = landed at its first revision. A skill in 2+ clean lines gets a bonus to its score and joins the picks even when its text misses. |
| **Renamed / removed** | A flow line keeps the skill's name and its description tokens. A name the index lacks is resolved to the skill whose description is Jaccard ≥ 0.9 of it (the memory's duplicate rule); none → dropped, one notice line in the task log. |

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
- `TaskRecord` gets `skills: Vec<StepSkills{step, picked, read}>` (serde default). `review_skills()` and
  `host.rs` `reviewed` read the review step's picks, not the prompt text.
- `settle_landed` writes the flow. `missing_skills` in `new.rs`, `workflow.rs` and its test go; `claude.rs`
  keeps `skill_names`/`skill_read` for the link and the proof.
- Not touched: `instructions.rs`, `docs/tasks.md` (other tasks; the lines are in the memo).

## Tests (model and one seam)

1. Index: frontmatter, globs, a folder with no `SKILL.md` skipped.
2. Routing: files → skills (`web/**` → ui at review, not at memo; `.rs` core → no ui), cutoff, cap, tie order.
3. A renamed skill (same description, new name) still resolves in picks and in a flow; a removed one drops with a notice.
4. Integration (`task_workflow.rs`): `task new` with a pin to a missing skill creates the task.

## Proof: three real tasks (filled by the build from the routing's own output)

| Task | Files and diff | Expected picks |
|---|---|---|
| #641 Home rows | `crates/wsx-web/web/home.js`, `crates/wsx/src/ui/home.rs`, docs | plan: develop; build: develop, ui-view-standards; review: vet, ui-view-standards; memo: memo |
| #645 Rust core | `crates/wsx-core/src/{stale,fs_util}.rs`, `tests/stale*.rs` | develop; vet; memo; no ui skill |
| #651 tests | `crates/*/tests/**`, `plugins.rs`, `cache/**` | build: develop, write-test; review: vet, write-test |

The build replaces "Expected" with the output and the matched terms, or fixes the table, whichever is wrong.
