// Port of crates/wsx-core/src/routine/cron.rs: five-field cron (minute hour
// day-of-month month day-of-week) on the local clock: `*`, numbers, `a-b`,
// lists and `/step`; day of week 0-7, 0 and 7 are Sunday. When both day
// fields are restricted, a day matching either runs, as in Vixie cron.
import Darwin

enum Cron {
    struct Invalid: Error, Equatable {
        let message: String
    }

    struct LocalTime: Equatable, Sendable {
        var minute: UInt8
        var hour: UInt8
        var dayOfMonth: UInt8
        var month: UInt8
        var dayOfWeek: UInt8

        static func at(_ epoch: Int64) -> LocalTime {
            var time = time_t(epoch)
            // ^ A time the zone cannot tell reads as an all-zero tm.
            var out = tm()
            localtime_r(&time, &out)
            return LocalTime(
                minute: UInt8(out.tm_min), hour: UInt8(out.tm_hour), dayOfMonth: UInt8(out.tm_mday),
                month: UInt8(out.tm_mon + 1), dayOfWeek: UInt8(out.tm_wday))
        }
    }

    struct Field: Equatable, Sendable {
        var allowed: [Bool]
        var restricted: Bool
    }

    struct Schedule: Equatable, Sendable {
        var minute: Field
        var hour: Field
        var dayOfMonth: Field
        var month: Field
        var dayOfWeek: Field

        static func parse(_ input: String) throws(Invalid) -> Schedule {
            let parts = input.split(whereSeparator: { $0.isWhitespace })
            guard parts.count == 5 else {
                throw Invalid(message: "cron must contain exactly five fields")
            }
            var dayOfWeek = try parseField(parts[4], 0, 7)
            if dayOfWeek.allowed[7] {
                dayOfWeek.allowed[0] = true
            }
            let schedule = Schedule(
                minute: try parseField(parts[0], 0, 59),
                hour: try parseField(parts[1], 0, 23),
                dayOfMonth: try parseField(parts[2], 1, 31),
                month: try parseField(parts[3], 1, 12),
                dayOfWeek: dayOfWeek)
            // ^ Only a day of month alone can name no real date, like February 30.
            let longest = [0, 31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
            let someDate = (1...12).contains { month in
                schedule.month.allowed[month]
                    && (1...longest[month]).contains { schedule.dayOfMonth.allowed[$0] }
            }
            if schedule.dayOfMonth.restricted && !schedule.dayOfWeek.restricted && !someDate {
                throw Invalid(message: "cron '\(input)' names no date that exists")
            }
            return schedule
        }

        func matches(_ t: LocalTime) -> Bool {
            minute.allowed[Int(t.minute)] && hour.allowed[Int(t.hour)] && dateMatches(t)
        }

        private func dateMatches(_ t: LocalTime) -> Bool {
            let dom = dayOfMonth.allowed[Int(t.dayOfMonth)]
            let dow = dayOfWeek.allowed[Int(t.dayOfWeek)]
            let day = dayOfMonth.restricted && dayOfWeek.restricted ? dom || dow : dom && dow
            return month.allowed[Int(t.month)] && day
        }

        /// The first matching minute strictly after `epoch`, as epoch seconds.
        func nextRun(after epoch: Int64) -> Int64? {
            var candidate = (epoch / 60 + 1) * 60
            // ^ Eight years cover the longest gap a numeric schedule has (Feb 29 over a century).
            let deadline = candidate + 8 * 366 * 24 * 3600
            while candidate < deadline {
                let local = LocalTime.at(candidate)
                if matches(local) {
                    return candidate
                }
                // ^ Skip the rest of an hour that cannot match, else to the next allowed minute.
                let now = Int(local.minute)
                var next = 60
                if dateMatches(local) && hour.allowed[Int(local.hour)] {
                    next = (now + 1..<60).first { minute.allowed[$0] } ?? 60
                }
                candidate += Int64(next - now) * 60
            }
            return nil
        }
    }

    private static func parseField(_ text: Substring, _ min: UInt8, _ max: UInt8) throws(Invalid) -> Field {
        var allowed = [Bool](repeating: false, count: Int(max) + 1)
        var restricted = true
        for item in text.split(separator: ",", omittingEmptySubsequences: false) {
            var base = item
            var step: UInt8? = nil
            if let slash = item.firstIndex(of: "/") {
                guard let value = UInt8(item[item.index(after: slash)...]), value > 0 else {
                    throw Invalid(message: "invalid step in '\(item)'")
                }
                step = value
                base = item[..<slash]
            }
            let start: UInt8
            let end: UInt8
            if base == "*" {
                restricted = false
                (start, end) = (min, max)
            } else if let dash = base.firstIndex(of: "-") {
                start = try number(base[..<dash], min, max)
                end = try number(base[base.index(after: dash)...], min, max)
            } else {
                start = try number(base, min, max)
                end = step == nil ? start : max
            }
            if start > end {
                throw Invalid(message: "descending range '\(base)'")
            }
            for value in stride(from: Int(start), through: Int(end), by: Int(step ?? 1)) {
                allowed[value] = true
            }
        }
        return Field(allowed: allowed, restricted: restricted)
    }

    private static func number(_ text: Substring, _ min: UInt8, _ max: UInt8) throws(Invalid) -> UInt8 {
        guard let value = UInt8(text), (min...max).contains(value) else {
            throw Invalid(message: "invalid cron number '\(text)', expected \(min)-\(max)")
        }
        return value
    }
}
