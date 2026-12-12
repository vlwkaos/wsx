# Local model endpoint

How wsx uses a local model as a fallback agent. wsx uses it with no entry to add: it is the built-in stand-in that answers the owner while the lead waits for a usage limit ([tasks.md](tasks.md) "Agents", "Local floor"). Nothing here edits your Pi or wsx config.

## Endpoint

Serving and model management belong to projk, not wsx. wsx starts no server and installs no login job. `projk serve` will give the stable endpoint; until it exists, the endpoint is whatever serves on the URL below. Today that is projk's `llama-server` with LFM3-1.7B Q8_0.

| Setting | Value today |
|---|---|
| Base URL | `http://127.0.0.1:8090` (OpenAI-compatible, `/v1`) |
| API key file | `~/.local/state/local-model/api-key` (mode 600) |
| Model id | `lfm3-1.7b` |
| Needs from the server | tool calls (`llama-server --jinja`), thinking off (`--reasoning off`, or `reasoning_effort: "none"` per request), a context window of at least 32768 |

The endpoint is healthy when `/health` answers, `/v1/models` lists a model with the key and answers 401 without it. A sleeping `llama-server` answers `/health` and loads the model on the next call. Other URL or key file: set `LOCAL_MODEL_URL` and `LOCAL_MODEL_KEY_FILE`.

## Chats on the floor

The floor is in the registry (`task::local::registry`: the global `[[agents]]` plus the floor `local-model`, which an entry with the same adapter and model replaces). New chat lists it as an Agent with no entry added, and `chat new --agent local-model` opens a chat on it. It runs on this Mac, so a chat on it may be **Private** too (`chats::create`). Its `may` is `answer` only, so a private chat on the floor answers, recalls and asks, but cannot read: `chat read`, `chat ledger` and `task list` are refused. An `[[agents]]` entry of yours for the same model replaces the floor and passes what its `may` lists. The list shows the floor while its endpoint is down; a turn on it then fails (the stand-in alone checks the endpoint first).

## Own entry (optional)

The built-in floor needs none of this: wsx writes the `llama-wsx` provider into each launch's Pi folder from the endpoint above, unless your `~/.pi/agent/models.json` already has one, and counts the floor only while the endpoint answers. Add the entries below to use the model as a worker's or the lead's fallback (`may`), to load the lean runner, or to change the jobs it fills; an entry or list of yours wins over the floor.

Add a provider to `~/.pi/agent/models.json` (wsx copies only this file into each Pi launch). `baseUrl` and the key file path are the endpoint settings above:

```json
"llama-wsx": {
  "baseUrl": "http://127.0.0.1:8090/v1",
  "api": "openai-completions",
  "apiKey": "!cat /Users/<you>/.local/state/local-model/api-key",
  "models": [{
    "id": "lfm3-1.7b", "name": "LFM3 1.7B Q8_0 (wsx local)", "reasoning": false,
    "input": ["text"], "contextWindow": 32768, "maxTokens": 2048,
    "compat": { "supportsStore": false, "maxTokensField": "max_tokens" }
  }]
}
```

Add an agent to `config-v2.toml`, then list its name in `tasks.chats.standIns`, the stand-ins ([tasks.md](tasks.md) "Registry"):

```toml
[[agents]]
name = "lfm3-local"
command = ["pi"]
adapter = "pi"
model = "llama-wsx/lfm3-1.7b"
# The lean runner (pygmalion's runner/): loaded as Pi's -e, it gates Pi's file tools by the policy file wsx
# writes for each launch (docs/tasks.md "Pi adapter"). Without this line the entry is a plain Pi.
extension = "/Users/<you>/.pi/agent/git/github.com/vlwkaos/pygmalion/runner/index.ts"
```

The runner needs Pi on `PATH` and no setup beyond that path: wsx hands it `PYGMALION_POLICY` and `PYGMALION_POLICY_SHA256` itself. When it refuses a tool call, the task's log shows `runner denied write <path>: <reason>` as progress.

