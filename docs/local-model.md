# Local model endpoint

How wsx uses a local model as a fallback agent. wsx uses it with no entry to add: it is the built-in stand-in that answers the owner while the lead waits for a usage limit ([tasks.md](tasks.md) "Agents", "Local floor"). Nothing here edits your Pi or wsx config.

## Endpoint

Serving and model management belong to projk, not wsx. wsx starts no server and installs no login job. `projk serve` will give the stable endpoint; until it exists, the endpoint is whatever serves on the URL below. Today that is kaos serve's `llama-server` with LFM3-1.7B Q8_0 and the `lfm3-coding` add-on.

| Setting | Value today |
|---|---|
| Base URL | `http://127.0.0.1:8090` (OpenAI-compatible, `/v1`) |
| API key file | `~/.local/state/local-model/api-key` (mode 600) |
| Model id | `lfm3-coding` (a LoRA add-on of `lfm3-1.7b`, served by the same server and endpoint; `LOCAL_MODEL_ID` overrides) |
| Needs from the server | tool calls (`llama-server --jinja`), thinking off (`--reasoning off`, or `reasoning_effort: "none"` per request), a context window of at least 32768 |

The endpoint is healthy when `/health` answers, `/v1/models` lists a model with the key and answers 401 without it. A sleeping `llama-server` answers `/health` and loads the model on the next call. Other URL or key file: set `LOCAL_MODEL_URL` and `LOCAL_MODEL_KEY_FILE`.

## Set up another device

Step 1 is `wsx local-model` (`--json` too): it checks this device's setup and says, step by step, what is there and what is missing, with the one thing to do for each missing part. It starts no server, installs nothing and never prints the key. It runs from a terminal, not from an agent's task.

| Step | Fails (exit 1) or warns |
|---|---|
| settings in use: URL, key file, model id, each `default` or the env var that set it | |
| key file: present, non-empty, mode 600 | missing or empty fails; another mode warns |
| `/health` answers 200 | fails |
| `/v1/models` with the key lists the model id | fails; it names the ids the server lists, and `LOCAL_MODEL_ID` picks one |
| `/v1/models` without the key answers 401 | warns |
| context window (`/props`, only when the server says it) of at least 32768 | warns |
| Pi on `PATH` | fails: the floor runs through Pi |
| an own `llama-wsx` provider in `~/.pi/agent/models.json` | warns: it wins over the floor and wsx does not check it |

The exit status is 1 when the floor would not answer. Then serve a model that has the needs above, put its key in the key file, and run the command again.

## Chats on the floor

The floor is in the registry (`task::local::registry`: the global `[[agents]]` plus the floor `local-model`, which an entry with the same adapter and model replaces). New chat lists it as an Agent with no entry added, and `chat new --agent local-model` opens a chat on it. It runs on this Mac, so a chat on it may be **Private** too (`chats::create`). Its `may` is `answer` only, so a private chat on the floor answers, recalls and asks, but cannot read: `chat read`, `chat ledger` and `task list` are refused. An `[[agents]]` entry of yours for the same model replaces the floor and passes what its `may` lists. The list shows the floor while its endpoint is down. Every launch on the floor's own provider asks the endpoint first (`floor::add_provider`, one answer kept 15 s; each request waits up to 10 s, so a model slow to list its models once passes): a chat's own turn, a worker, a review, the lead's fallback and the stand-in all use that one check. When it does not answer, the launch fails at once with the reason, for example `the local model does not answer at http://127.0.0.1:8090: /v1/models gave no answer in 10 s`. The other reasons are a missing key file, `/health` down or not 200, a `/v1/models` status other than 200, and a model that is not listed. A chat's failed start then logs `stopped` and pushes the reason and the retry time once; the stand-in's note says the same reason while the lead waits for a limit. A launch on an entry of yours that points elsewhere, or on your own `llama-wsx` provider, is not checked.

**What a chat on it is told.** An agent that may do nothing but answer, recall and ask (its `may` lists no other capability, as the floor's) is not given the lead's instructions, which a small model follows literally: it planned tool calls from the ledger until its context was full and never answered. It gets `chat_runner::answer_instructions`: its model id, `answer_first` (the rules kaos measured for the stand-in, one text for both: answer first, the owner's language, at most 4 lines, a task's state only as a ledger line says it, tools only when asked to look at or change files) and, in a private chat, where it writes. Its user text is `stand_in_prompt`: ledger lines, the notes cut to 4 KiB with "NOT SHOWN: the rest of the notes.", the last exchanges, then "Answer this question first, in its language:" and the owner's message last. A resumed conversation gets the ledger and the question only. Its conversation starts afresh past 16384 tokens, half of its window. A turn whose last model message called a tool has no answer: the chat says "the local model ended without an answer", never the model's planning line.

## Own entry (optional)

The built-in floor needs none of this: wsx writes the `llama-wsx` provider into each launch's Pi folder from the endpoint above, unless your `~/.pi/agent/models.json` already has one, and counts the floor only while the endpoint answers. Add the entries below to use the model as a worker's or the lead's fallback (`may`), to load the lean runner, or to change the jobs it fills; an entry or list of yours wins over the floor.

Add a provider to `~/.pi/agent/models.json` (wsx copies only this file into each Pi launch). `baseUrl` and the key file path are the endpoint settings above:

```json
"llama-wsx": {
  "baseUrl": "http://127.0.0.1:8090/v1",
  "api": "openai-completions",
  "apiKey": "!cat /Users/<you>/.local/state/local-model/api-key",
  "models": [{
    "id": "lfm3-coding", "name": "LFM3 coding (wsx local)", "reasoning": false,
    "input": ["text"], "contextWindow": 32768, "maxTokens": 2048,
    "compat": { "supportsStore": false, "maxTokensField": "max_tokens" }
  }]
}
```

Add an agent to `config-v2.toml`, then set it as the `stand_in` role in Settings > Models, or in `[roles]` ([web-client-tasks.md](web-client-tasks.md) "Models"):

```toml
[[agents]]
name = "lfm3-local"
command = ["pi"]
adapter = "pi"
model = "llama-wsx/lfm3-coding"
# The lean runner (pygmalion's runner/): loaded as Pi's -e, it gates Pi's file tools by the policy file wsx
# writes for each launch (docs/tasks.md "Pi adapter"). Without this line the entry is a plain Pi.
extension = "/Users/<you>/.pi/agent/git/github.com/vlwkaos/pygmalion/runner/index.ts"
```

The runner needs Pi on `PATH` and no setup beyond that path: wsx hands it `PYGMALION_POLICY` and `PYGMALION_POLICY_SHA256` itself. When it refuses a tool call, the task's log shows `runner denied write <path>: <reason>` as progress.

