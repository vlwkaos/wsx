//! The peer audit token of a connecting client (macOS LOCAL_PEERTOKEN, as `peer_audit_token` in
//! crates/wsx-core/src/runtime/client.rs): a server reads the connecting process's audit token from
//! the socket and takes the effective user and the pid out of it.
const std = @import("std");
const c = @cImport({
    @cInclude("sys/socket.h");
    @cInclude("sys/un.h");
    @cInclude("unistd.h");
});
// ^ audit_token_t is eight u32 (mach/message.h); the accessors are in libbsm.
const AuditToken = extern struct { value: [8]u32 };
extern "bsm" fn audit_token_to_euid(token: AuditToken) c.uid_t;
extern "bsm" fn audit_token_to_pid(token: AuditToken) c.pid_t;
const SOL_LOCAL = 0;
const LOCAL_PEERTOKEN = 6;

pub fn main() !void {
    const path = "peer_token.sock";
    std.fs.cwd().deleteFile(path) catch {};
    var server = try (try std.net.Address.initUnix(path)).listen(.{});
    defer {
        server.deinit();
        std.fs.cwd().deleteFile(path) catch {};
    }
    const client = try std.net.connectUnixSocket(path);
    defer client.close();
    const conn = try server.accept();
    defer conn.stream.close();

    var token: AuditToken = undefined;
    var len: c.socklen_t = @sizeOf(AuditToken);
    if (c.getsockopt(conn.stream.handle, SOL_LOCAL, LOCAL_PEERTOKEN, &token, &len) != 0) return error.GetSockOpt;
    if (len != @sizeOf(AuditToken)) return error.WrongTokenSize;
    const euid = audit_token_to_euid(token);
    const pid = audit_token_to_pid(token);
    std.debug.print("peer euid {d} (mine {d}), peer pid {d} (mine {d})\n", .{ euid, c.geteuid(), pid, std.c.getpid() });
    if (euid != c.geteuid() or pid != std.c.getpid()) return error.WrongPeer;
    std.debug.print("ok\n", .{});
}
