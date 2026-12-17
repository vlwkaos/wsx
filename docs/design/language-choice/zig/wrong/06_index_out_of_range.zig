//! An index out of range: a pane table of four, indexed by a value from outside.
const std = @import("std");
const alloc = @import("alloc.zig");

pub fn main() !void {
    const panes = [4]u32{ 10, 11, 12, 13 };
    const index = alloc.one() + 4;
    std.debug.print("survived: panes[{d}] = {d}\n", .{ index, panes[index] });
}
