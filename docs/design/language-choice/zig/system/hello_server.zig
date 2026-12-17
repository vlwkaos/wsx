//! A Unix socket server that answers wsxd's hello (crates/wsx-core/src/runtime/protocol.rs:
//! `Request::Hello` -> `Response::Hello`, one JSON line each way) from a second thread.
//!
//!   hello_server              self-test: the main thread is the client, the second thread the server
//!   hello_server serve <path> serve <path> until killed (so the real `wsx` can be pointed at it)
const std = @import("std");

const protocol_version = 16; // PROTOCOL_VERSION in protocol.rs
const max_line = 64 * 1024;

const Hello = struct {
    method: []const u8,
    params: struct { protocol: u32 = 0, actor: ?[]const u8 = null } = .{},
};

fn answer(conn: std.net.Server.Connection, allocator: std.mem.Allocator) !void {
    defer conn.stream.close();
    while (true) { // one JSON line each way, as many as the client sends on this connection
        var line: std.ArrayList(u8) = .empty;
        defer line.deinit(allocator);
        var byte: [1]u8 = undefined;
        while (line.items.len < max_line) {
            if (try conn.stream.read(&byte) == 0) return;
            if (byte[0] == '\n') break;
            try line.append(allocator, byte[0]);
        }
        const parsed = std.json.parseFromSlice(Hello, allocator, line.items, .{ .ignore_unknown_fields = true }) catch {
            return conn.stream.writeAll("{\"type\":\"error\",\"data\":{\"code\":\"bad_request\",\"message\":\"not a request\"}}\n");
        };
        defer parsed.deinit();
        if (!std.mem.eql(u8, parsed.value.method, "hello")) {
            try conn.stream.writeAll("{\"type\":\"error\",\"data\":{\"code\":\"unsupported\",\"message\":\"only hello is answered\"}}\n");
            continue;
        }
        var out: [256]u8 = undefined;
        const reply = try std.fmt.bufPrint(&out, "{{\"type\":\"hello\",\"data\":{{\"protocol\":{d},\"epoch\":1,\"capabilities\":{{\"resume_shell_fallback\":true,\"foreground_jobs\":true,\"agent_exchanges\":true,\"raw_terminal_stream\":true}}}}}}\n", .{protocol_version});
        try conn.stream.writeAll(reply);
    }
}

fn serve(server: *std.net.Server, connections: ?usize) void {
    var n: usize = 0;
    while (connections == null or n < connections.?) : (n += 1) {
        const conn = server.accept() catch return;
        answer(conn, std.heap.page_allocator) catch {};
    }
}

pub fn main() !void {
    var args = std.process.args();
    _ = args.next();
    const mode = args.next();
    const path = if (mode != null and std.mem.eql(u8, mode.?, "serve")) args.next() orelse return error.NoPath else "hello_server.sock";
    std.fs.cwd().deleteFile(path) catch {};
    const address = try std.net.Address.initUnix(path);
    var server = try address.listen(.{});
    defer std.fs.cwd().deleteFile(path) catch {};
    // ^ wsx refuses a socket that is not owner-only (client.rs: mode & 0o077 != 0).
    try std.posix.fchmodat(std.posix.AT.FDCWD, path, 0o600, 0);
    if (mode != null) {
        const thread = try std.Thread.spawn(.{}, serve, .{ &server, @as(?usize, null) });
        thread.join();
        return;
    }
    const thread = try std.Thread.spawn(.{}, serve, .{ &server, @as(?usize, 2) });
    defer {
        thread.join();
        server.deinit();
    }
    for ([_][]const u8{ "{\"method\":\"hello\",\"params\":{\"protocol\":16}}\n", "{\"method\":\"snapshot\"}\n" }) |request| {
        const stream = try std.net.connectUnixSocket(path);
        defer stream.close();
        try stream.writeAll(request);
        var reply: [512]u8 = undefined;
        const n = try stream.read(&reply);
        std.debug.print("{s}", .{reply[0..n]});
    }
}
