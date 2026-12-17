//! A pointer kept into a list that then grows (and moves).
const std = @import("std");
const alloc = @import("alloc.zig");

pub fn main() !void {
    const a = alloc.get();
    alloc.crowd(a);
    var list: std.ArrayList(u64) = .empty;
    try list.append(a, 7);
    const first = &list.items[0];
    for (0..10_000) |i| try list.append(a, i);
    first.* = 99; // the old buffer
    std.debug.print("survived: list[0] = {d}, written 99\n", .{list.items[0]});
}
