// The checks every port of the cron sample runs (TZ=UTC).
func checks() -> Int {
    var failed = 0
    func check(_ what: String, _ ok: Bool) {
        if !ok {
            failed += 1
            print("FAIL \(what)")
        }
    }
    func parses(_ text: String) -> Bool {
        (try? Cron.Schedule.parse(text)) != nil
    }
    func errorOf(_ text: String) -> String {
        do {
            _ = try Cron.Schedule.parse(text)
            return ""
        } catch {
            return error.message
        }
    }
    func at(_ minute: UInt8, _ hour: UInt8, _ dayOfMonth: UInt8, _ month: UInt8, _ dayOfWeek: UInt8) -> Cron.LocalTime {
        Cron.LocalTime(minute: minute, hour: hour, dayOfMonth: dayOfMonth, month: month, dayOfWeek: dayOfWeek)
    }
    check("every minute parses", parses("* * * * *"))
    check("lists, ranges and steps parse", parses("0,15,30-45/5 */2 1-15 1,6 1-5"))
    check("four fields are refused", errorOf("* * * *") == "cron must contain exactly five fields")
    check("a number out of range is refused", errorOf("60 * * * *") == "invalid cron number '60', expected 0-59")
    check("a zero step is refused", errorOf("*/0 * * * *") == "invalid step in '*/0'")
    check("a descending range is refused", errorOf("5-1 * * * *") == "descending range '5-1'")
    check("February 30 is refused", errorOf("0 0 30 2 *") == "cron '0 0 30 2 *' names no date that exists")
    check("February 30 with a weekday is kept", parses("0 0 30 2 1"))
    if let work = try? Cron.Schedule.parse("*/15 9-17 * * 1-5") {
        check("Monday 09:30 matches", work.matches(at(30, 9, 14, 12, 1)))
        check("Sunday does not match", !work.matches(at(30, 9, 13, 12, 0)))
        check("09:31 does not match", !work.matches(at(31, 9, 14, 12, 1)))
    } else {
        check("the work-hours schedule parses", false)
    }
    check("day 7 is Sunday", (try? Cron.Schedule.parse("0 0 * * 7"))?.matches(at(0, 0, 13, 12, 0)) == true)
    let either = try? Cron.Schedule.parse("0 0 1 * 1")
    check(
        "both day fields restricted: either day runs",
        either?.matches(at(0, 0, 14, 12, 1)) == true && either?.matches(at(0, 0, 1, 12, 3)) == true)
    // 2026-12-16 00:00:30 UTC.
    check(
        "the next run is the next 20-minute mark",
        (try? Cron.Schedule.parse("*/20 * * * *"))?.nextRun(after: 1_797_379_230) == 1_797_380_400)
    check(
        "February 29 is found in 2028",
        (try? Cron.Schedule.parse("0 0 29 2 *"))?.nextRun(after: 1_797_379_230) == 1_835_395_200)
    return failed
}
