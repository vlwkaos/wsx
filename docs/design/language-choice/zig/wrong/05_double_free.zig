//! Double free: the same allocation freed twice.
const std = @import("std");
const alloc = @import("alloc.zig");

pub fn main() !void {
    const a = alloc.get();
    alloc.crowd(a);
    const bytes = try a.alloc(u8, 64);
    a.free(bytes);
    a.free(bytes);
    std.debug.print("survived: freed twice\n", .{});
}
