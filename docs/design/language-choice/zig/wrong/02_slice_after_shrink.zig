//! A slice kept over a shrink: a view of a list's items, then the list is shrunk and freed.
const std = @import("std");
const alloc = @import("alloc.zig");

pub fn main() !void {
    const a = alloc.get();
    alloc.crowd(a);
    var list: std.ArrayList(u64) = .empty;
    for (0..8) |i| try list.append(a, 100 + i);
    const view = list.items[0..4];
    list.shrinkAndFree(a, 0);
    std.debug.print("survived: view[0] = {d}, was 100\n", .{view[0]});
}
