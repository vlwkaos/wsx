//! Use after close: a descriptor closed and its number handed to something else, then written to.
const std = @import("std");

pub fn main() !void {
    var old: [2]std.posix.fd_t = undefined;
    if (std.c.pipe(&old) != 0) return error.Pipe;
    const stale = old[1];
    std.posix.close(old[0]);
    std.posix.close(stale);
    var other: [2]std.posix.fd_t = undefined; // the next descriptor is the number just freed
    if (std.c.pipe(&other) != 0) return error.Pipe;
    const n = std.posix.write(stale, "late") catch |e| {
        std.debug.print("survived: write returned the error {s}\n", .{@errorName(e)});
        return;
    };
    var buf: [8]u8 = undefined;
    const read = try std.posix.read(other[0], &buf);
    std.debug.print("survived: stale fd {d} wrote {d} bytes; the new pipe (write end {d}) now holds \"{s}\"\n", .{ stale, n, other[1], buf[0..read] });
}
