//! The checks every port of the cron sample runs (TZ=UTC).
const std = @import("std");
const cron = @import("cron.zig");
const Schedule = cron.Schedule;
const LocalTime = cron.LocalTime;

fn parsed(text: []const u8) !Schedule {
    var err = cron.Error{};
    return Schedule.parse(text, &err) catch error.TestUnexpectedResult;
}

fn expectRefused(text: []const u8, want: []const u8) !void {
    var err = cron.Error{};
    if (Schedule.parse(text, &err)) |_| return error.TestUnexpectedResult else |_| {}
    try std.testing.expectEqualStrings(want, err.text());
}

fn moment(minute: u8, hour: u8, day_of_month: u8, month: u8, day_of_week: u8) LocalTime {
    return .{ .minute = minute, .hour = hour, .day_of_month = day_of_month, .month = month, .day_of_week = day_of_week };
}

test "parses and refuses" {
    _ = try parsed("* * * * *");
    _ = try parsed("0,15,30-45/5 */2 1-15 1,6 1-5");
    _ = try parsed("0 0 30 2 1");
    try expectRefused("* * * *", "cron must contain exactly five fields");
    try expectRefused("60 * * * *", "invalid cron number '60', expected 0-59");
    try expectRefused("*/0 * * * *", "invalid step in '*/0'");
    try expectRefused("5-1 * * * *", "descending range '5-1'");
    try expectRefused("0 0 30 2 *", "cron '0 0 30 2 *' names no date that exists");
}

test "matches days" {
    const work = try parsed("*/15 9-17 * * 1-5");
    try std.testing.expect(work.matches(moment(30, 9, 14, 12, 1)));
    try std.testing.expect(!work.matches(moment(30, 9, 13, 12, 0)));
    try std.testing.expect(!work.matches(moment(31, 9, 14, 12, 1)));
    try std.testing.expect((try parsed("0 0 * * 7")).matches(moment(0, 0, 13, 12, 0)));
    const either = try parsed("0 0 1 * 1");
    try std.testing.expect(either.matches(moment(0, 0, 14, 12, 1)));
    try std.testing.expect(either.matches(moment(0, 0, 1, 12, 3)));
}

test "finds the next run" {
    // 2026-12-16 00:00:30 UTC.
    try std.testing.expectEqual(@as(?i64, 1797380400), (try parsed("*/20 * * * *")).nextRunAfter(1797379230));
    try std.testing.expectEqual(@as(?i64, 1835395200), (try parsed("0 0 29 2 *")).nextRunAfter(1797379230));
}
