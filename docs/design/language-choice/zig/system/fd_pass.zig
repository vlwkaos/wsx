//! A listening socket and a PTY fd passed to a second process with SCM_RIGHTS, as the live handoff
//! of crates/wsx-daemon/src/handoff.rs does. The parent passes both over a socketpair; the second
//! process (this program started again with `child`) accepts a connection on the listener it never
//! created and writes to the PTY it never opened; the parent reads that from the PTY's other end.
const std = @import("std");
const c = @cImport({
    @cInclude("sys/socket.h");
    @cInclude("unistd.h");
    @cInclude("stdlib.h");
});
extern "c" fn openpty(master: *c_int, slave: *c_int, name: ?[*]u8, termp: ?*anyopaque, winp: ?*anyopaque) c_int;

const Pair = [2]c_int;

fn sendFds(socket: c_int, fds: Pair) !void {
    var byte: u8 = 'x';
    var iov = c.iovec{ .iov_base = &byte, .iov_len = 1 };
    var control: [c.CMSG_SPACE(@sizeOf(Pair))]u8 align(@alignOf(c.cmsghdr)) = undefined;
    var msg = std.mem.zeroes(c.msghdr);
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    msg.msg_control = &control;
    msg.msg_controllen = control.len;
    const header: *c.cmsghdr = c.CMSG_FIRSTHDR(&msg);
    header.cmsg_level = c.SOL_SOCKET;
    header.cmsg_type = c.SCM_RIGHTS;
    header.cmsg_len = @intCast(c.CMSG_LEN(@sizeOf(Pair)));
    @memcpy(@as([*]u8, @ptrCast(c.CMSG_DATA(header)))[0..@sizeOf(Pair)], std.mem.asBytes(&fds));
    if (c.sendmsg(socket, &msg, 0) != 1) return error.SendMsg;
}

fn receiveFds(socket: c_int) !Pair {
    var byte: u8 = 0;
    var iov = c.iovec{ .iov_base = &byte, .iov_len = 1 };
    var control: [c.CMSG_SPACE(@sizeOf(Pair))]u8 align(@alignOf(c.cmsghdr)) = undefined;
    var msg = std.mem.zeroes(c.msghdr);
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    msg.msg_control = &control;
    msg.msg_controllen = control.len;
    if (c.recvmsg(socket, &msg, 0) != 1) return error.RecvMsg;
    const header: *c.cmsghdr = c.CMSG_FIRSTHDR(&msg) orelse return error.NoFds;
    if (header.cmsg_type != c.SCM_RIGHTS or header.cmsg_len != @as(c_uint, @intCast(c.CMSG_LEN(@sizeOf(Pair))))) return error.NotRights;
    var fds: Pair = undefined;
    @memcpy(std.mem.asBytes(&fds), @as([*]u8, @ptrCast(c.CMSG_DATA(header)))[0..@sizeOf(Pair)]);
    return fds;
}

fn child(channel: c_int) !void {
    const fds = try receiveFds(channel);
    const conn = c.accept(fds[0], null, null);
    if (conn < 0) return error.Accept;
    var buf: [16]u8 = undefined;
    const n = try std.posix.read(conn, &buf);
    _ = try std.posix.write(fds[1], buf[0..n]); // what the client sent, into the PTY the parent opened
}

pub fn main() !void {
    var args = std.process.args();
    const me = args.next().?;
    if (args.next()) |_| return child(try std.fmt.parseInt(c_int, args.next().?, 10));

    const path = "fd_pass.sock";
    std.fs.cwd().deleteFile(path) catch {};
    var server = try (try std.net.Address.initUnix(path)).listen(.{});
    defer std.fs.cwd().deleteFile(path) catch {};
    var master: c_int = -1;
    var slave: c_int = -1;
    if (openpty(&master, &slave, null, null, null) != 0) return error.OpenPty;
    var channel: Pair = undefined;
    if (c.socketpair(c.AF_UNIX, c.SOCK_STREAM, 0, &channel) != 0) return error.SocketPair;

    const pid = try std.posix.fork();
    if (pid == 0) {
        var number: [16:0]u8 = undefined;
        _ = std.fmt.bufPrintZ(&number, "{d}", .{channel[1]}) catch unreachable;
        const argv = [_:null]?[*:0]const u8{ me, "child", &number, null };
        std.posix.execveZ(me, &argv, @ptrCast(std.c.environ)) catch {};
        std.posix.exit(127);
    }
    try sendFds(channel[0], .{ server.stream.handle, master });
    // ^ The parent now closes its copies: only the second process holds the listener and the master.
    server.deinit();
    std.posix.close(master);
    const client = try std.net.connectUnixSocket(path);
    try client.writeAll("passed on\n"); // a PTY line ends at a newline
    var buf: [16]u8 = undefined;
    const n = try std.posix.read(slave, &buf);
    std.debug.print("the second process wrote to the PTY: {f}\n", .{std.zig.fmtString(buf[0..n])});
    const status = std.posix.waitpid(pid, 0).status;
    if (status != 0 or !std.mem.eql(u8, buf[0..n], "passed on\n")) return error.WrongResult;
    std.debug.print("ok\n", .{});
}
