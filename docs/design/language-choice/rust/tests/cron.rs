//! The checks every port of the cron sample runs (TZ=UTC).
use sample::cron::{CronSchedule, LocalTime};

fn error_of(text: &str) -> String {
    CronSchedule::parse(text).unwrap_err().0
}

fn at(minute: u8, hour: u8, day_of_month: u8, month: u8, day_of_week: u8) -> LocalTime {
    LocalTime {
        minute,
        hour,
        day_of_month,
        month,
        day_of_week,
    }
}

#[test]
fn parses_and_refuses() {
    assert!(CronSchedule::parse("* * * * *").is_ok());
    assert!(CronSchedule::parse("0,15,30-45/5 */2 1-15 1,6 1-5").is_ok());
    assert_eq!(error_of("* * * *"), "cron must contain exactly five fields");
    assert_eq!(
        error_of("60 * * * *"),
        "invalid cron number '60', expected 0-59"
    );
    assert_eq!(error_of("*/0 * * * *"), "invalid step in '*/0'");
    assert_eq!(error_of("5-1 * * * *"), "descending range '5-1'");
    assert_eq!(
        error_of("0 0 30 2 *"),
        "cron '0 0 30 2 *' names no date that exists"
    );
    assert!(CronSchedule::parse("0 0 30 2 1").is_ok());
}

#[test]
fn matches_days() {
    let work = CronSchedule::parse("*/15 9-17 * * 1-5").unwrap();
    assert!(work.matches(at(30, 9, 14, 12, 1)));
    assert!(!work.matches(at(30, 9, 13, 12, 0)));
    assert!(!work.matches(at(31, 9, 14, 12, 1)));
    let seven = CronSchedule::parse("0 0 * * 7").unwrap();
    assert!(seven.matches(at(0, 0, 13, 12, 0)));
    let either = CronSchedule::parse("0 0 1 * 1").unwrap();
    assert!(either.matches(at(0, 0, 14, 12, 1)) && either.matches(at(0, 0, 1, 12, 3)));
}

#[test]
fn finds_the_next_run() {
    // 2026-12-16 00:00:30 UTC.
    let every = CronSchedule::parse("*/20 * * * *").unwrap();
    assert_eq!(every.next_run_after(1797379230), Some(1797380400));
    let leap = CronSchedule::parse("0 0 29 2 *").unwrap();
    assert_eq!(leap.next_run_after(1797379230), Some(1835395200));
}
