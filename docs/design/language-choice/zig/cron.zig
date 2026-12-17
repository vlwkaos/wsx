//! crates/wsx-core/src/routine/cron.rs in Zig, with its two outside names (the error and the local
//! clock) inlined.
//!
//! Five-field cron (minute hour day-of-month month day-of-week) on the local clock: `*`,
//! numbers, `a-b`, lists and `/step`; day of week 0-7, 0 and 7 are Sunday. When both day
//! fields are restricted, a day matching either runs, as in Vixie cron.
const std = @import("std");

pub const LocalTime = struct {
    minute: u8,
    hour: u8,
    day_of_month: u8,
    month: u8,
    day_of_week: u8,
};

// ^ struct tm of macOS and Linux libc; std has no local zone, so the clock is localtime_r.
const Tm = extern struct {
    tm_sec: c_int,
    tm_min: c_int,
    tm_hour: c_int,
    tm_mday: c_int,
    tm_mon: c_int,
    tm_year: c_int,
    tm_wday: c_int,
    tm_yday: c_int,
    tm_isdst: c_int,
    tm_gmtoff: c_long,
    tm_zone: ?[*:0]const u8,
};
extern "c" fn localtime_r(time: *const i64, out: *Tm) ?*Tm;

pub fn at(epoch: i64) LocalTime {
    // ^ A time the zone cannot tell reads as an all-zero tm.
    var tm = std.mem.zeroes(Tm);
    if (localtime_r(&epoch, &tm) == null) tm = std.mem.zeroes(Tm);
    return .{
        .minute = @intCast(tm.tm_min),
        .hour = @intCast(tm.tm_hour),
        .day_of_month = @intCast(tm.tm_mday),
        .month = @intCast(tm.tm_mon + 1),
        .day_of_week = @intCast(tm.tm_wday),
    };
}

/// What `parse` refused, as text.
pub const Error = struct {
    buf: [96]u8 = undefined,
    len: usize = 0,

    pub fn text(self: *const Error) []const u8 {
        return self.buf[0..self.len];
    }

    fn set(self: *Error, comptime format: []const u8, args: anytype) error{Invalid} {
        self.len = (std.fmt.bufPrint(&self.buf, format, args) catch self.buf[0..]).len;
        return error.Invalid;
    }
};

const Field = struct {
    allowed: [64]bool = [_]bool{false} ** 64,
    restricted: bool = true,
};

const longest = [13]u8{ 0, 31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31 };

pub const Schedule = struct {
    minute: Field,
    hour: Field,
    day_of_month: Field,
    month: Field,
    day_of_week: Field,

    pub fn parse(input: []const u8, err: *Error) error{Invalid}!Schedule {
        var parts: [5][]const u8 = undefined;
        var count: usize = 0;
        var words = std.mem.tokenizeAny(u8, input, " \t\r\n");
        while (words.next()) |word| : (count += 1) {
            if (count < 5) parts[count] = word;
        }
        if (count != 5) return err.set("cron must contain exactly five fields", .{});
        const bounds = [5][2]u8{ .{ 0, 59 }, .{ 0, 23 }, .{ 1, 31 }, .{ 1, 12 }, .{ 0, 7 } };
        var fields: [5]Field = undefined;
        // ^ The day of week is read first, as in the Rust.
        for ([5]usize{ 4, 0, 1, 2, 3 }) |i| {
            fields[i] = try parseField(parts[i], bounds[i][0], bounds[i][1], err);
        }
        var s = Schedule{ .minute = fields[0], .hour = fields[1], .day_of_month = fields[2], .month = fields[3], .day_of_week = fields[4] };
        if (s.day_of_week.allowed[7]) s.day_of_week.allowed[0] = true;
        // ^ Only a day of month alone can name no real date, like February 30.
        var some_date = false;
        for (1..13) |month| {
            for (1..@as(usize, longest[month]) + 1) |day| {
                some_date = some_date or (s.month.allowed[month] and s.day_of_month.allowed[day]);
            }
        }
        if (s.day_of_month.restricted and !s.day_of_week.restricted and !some_date) {
            return err.set("cron '{s}' names no date that exists", .{input});
        }
        return s;
    }

    pub fn matches(s: *const Schedule, t: LocalTime) bool {
        return s.minute.allowed[t.minute] and s.hour.allowed[t.hour] and s.dateMatches(t);
    }

    fn dateMatches(s: *const Schedule, t: LocalTime) bool {
        const dom = s.day_of_month.allowed[t.day_of_month];
        const dow = s.day_of_week.allowed[t.day_of_week];
        const day = if (s.day_of_month.restricted and s.day_of_week.restricted) dom or dow else dom and dow;
        return s.month.allowed[t.month] and day;
    }

    /// The first matching minute strictly after `epoch`, as epoch seconds.
    pub fn nextRunAfter(s: *const Schedule, epoch: i64) ?i64 {
        var candidate = (@divFloor(epoch, 60) + 1) * 60;
        // ^ Eight years cover the longest gap a numeric schedule has (Feb 29 over a century).
        const deadline = candidate + 8 * 366 * 24 * 3600;
        while (candidate < deadline) {
            const local = at(candidate);
            if (s.matches(local)) return candidate;
            // ^ Skip the rest of an hour that cannot match, else to the next allowed minute.
            const minute: usize = local.minute;
            var next: usize = 60;
            if (s.dateMatches(local) and s.hour.allowed[local.hour]) {
                for (minute + 1..60) |m| {
                    if (s.minute.allowed[m]) {
                        next = m;
                        break;
                    }
                }
            }
            candidate += @as(i64, @intCast(next - minute)) * 60;
        }
        return null;
    }
};

fn parseField(text: []const u8, min: usize, max: usize, err: *Error) error{Invalid}!Field {
    var field = Field{};
    var items = std.mem.splitScalar(u8, text, ',');
    while (items.next()) |item| {
        var base = item;
        var step: ?usize = null;
        if (std.mem.indexOfScalar(u8, item, '/')) |slash| {
            base = item[0..slash];
            const value = parseByte(item[slash + 1 ..]) orelse 0;
            if (value == 0) return err.set("invalid step in '{s}'", .{item});
            step = value;
        }
        var start = min;
        var end = max;
        if (std.mem.eql(u8, base, "*")) {
            field.restricted = false;
        } else if (std.mem.indexOfScalar(u8, base, '-')) |dash| {
            start = try number(base[0..dash], min, max, err);
            end = try number(base[dash + 1 ..], min, max, err);
        } else {
            start = try number(base, min, max, err);
            end = if (step != null) max else start;
        }
        if (start > end) return err.set("descending range '{s}'", .{base});
        var value = start;
        while (value <= end) : (value += step orelse 1) field.allowed[value] = true;
    }
    return field;
}

fn number(text: []const u8, min: usize, max: usize, err: *Error) error{Invalid}!usize {
    const value = parseByte(text) orelse return err.set("invalid cron number '{s}', expected {d}-{d}", .{ text, min, max });
    if (value < min or value > max) return err.set("invalid cron number '{s}', expected {d}-{d}", .{ text, min, max });
    return value;
}

// ^ Rust's u8 parse: digits with one optional leading plus.
fn parseByte(text: []const u8) ?usize {
    const digits = if (std.mem.startsWith(u8, text, "+")) text[1..] else text;
    if (digits.len == 0 or digits[0] == '+' or digits[0] == '-') return null;
    return std.fmt.parseInt(u8, digits, 10) catch null;
}
