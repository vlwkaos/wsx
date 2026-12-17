//! Integer overflow: a revision counter at its limit, incremented.
const std = @import("std");
const alloc = @import("alloc.zig");

pub fn main() !void {
    var revision: u32 = std.math.maxInt(u32);
    revision += @intCast(alloc.one());
    std.debug.print("survived: revision = {d}\n", .{revision});
}
