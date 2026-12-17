//! Use after free: a session record freed, then read.
const std = @import("std");
const alloc = @import("alloc.zig");

const Session = struct { id: u64, title: [32]u8 };

pub fn main() !void {
    const a = alloc.get();
    alloc.crowd(a);
    const session = try a.create(Session);
    session.* = .{ .id = 4242, .title = [_]u8{'x'} ** 32 };
    a.destroy(session);
    std.debug.print("survived: id = {d}, was 4242\n", .{session.id});
}
