//! The allocator choice of `zig init`'s template: the checking DebugAllocator in Debug and
//! ReleaseSafe, smp_allocator in ReleaseFast and ReleaseSmall.
const std = @import("std");
const builtin = @import("builtin");

var debug: std.heap.DebugAllocator(.{}) = .init;

pub fn get() std.mem.Allocator {
    return switch (builtin.mode) {
        .Debug, .ReleaseSafe => debug.allocator(),
        .ReleaseFast, .ReleaseSmall => std.heap.smp_allocator,
    };
}

/// A value the compiler cannot see through: 1 when the program has no arguments.
pub fn one() usize {
    return std.os.argv.len;
}

/// A daemon has other allocations alive next to the bug. With an argument the program keeps 512
/// small blocks live (and never frees them), so the freed block is not alone on its page.
pub fn crowd(a: std.mem.Allocator) void {
    if (std.os.argv.len < 2) return;
    for (0..512) |i| _ = a.alloc(u8, 8 + (i % 5) * 16) catch return;
}
