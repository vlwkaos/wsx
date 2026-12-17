//! A pointer to a local returned from its function. `10a_stack_escape_direct.zig` is the same
//! with `return &x` in the function itself; here the pointer goes through a second function.
const std = @import("std");
const alloc = @import("alloc.zig");

fn pass(p: *u32) *u32 {
    return p;
}

fn make() *u32 {
    var x: u32 = 7;
    return pass(&x);
}

fn clobber(depth: usize) u32 {
    var pad: [64]u32 = undefined;
    for (&pad, 0..) |*slot, i| slot.* = @intCast(i + depth);
    return pad[depth % 64];
}

pub fn main() !void {
    const p = make();
    _ = clobber(alloc.one());
    std.debug.print("survived: *p = {d}, was 7\n", .{p.*});
}
