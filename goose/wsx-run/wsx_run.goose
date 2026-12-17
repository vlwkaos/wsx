// wsx-run: one routine or deploy run. The Goose port of `wsxd __wsx_routine_run`
// (`run_routine_run`, crates/wsx-daemon/src/routine.rs). wsxd starts it with `WSX_RUN_BIN`
// instead of itself, writes a RunSpec as JSON to its stdin, and waits for `result.json` in the
// spec's `dir`. It runs the command in its own process group, keeps bounded `stdout.log` and
// `stderr.log` with the project's secrets redacted, and writes `result.json` last.
// ref: docs/design/goose-rewrite.md "Step 1"
import std;
import os;
import json;
import wsx_os from "../wsx_os";

const SPEC_MAX: i64 = 4 * 1024 * 1024;
const MAX_LOG: i64 = 8 * 1024 * 1024;
const TAIL: i64 = 128 * 1024;
const FINAL_OUTPUT: i64 = 16 * 1024;
const MIN_REDACT: i64 = 8;
const GROUP_GRACE_MS: i64 = 2000;
const CUT: u8[:] = "\n[wsx: middle output cut]\n";
const HEAD_LIMIT: i64 = MAX_LOG - TAIL - 26;

// ---- Redaction (crates/wsx-core/src/secret/redact.rs): `‹NAME›` for each value of
// MIN_REDACT bytes or more, longest first, in the pairs' own arena: a value is a span of the
// arena, since a Goose value is fixed-size and a secret is any length. ----

struct Pair { value: i64, value_len: i64, marker: i64, marker_len: i64 }

// Replace in pending[..limit] (a value that starts there may end past it); the bytes read.
fn scan(pending: u8[:], limit: i64, arena: u8[:], pairs: Pair[:], out: u8[>..]&) -> i64 {
    var at = 0;
    while at < limit {
        var hit = -1;
        if pairs.len > 0 {
            for i in pairs.len {
                let p = pairs[i];
                if p.value_len <= pending.len - at && arena[p.value] == pending[at]
                   && starts_with(pending[at..pending.len], arena[p.value..p.value + p.value_len]) {
                    hit = i;
                    break;
                }
            }
        }
        if hit >= 0 {
            let p = pairs[hit];
            out.append(arena[p.marker..p.marker + p.marker_len]);
            at += p.value_len;
        } else {
            out.push(pending[at]);
            at++;
        }
    }
    return at;
}

// ---- One log: the first part kept, then the last TAIL bytes in a ring. ----

struct Stream { log: i32, head: i64, ring_at: i64, past_head: i64 }

fn place(s: Stream&, ring: u8[>..]&, chunk: u8[:]) {
    let keep = min(chunk.len, HEAD_LIMIT - s.head);
    if keep > 0 {
        wsx_os::wsx_write(s.log, chunk[0..keep]);
        s.head += keep;
    }
    for i in keep..chunk.len {
        ring[s.ring_at] = chunk[i];
        s.ring_at++;
        if s.ring_at == TAIL { s.ring_at = 0; }
    }
    s.past_head += chunk.len - keep;
}

// Redact what has come in and place it. The last `holdback` bytes wait for the next read, so a
// value split across two reads is still found.
fn feed(s: Stream&, ring: u8[>..]&, pending: u8[>..]&, raw: u8[:], arena: u8[:], pairs: Pair[:], all: bool) {
    if pairs.len == 0 {
        place(s, ring, raw);
        return;
    }
    pending.append(raw);
    let holdback = pairs[0].value_len - 1;
    var limit = max(pending.len - holdback, 0);
    if all { limit = pending.len; }
    var out: u8[>..] = [];
    let read = scan(pending, limit, arena, pairs, out);
    let rest = pending.len - read;
    for i in rest { pending[i] = pending[read + i]; }
    while pending.len > rest { pending.pop(); }
    place(s, ring, out);
}

// What the command ended with: the cut marker if the middle went, the tail, a sync.
fn finish_log(s: Stream&, ring: u8[:]) {
    if s.past_head > TAIL { wsx_os::wsx_write(s.log, CUT); }
    let kept = min(s.past_head, TAIL);
    if s.past_head > TAIL {
        wsx_os::wsx_write(s.log, ring[s.ring_at..TAIL]);
        wsx_os::wsx_write(s.log, ring[0..s.ring_at]);
    } else {
        wsx_os::wsx_write(s.log, ring[0..kept]);
    }
    wsx_os::wsx_fsync(s.log);
    wsx_os::wsx_close(s.log);
}

// ---- The result: the last FINAL_OUTPUT bytes of a log as text, with Rust's lossy UTF-8 and
// `trim_end` (Unicode white space). ----

fn is_white(cp: u32) -> bool {
    return (cp >= 9 && cp <= 13) || cp == 32 || cp == 0x85 || cp == 0xA0 || cp == 0x1680
        || (cp >= 0x2000 && cp <= 0x200A) || cp == 0x2028 || cp == 0x2029 || cp == 0x202F
        || cp == 0x205F || cp == 0x3000;
}

fn in_range(b: u8, lo: u8, hi: u8) -> bool { return b >= lo && b <= hi; }

// `String::from_utf8_lossy`: each maximal invalid prefix becomes U+FFFD.
fn lossy(bytes: u8[:], out: u8[>..]&) {
    var i = 0;
    while i < bytes.len {
        let b = bytes[i];
        if b < 0x80 { out.push(b); i++; continue; }
        var need = 0;
        var lo: u8 = 0x80;
        var hi: u8 = 0xBF;
        if in_range(b, 0xC2, 0xDF) { need = 1; }
        else if b == 0xE0 { need = 2; lo = 0xA0; }
        else if in_range(b, 0xE1, 0xEC) || b == 0xEE || b == 0xEF { need = 2; }
        else if b == 0xED { need = 2; hi = 0x9F; }
        else if b == 0xF0 { need = 3; lo = 0x90; }
        else if in_range(b, 0xF1, 0xF3) { need = 3; }
        else if b == 0xF4 { need = 3; hi = 0x8F; }
        var used = 1;
        var good = need > 0;
        var k = 0;
        while good && k < need {
            let at = i + 1 + k;
            if at >= bytes.len { good = false; break; }
            let c = bytes[at];
            let ok = if k == 0 { in_range(c, lo, hi) } else { in_range(c, 0x80, 0xBF) };
            if !ok { good = false; break; }
            used++;
            k++;
        }
        if good {
            out.append(bytes[i..i + used]);
        } else {
            out.append("\xEF\xBF\xBD");
        }
        i += used;
    }
}

fn trim_end(text: u8[>..]&) {
    while text.len > 0 {
        var start = text.len - 1;
        while start > 0 && in_range(text[start], 0x80, 0xBF) { start--; }
        let b = text[start];
        var cp: u32 = b;
        if b >= 0xF0 { cp = ((b as u32) & 7) << 18; }
        else if b >= 0xE0 { cp = ((b as u32) & 15) << 12; }
        else if b >= 0xC0 { cp = ((b as u32) & 31) << 6; }
        if b >= 0xC0 {
            var shift: u32 = 0;
            if b >= 0xF0 { shift = 12; } else if b >= 0xE0 { shift = 6; }
            for j in start + 1..text.len {
                cp = cp | (((text[j] as u32) & 63) << shift);
                if shift >= 6 { shift -= 6; }
            }
        }
        if !is_white(cp) { break; }
        while text.len > start { text.pop(); }
    }
}

fn file_tail(path: u8[:], out: u8[>..]&) {
    let size = wsx_os::wsx_file_size(path);
    var raw: u8[>..] = [];
    read_file(path, max(size - FINAL_OUTPUT, 0), FINAL_OUTPUT, raw);
    lossy(raw, out);
    trim_end(out);
}

// serde_json's string escaping.
fn escape(out: u8[>..]&, text: u8[:]) {
    out.push('"');
    for b in text {
        if b == '"' { out.append("\\\""); }
        else if b == '\\' { out.append("\\\\"); }
        else if b == 8 { out.append("\\b"); }
        else if b == 12 { out.append("\\f"); }
        else if b == 10 { out.append("\\n"); }
        else if b == 13 { out.append("\\r"); }
        else if b == 9 { out.append("\\t"); }
        else if b < 32 {
            out.append("\\u00");
            out.push("0123456789abcdef"[(b >> 4) as i64]);
            out.push("0123456789abcdef"[(b & 15) as i64]);
        } else { out.push(b); }
    }
    out.push('"');
}

// `exit` -1 is none: the command was ended by a signal or never started.
fn write_result(dir: u8[:], exit: i64, spawn_failed: bool, output: u8[:], timed_out: bool) {
    var text: u8[>..] = [];
    text.append("{\"exit_code\":");
    if exit < 0 { text.append("null"); } else { json::format_int(text, exit); }
    text.append(",\"spawn_failed\":");
    if spawn_failed { text.append("true"); } else { text.append("false"); }
    text.append(",\"final_output\":");
    escape(text, output);
    text.append(",\"finished_epoch\":");
    json::format_int(text, wsx_os::wsx_epoch());
    text.append(",\"timed_out\":");
    if timed_out { text.append("true"); } else { text.append("false"); }
    text.push('}');
    var path: u8[>..] = [];
    path.append(dir);
    path.append("/result.json");
    guard wsx_os::wsx_write_atomic(path, text) else { abort("cannot write result.json"); }
}

fn join(dir: u8[:], name: u8[:]) -> u8[>..] {
    var path: u8[>..] = [];
    path.append(dir);
    path.append("/");
    path.append(name);
    return path;
}

// Appends `NAME=value` and a NUL for a [name, value] pair of the spec to env. Where the name and
// the value start in env, and how long the value is.
fn add_pair(item: json::Node&, env: u8[>..]&) -> i64, i64, i64 {
    var at = 0;
    var name_at = env.len;
    var value_at = 0;
    var value_len = 0;
    json::each(item) { part =>
        let text, ok = json::as_string(part);
        if at == 0 {
            name_at = env.len;
            env.append(text);
            env.push('=');
        } else {
            value_at = env.len;
            value_len = text.len;
            env.append(text);
        }
        at++;
    };
    env.push(0);
    return name_at, value_at, value_len;
}

fn watch(open: bool, fd: i32) -> i32 {
    if open { return fd; }
    return -1;
}

fn main() {
    wsx_os::wsx_init();
    var spec_text: u8[>..] = [];
    read_stdin(spec_text, SPEC_MAX + 1);
    guard spec_text.len <= SPEC_MAX else { abort("the run spec is over 4 MiB"); }
    var doc: json::Node[>..] = [];
    var decoded: u8[>..] = [];
    let root, err = json::parse(spec_text, doc, decoded);
    guard root else { abort(str("the run spec: ", err)); }

    let dir, has_dir = json::as_string(json::member(root, "dir"));
    guard has_dir else { abort("the run spec has no dir"); }
    var argv: u8[>..] = [];
    var program_len = 0;
    var argc = 0;
    let argv_node = json::member(root, "argv");
    if argv_node { json::each(argv_node) { item =>
        let text, ok = json::as_string(item);
        if ok {
            if argc == 0 { program_len = text.len; }
            argv.append(text);
            argv.push(0);
            argc++;
        }
    }; }
    guard argc > 0 else { abort("a routine run needs a command"); }
    let input, has_input = json::as_string(json::member(root, "input"));
    let payload, has_payload = json::as_string(json::member(root, "payload"));

    // A deploy runs in its own folder with only the caller's environment (docs/secrets.md "Who
    // gets a value"), its output one stream, and its group ended after `timeout_ms`.
    // ^ `"deploy": null` is a node too; a deploy is the one with a `timeout_ms`.
    let deploy = json::member(root, "deploy");
    let timeout_ms, is_deploy = json::as_i64(json::member(deploy, "timeout_ms"));
    var cwd: u8[>..] = [];
    var env: u8[>..] = [];
    if is_deploy {
        let text, ok = json::as_string(json::member(deploy, "cwd"));
        if ok { cwd.append(text); }
        let deploy_env_node = json::member(deploy, "env");
        if deploy_env_node { json::each(deploy_env_node) { item => add_pair(item, env); }; }
    }
    if has_payload {
        env.append("WSX_EVENT_PAYLOAD=");
        env.append(payload);
        env.push(0);
    }

    // The project's secrets: set for the command and redacted from its output.
    var arena: u8[>..] = [];
    var pairs: Pair[>..] = [];
    let env_node = json::member(root, "env");
    if env_node { json::each(env_node) { item =>
        let name_at, value_at, value_len = add_pair(item, env);
        if value_len >= MIN_REDACT {
            var p = Pair { value: arena.len, value_len: value_len, marker: 0, marker_len: 0 };
            arena.append(env[value_at..value_at + value_len]);
            p.marker = arena.len;
            arena.append("\xE2\x80\xB9");
            arena.append(env[name_at..value_at - 1]);
            arena.append("\xE2\x80\xBA");
            p.marker_len = arena.len - p.marker;
            pairs.push(p);
        }
    }; }
    stable_sort(pairs) { a, b => a.value_len > b.value_len };

    let stdout_path = join(dir, "stdout.log");
    let stderr_path = join(dir, "stderr.log");
    let pid_path = join(dir, "pid");
    let out_log = wsx_os::wsx_open_private(stdout_path);
    let err_log = wsx_os::wsx_open_private(stderr_path);
    guard out_log >= 0 && err_log >= 0 else { abort("cannot create the run's logs"); }

    let out_pipe = wsx_os::wsx_pipe();
    var err_pipe = out_pipe;
    if !is_deploy { err_pipe = wsx_os::wsx_pipe(); }
    let in_pipe = wsx_os::wsx_pipe();
    guard out_pipe >= 0 && err_pipe >= 0 && in_pipe >= 0 else { abort("cannot make pipes"); }
    let out_read = (out_pipe & 0xFFFFFFFF) as i32;
    let out_write = (out_pipe >> 32) as i32;
    let err_read = (err_pipe & 0xFFFFFFFF) as i32;
    let err_write = (err_pipe >> 32) as i32;
    let in_read = (in_pipe & 0xFFFFFFFF) as i32;
    let in_write = (in_pipe >> 32) as i32;

    let started = wsx_os::wsx_spawn(argv, env, is_deploy, cwd, pid_path, in_read, out_write, err_write);
    wsx_os::wsx_close(in_read);
    wsx_os::wsx_close(out_write);
    if !is_deploy { wsx_os::wsx_close(err_write); }
    if started < 0 {
        // ^ The command did not start: its message is the whole output, as in Rust.
        var message: u8[>..] = [];
        message.append(argv[0..program_len]);
        message.append(": ");
        wsx_os::wsx_strerror((-started) as i32, message);
        wsx_os::wsx_write(err_log, message);
        wsx_os::wsx_close(err_log);
        wsx_os::wsx_close(out_log);
        write_result(dir, -1, true, message, false);
        return;
    }
    let pid = started as i32;

    var out_stream = Stream { log: out_log, head: 0, ring_at: 0, past_head: 0 };
    var err_stream = Stream { log: err_log, head: 0, ring_at: 0, past_head: 0 };
    var out_ring: u8[>..] = [];
    var err_ring: u8[>..] = [];
    out_ring.push_n(0, TAIL);
    err_ring.push_n(0, TAIL);
    var out_pending: u8[>..] = [];
    var err_pending: u8[>..] = [];

    var out_open = true;
    var err_open = !is_deploy;
    var in_open = true;
    var written = 0;
    if has_input && input.len > 0 { wsx_os::wsx_set_nonblock(in_write); }
    else { wsx_os::wsx_close(in_write); in_open = false; }
    var deadline: i64 = -1;
    if is_deploy { deadline = wsx_os::wsx_now_ms() + timeout_ms; }
    var exit_code: i64 = -1;
    var running = true;
    var timed_out = false;

    loop {
        let mask = wsx_os::wsx_poll3(watch(out_open, out_read), watch(err_open, err_read), watch(in_open, in_write), 100);
        if mask & 1 != 0 {
            var chunk: u8[>..] = [];
            let n = wsx_os::wsx_read(out_read, chunk, 16384);
            if n > 0 { feed(out_stream, out_ring, out_pending, chunk, arena, pairs, false); }
            else { wsx_os::wsx_close(out_read); out_open = false; }
        }
        if mask & 2 != 0 {
            var chunk: u8[>..] = [];
            let n = wsx_os::wsx_read(err_read, chunk, 16384);
            if n > 0 { feed(err_stream, err_ring, err_pending, chunk, arena, pairs, false); }
            else { wsx_os::wsx_close(err_read); err_open = false; }
        }
        if mask & 4 != 0 {
            // ^ A command that does not read its prompt closes the pipe; that is not a failure.
            let n = wsx_os::wsx_write_some(in_write, input, written);
            if n < 0 { written = input.len; } else { written += n; }
            if written >= input.len { wsx_os::wsx_close(in_write); in_open = false; }
        }
        if running {
            let status = wsx_os::wsx_try_wait(pid);
            if status != -1 {
                running = false;
                if status >= 0 { exit_code = status; }
            } else if deadline >= 0 && wsx_os::wsx_now_ms() >= deadline {
                wsx_os::wsx_terminate_group(pid, GROUP_GRACE_MS);
                wsx_os::wsx_try_wait(pid);
                running = false;
                timed_out = true;
            }
        }
        if !running { break; }
    }
    // ^ What the command left in its group would hold the output pipes open.
    wsx_os::wsx_terminate_group(pid, GROUP_GRACE_MS);
    if in_open { wsx_os::wsx_close(in_write); }
    while out_open || err_open {
        let mask = wsx_os::wsx_poll3(watch(out_open, out_read), watch(err_open, err_read), -1, 1000);
        if mask & 1 != 0 {
            var chunk: u8[>..] = [];
            let n = wsx_os::wsx_read(out_read, chunk, 16384);
            if n > 0 { feed(out_stream, out_ring, out_pending, chunk, arena, pairs, false); }
            else { wsx_os::wsx_close(out_read); out_open = false; }
        }
        if mask & 2 != 0 {
            var chunk: u8[>..] = [];
            let n = wsx_os::wsx_read(err_read, chunk, 16384);
            if n > 0 { feed(err_stream, err_ring, err_pending, chunk, arena, pairs, false); }
            else { wsx_os::wsx_close(err_read); err_open = false; }
        }
    }
    var none: const u8[:] = "";
    feed(out_stream, out_ring, out_pending, none, arena, pairs, true);
    finish_log(out_stream, out_ring);
    if !is_deploy {
        feed(err_stream, err_ring, err_pending, none, arena, pairs, true);
        finish_log(err_stream, err_ring);
    } else {
        wsx_os::wsx_close(err_log);
    }

    var output: u8[>..] = [];
    file_tail(stdout_path, output);
    if output.len == 0 { file_tail(stderr_path, output); }
    write_result(dir, exit_code, false, output, timed_out);
}
