//! Two threads on one table: both append to one list, no lock.
const std = @import("std");
const alloc = @import("alloc.zig");

var table: std.ArrayList(u64) = .empty;

fn fill(allocator: std.mem.Allocator) void {
    for (0..100_000) |i| table.append(allocator, i) catch return;
}

pub fn main() !void {
    const a = alloc.get();
    const first = try std.Thread.spawn(.{}, fill, .{a});
    const second = try std.Thread.spawn(.{}, fill, .{a});
    first.join();
    second.join();
    std.debug.print("survived: {d} entries, expected 200000\n", .{table.items.len});
}
