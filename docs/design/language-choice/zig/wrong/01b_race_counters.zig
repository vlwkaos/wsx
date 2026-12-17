//! Two threads on one table, without an allocation: a fixed table of counters, both threads add
//! to the same entry with no lock or atomic.
const std = @import("std");

var table = [_]u64{0} ** 16;

fn count() void {
    for (0..1_000_000) |_| table[3] += 1;
}

pub fn main() !void {
    const first = try std.Thread.spawn(.{}, count, .{});
    const second = try std.Thread.spawn(.{}, count, .{});
    first.join();
    second.join();
    std.debug.print("survived: table[3] = {d}, expected 2000000\n", .{table[3]});
}
