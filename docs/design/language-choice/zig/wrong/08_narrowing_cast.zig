//! A narrowing cast: a length of 70,001 bytes written into a u16 frame header.
const std = @import("std");
const alloc = @import("alloc.zig");

pub fn main() !void {
    const length: usize = 70_000 + alloc.one();
    const header: u16 = @intCast(length);
    std.debug.print("survived: header = {d}, length {d}\n", .{ header, length });
}
