//! libghostty-vt used from Zig (its C API from the vendored header and the static archive wsx
//! links today) and one PTY: a child writes to the PTY, its bytes go into a terminal, the terminal
//! is asked for the screen text and the cursor.
const std = @import("std");
const c = @cImport({
    @cInclude("ghostty/vt.h");
});
extern "c" fn forkpty(master: *c_int, name: ?[*]u8, termp: ?*anyopaque, winp: ?*anyopaque) c_int;

pub fn main() !void {
    var master: c_int = -1;
    const pid = forkpty(&master, null, null, null);
    if (pid < 0) return error.ForkPtyFailed;
    if (pid == 0) {
        const argv = [_:null]?[*:0]const u8{ "/bin/sh", "-c", "printf 'hello\\r\\nworld \\033[1mbold'", null };
        std.posix.execveZ("/bin/sh", &argv, &[_:null]?[*:0]const u8{null}) catch {};
        std.posix.exit(127);
    }
    var terminal: c.GhosttyTerminal = null;
    if (c.ghostty_terminal_new(null, &terminal, .{ .cols = 80, .rows = 24, .max_scrollback = 1000 }) != c.GHOSTTY_SUCCESS) return error.TerminalNew;
    defer c.ghostty_terminal_free(terminal);
    var buf: [256]u8 = undefined;
    while (true) {
        const n = std.posix.read(master, &buf) catch break; // EIO when the child's side closes
        if (n == 0) break;
        c.ghostty_terminal_vt_write(terminal, &buf, n);
    }
    var status: c_int = 0;
    _ = std.c.waitpid(pid, &status, 0);

    var x: u16 = 0;
    var y: u16 = 0;
    if (c.ghostty_terminal_get(terminal, c.GHOSTTY_TERMINAL_DATA_CURSOR_X, &x) != c.GHOSTTY_SUCCESS) return error.Get;
    if (c.ghostty_terminal_get(terminal, c.GHOSTTY_TERMINAL_DATA_CURSOR_Y, &y) != c.GHOSTTY_SUCCESS) return error.Get;

    var formatter: c.GhosttyFormatter = null;
    var options = std.mem.zeroes(c.GhosttyFormatterTerminalOptions);
    options.size = @sizeOf(c.GhosttyFormatterTerminalOptions);
    options.emit = c.GHOSTTY_FORMATTER_FORMAT_PLAIN;
    options.trim = true;
    options.extra.size = @sizeOf(c.GhosttyFormatterTerminalExtra);
    if (c.ghostty_formatter_terminal_new(null, &formatter, terminal, options) != c.GHOSTTY_SUCCESS) return error.Formatter;
    defer c.ghostty_formatter_free(formatter);
    var text: [*c]u8 = null;
    var len: usize = 0;
    if (c.ghostty_formatter_format_alloc(formatter, null, &text, &len) != c.GHOSTTY_SUCCESS) return error.Format;
    const screen = std.mem.trimEnd(u8, text[0..len], "\n");
    std.debug.print("cursor {d},{d} screen \"{f}\"\n", .{ x, y, std.zig.fmtString(screen) });
    if (x != 10 or y != 1 or !std.mem.eql(u8, screen, "hello\nworld bold")) return error.WrongScreen;
    std.debug.print("ok\n", .{});
}
