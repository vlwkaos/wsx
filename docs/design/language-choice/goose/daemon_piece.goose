// What wsx does all day, tried in Goose: read a JSON file, run a process and
// read its output, answer over a Unix socket, and keep a table of sessions
// that grows and shrinks for a long time. Goose's library has no process or
// socket API (v2026.6): those calls are C, in wsx_os.h.
//
//   goose build daemon_piece.goose --include wsx_os.h -o daemon_piece
//   ./daemon_piece config.json
import std;
import os;
import json;
import dictionary;

extern fn wsx_run(args: const u8[:], out: u8[>..]&) -> i32;
extern fn wsx_unix_listen(path: const u8[:]) -> i32;
extern fn wsx_unix_accept(fd: i32) -> i32;
extern fn wsx_unix_connect(path: const u8[:]) -> i32;
extern fn wsx_write(fd: i32, data: const u8[:]) -> bool;
extern fn wsx_read_line(fd: i32, out: u8[>..]&) -> bool;
extern fn wsx_close(fd: i32);

// One request line {"v":1,"run":["git","--version"]} gives one reply line
// {"v":1,"exit":0,"out":"git version ..."}.
fn answer(line: u8[:], reply: u8[>..]&) {
    var doc: json::Node[>..] = [];
    var decoded: u8[>..] = [];
    let root, err = json::parse(line, doc, decoded);
    guard root else {
        reply.append("{\"v\":1,\"error\":");
        json::format_string(reply, err);
        reply.append("}\n");
        return;
    }
    var args: u8[>..] = [];
    let run = json::member(root, "run");
    if run {
        json::each(run) { item =>
            let text, ok = json::as_string(item);
            if ok { args.append(text); args.push(0); }
        };
    }
    var out: u8[>..] = [];
    let code = wsx_run(args, out);
    reply.append("{\"v\":1,\"exit\":");
    json::format_int(reply, code);
    reply.push(',');
    json::format_key(reply, "out");
    json::format_string(reply, trim(out));
    reply.append("}\n");
}

// A worker shares no memory with main: the listener crosses as a number.
thread_fn server(listener: i32) {
    let conn = wsx_unix_accept(listener);
    loop {
        // ^ Each turn's line and reply live in this scope and go with it.
        var line: u8[>..] = [];
        guard wsx_read_line(conn, line) else { break; }
        var reply: u8[>..] = [];
        answer(line, reply);
        wsx_write(conn, reply);
    }
    wsx_close(conn);
    wsx_close(listener);
}

// A session as a daemon would hold it. A dictionary's values are fixed-size,
// so the title is a bounded inline array: 48 bytes, never more.
struct Session { id: i64, pane: i32, title: u8[..48] }

// Opens and closes sessions for a long time; at most 64 stay open. The memory
// this takes is read from outside (/usr/bin/time -l) at two round counts.
fn churn(rounds: i64) -> i64 {
    var sessions = dictionary<i64, Session> {};
    var live = 0;
    for i in rounds {
        var title: u8[>..] = [];
        format(title, "session ", i);
        sessions.insert(i, Session { id: i, pane: (i % 7) as i32, title: title });
        if i >= 64 { sessions.remove(i - 64); }
    }
    sessions.each() { k, v => live++; };
    return live;
}

fn main() {
    let argv = args();
    guard argv.len == 2 else { abort("usage: daemon_piece config.json"); }
    var text: u8[>..] = [];
    guard read_file(argv[1], text) else { abort("cannot read the config"); }
    var doc: json::Node[>..] = [];
    var decoded: u8[>..] = [];
    let root, err = json::parse(text, doc, decoded);
    guard root else { abort(err); }
    let socket, has_socket = json::as_string(json::member(root, "socket"));
    guard has_socket else { abort("the config names no socket"); }

    let listener = wsx_unix_listen(socket);
    guard listener >= 0 else { abort("cannot listen"); }
    let worker = thread_spawn(server, listener);

    let conn = wsx_unix_connect(socket);
    guard conn >= 0 else { abort("cannot connect"); }
    wsx_write(conn, "{\"v\":1,\"run\":[\"git\",\"--version\"]}\n");
    var reply: u8[>..] = [];
    let got = wsx_read_line(conn, reply);
    wsx_write(conn, "not json\n");
    var refused: u8[>..] = [];
    let got_refusal = wsx_read_line(conn, refused);
    wsx_close(conn);
    thread_wait(worker);
    delete_file(socket);

    var reply_doc: json::Node[>..] = [];
    let reply_root, reply_err = json::parse(reply, reply_doc, decoded);
    let code, has_code = json::as_i64(json::member(reply_root, "exit"));
    let out, has_out = json::as_string(json::member(reply_root, "out"));
    guard got && has_code && code == 0 && has_out && starts_with(out, "git version") else {
        abort(str("unexpected reply: ", reply));
    }
    guard got_refusal && find(refused, "\"error\"") >= 0 else { abort(str("unexpected refusal: ", refused)); }
    print("socket reply: ", reply);
    print("bad request: ", refused);

    let rounds, has_rounds = json::as_i64(json::member(root, "rounds"));
    guard has_rounds else { abort("the config names no rounds"); }
    print(rounds, " sessions opened, ", churn(rounds), " left open");
}
