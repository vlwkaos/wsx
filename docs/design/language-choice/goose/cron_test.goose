// The checks of the cron port: the same cases as ../rust/tests/cron.rs.
import std;
import cron;

var failed = 0;

fn check(what: u8[:], ok: bool) {
    if !ok { failed++; print("FAIL ", what); }
}

fn parses(text: u8[:]) -> bool {
    var err: u8[>..] = [];
    let s, ok = cron::parse(text, err);
    return ok;
}

fn error_of(text: u8[:]) -> u8[>..] {
    var err: u8[>..] = [];
    let s, ok = cron::parse(text, err);
    return err;
}

fn main() {
    check("every minute parses", parses("* * * * *"));
    check("lists, ranges and steps parse", parses("0,15,30-45/5 */2 1-15 1,6 1-5"));
    check("four fields are refused", error_of("* * * *") == "cron must contain exactly five fields");
    check("a number out of range is refused", error_of("60 * * * *") == "invalid cron number '60', expected 0-59");
    check("a zero step is refused", error_of("*/0 * * * *") == "invalid step in '*/0'");
    check("a descending range is refused", error_of("5-1 * * * *") == "descending range '5-1'");
    check("February 30 is refused", error_of("0 0 30 2 *") == "cron '0 0 30 2 *' names no date that exists");
    check("February 30 with a weekday is kept", parses("0 0 30 2 1"));

    var err: u8[>..] = [];
    let s, ok = cron::parse("*/15 9-17 * * 1-5", err);
    check("the work-hours schedule parses", ok);
    let monday = cron::LocalTime { minute: 30, hour: 9, day_of_month: 14, month: 12, day_of_week: 1 };
    let sunday = cron::LocalTime { minute: 30, hour: 9, day_of_month: 13, month: 12, day_of_week: 0 };
    let off = cron::LocalTime { minute: 31, hour: 9, day_of_month: 14, month: 12, day_of_week: 1 };
    check("Monday 09:30 matches", cron::matches(s, monday));
    check("Sunday does not match", !cron::matches(s, sunday));
    check("09:31 does not match", !cron::matches(s, off));

    let seven, seven_ok = cron::parse("0 0 * * 7", err);
    check("day 7 is Sunday", seven_ok && cron::matches(seven, cron::LocalTime { minute: 0, hour: 0, day_of_month: 13, month: 12, day_of_week: 0 }));

    let either, either_ok = cron::parse("0 0 1 * 1", err);
    check("both day fields restricted: either day runs",
          either_ok && cron::matches(either, cron::LocalTime { minute: 0, hour: 0, day_of_month: 14, month: 12, day_of_week: 1 })
          && cron::matches(either, cron::LocalTime { minute: 0, hour: 0, day_of_month: 1, month: 12, day_of_week: 3 }));

    // 2026-12-16 00:00:30 UTC; TZ=UTC is set by the runner.
    let every, every_ok = cron::parse("*/20 * * * *", err);
    let next, found = cron::next_run_after(every, 1797379230);
    check("the next run is the next 20-minute mark", found && next == 1797380400);
    let leap, leap_ok = cron::parse("0 0 29 2 *", err);
    let leap_next, leap_found = cron::next_run_after(leap, 1797379230);
    check("February 29 is found in 2028", leap_found && leap_next == 1835395200);

    if failed > 0 { print(failed, " failed"); exit(1); }
    print("16 passed");
}
