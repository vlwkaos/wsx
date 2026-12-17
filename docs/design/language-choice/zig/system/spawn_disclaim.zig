//! posix_spawn with macOS responsibility_spawnattrs_setdisclaim, as crates/wsx-core/src/process.rs
//! `spawn_detached` does. A child spawned without the attribute is held responsible by the
//! spawning process's responsible process; with it the child is its own responsible process.
const std = @import("std");
const c = @cImport({
    @cInclude("spawn.h");
    @cInclude("signal.h");
});
// ^ Private libSystem symbols (not in any header), declared as process.rs declares the first.
extern "c" fn responsibility_spawnattrs_setdisclaim(attr: *c.posix_spawnattr_t, disclaim: c_int) c_int;
extern "c" fn responsibility_get_pid_responsible_for_pid(pid: c.pid_t) c.pid_t;
extern "c" var environ: [*:null]?[*:0]u8;

fn spawn(disclaim: bool) !c.pid_t {
    var attr: c.posix_spawnattr_t = undefined;
    if (c.posix_spawnattr_init(&attr) != 0) return error.Attr;
    defer _ = c.posix_spawnattr_destroy(&attr);
    // ^ Its own session, as the daemon is started.
    if (c.posix_spawnattr_setflags(&attr, c.POSIX_SPAWN_SETSID) != 0) return error.Attr;
    if (disclaim and responsibility_spawnattrs_setdisclaim(&attr, 1) != 0) return error.Disclaim;
    var pid: c.pid_t = 0;
    const argv = [_:null]?[*:0]const u8{ "/bin/sleep", "5", null };
    if (c.posix_spawn(&pid, "/bin/sleep", null, &attr, @ptrCast(@constCast(&argv)), @ptrCast(environ)) != 0) return error.Spawn;
    return pid;
}

pub fn main() !void {
    const plain = try spawn(false);
    const disclaimed = try spawn(true);
    defer for ([_]c.pid_t{ plain, disclaimed }) |pid| {
        _ = c.kill(pid, c.SIGKILL);
        _ = std.c.waitpid(pid, null, 0);
    };
    const me = std.c.getpid();
    const plain_owner = responsibility_get_pid_responsible_for_pid(plain);
    const disclaimed_owner = responsibility_get_pid_responsible_for_pid(disclaimed);
    std.debug.print("self {d}; plain child {d} responsible {d}; disclaimed child {d} responsible {d}\n", .{ me, plain, plain_owner, disclaimed, disclaimed_owner });
    // ^ Without the attribute the child is not its own responsible process; with it, it is.
    if (disclaimed_owner != disclaimed) return error.NotDisclaimed;
    if (plain_owner == plain) return error.PlainIsItsOwn;
    std.debug.print("ok\n", .{});
}
