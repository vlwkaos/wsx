// Port of crates/wsx-core/src/routine/cron.rs: five-field cron (minute hour
// day-of-month month day-of-week) on the local clock: `*`, numbers, `a-b`,
// lists and `/step`; day of week 0-7, 0 and 7 are Sunday. When both day
// fields are restricted, a day matching either runs, as in Vixie cron.
import std;
namespace cron;

struct LocalTime { minute: u8, hour: u8, day_of_month: u8, month: u8, day_of_week: u8 }

extern fn wsx_local_time(epoch: i64) -> u64;

fn local_time(epoch: i64) -> LocalTime {
    let t = wsx_local_time(epoch);
    return LocalTime { minute: (t & 255) as u8, hour: (t >> 8 & 255) as u8, day_of_month: (t >> 16 & 255) as u8,
                       month: (t >> 24 & 255) as u8, day_of_week: (t >> 32 & 255) as u8 };
}

// ^ 60 slots hold the widest field (minutes 0-59), inline: no heap.
struct Field { allowed: bool[60], restricted: bool }

struct Schedule { minute: Field, hour: Field, day_of_month: Field, month: Field, day_of_week: Field }

fn number(text: u8[:], min: i64, max: i64, err: u8[>..]&) -> i64, bool {
    let v, ok = parse_uint(text);
    if !ok || (v as i64) < min || (v as i64) > max {
        format(err, "invalid cron number '", text, "', expected ", min, "-", max);
        return 0, false;
    }
    return v as i64, true;
}

fn parse_field(text: u8[:], min: i64, max: i64, err: u8[>..]&) -> Field, bool {
    var field = Field { allowed: [false; 60], restricted: true };
    var good = true;
    each_split(text, ',') {
        let base, step_text, has_step = split_once(it, '/');
        var step = 1;
        if has_step {
            let s, ok = parse_uint(step_text);
            if !ok || s == 0 || s > 255 {
                if good { format(err, "invalid step in '", it, "'"); }
                good = false;
            } else { step = s as i64; }
        }
        var start = min;
        var end = max;
        if base == "*" {
            field.restricted = false;
        } else {
            let a, b, is_range = split_once(base, '-');
            let lo, lo_ok = number(a, min, max, err);
            if !lo_ok { good = false; }
            start = lo;
            end = if has_step { max } else { lo };
            if is_range {
                let hi, hi_ok = number(b, min, max, err);
                if !hi_ok { good = false; }
                end = hi;
            }
        }
        if good && start > end {
            format(err, "descending range '", base, "'");
            good = false;
        }
        if good {
            var value = start;
            while value <= end { field.allowed[value] = true; value += step; }
        }
    };
    return field, good;
}

fn parse(input: u8[:], err: u8[>..]&) -> Schedule, bool {
    var s = Schedule {
        minute: Field { allowed: [false; 60], restricted: true },
        hour: Field { allowed: [false; 60], restricted: true },
        day_of_month: Field { allowed: [false; 60], restricted: true },
        month: Field { allowed: [false; 60], restricted: true },
        day_of_week: Field { allowed: [false; 60], restricted: true },
    };
    let parts = words(input);
    if parts.len != 5 {
        format(err, "cron must contain exactly five fields");
        return s, false;
    }
    let dow, dow_ok = parse_field(parts[4], 0, 7, err);
    if !dow_ok { return s, false; }
    s.day_of_week = dow;
    if s.day_of_week.allowed[7] { s.day_of_week.allowed[0] = true; }
    let minute, minute_ok = parse_field(parts[0], 0, 59, err);
    if !minute_ok { return s, false; }
    s.minute = minute;
    let hour, hour_ok = parse_field(parts[1], 0, 23, err);
    if !hour_ok { return s, false; }
    s.hour = hour;
    let dom, dom_ok = parse_field(parts[2], 1, 31, err);
    if !dom_ok { return s, false; }
    s.day_of_month = dom;
    let month, month_ok = parse_field(parts[3], 1, 12, err);
    if !month_ok { return s, false; }
    s.month = month;
    // ^ Only a day of month alone can name no real date, like February 30.
    let longest: i64[13] = [0, 31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    var some_date = false;
    for m in 1..13 {
        if s.month.allowed[m] {
            for day in 1..longest[m] + 1 {
                if s.day_of_month.allowed[day] { some_date = true; }
            }
        }
    }
    if s.day_of_month.restricted && !s.day_of_week.restricted && !some_date {
        format(err, "cron '", input, "' names no date that exists");
        return s, false;
    }
    return s, true;
}

fn date_matches(s: Schedule&, t: LocalTime) -> bool {
    let dom = s.day_of_month.allowed[t.day_of_month];
    let dow = s.day_of_week.allowed[t.day_of_week];
    let day = if s.day_of_month.restricted && s.day_of_week.restricted { dom || dow } else { dom && dow };
    return s.month.allowed[t.month] && day;
}

fn matches(s: Schedule&, t: LocalTime) -> bool {
    return s.minute.allowed[t.minute] && s.hour.allowed[t.hour] && date_matches(s, t);
}

// The first matching minute strictly after `epoch`, as epoch seconds.
fn next_run_after(s: Schedule&, epoch: i64) -> i64, bool {
    var candidate = (epoch / 60 + 1) * 60;
    // ^ Eight years cover the longest gap a numeric schedule has (Feb 29 over a century).
    let deadline = candidate + 8 * 366 * 24 * 3600;
    while candidate < deadline {
        let local = local_time(candidate);
        if matches(s, local) { return candidate, true; }
        // ^ Skip the rest of an hour that cannot match, else to the next allowed minute.
        let minute: i64 = local.minute;
        var next = 60;
        if date_matches(s, local) && s.hour.allowed[local.hour] {
            var m = minute + 1;
            while m < 60 { if s.minute.allowed[m] { next = m; break; } m++; }
        }
        candidate += (next - minute) * 60;
    }
    return 0, false;
}
