//! 10 with the pointer returned directly.
const std = @import("std");

fn make() *u32 {
    var x: u32 = 7;
    return &x;
}

pub fn main() !void {
    std.debug.print("survived: {d}\n", .{make().*});
}
