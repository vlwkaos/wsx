// The checks every port of the cron sample runs (TZ=UTC).
package cron

import "testing"

func errorOf(text string) string {
	if _, err := Parse(text); err != nil {
		return err.Error()
	}
	return ""
}

func parsed(t *testing.T, text string) *Schedule {
	s, err := Parse(text)
	if err != nil {
		t.Fatalf("%s: %v", text, err)
	}
	return s
}

func moment(minute, hour, dayOfMonth, month, dayOfWeek uint8) LocalTime {
	return LocalTime{minute, hour, dayOfMonth, month, dayOfWeek}
}

func TestParsesAndRefuses(t *testing.T) {
	parsed(t, "* * * * *")
	parsed(t, "0,15,30-45/5 */2 1-15 1,6 1-5")
	parsed(t, "0 0 30 2 1")
	for _, refused := range [][2]string{
		{"* * * *", "cron must contain exactly five fields"},
		{"60 * * * *", "invalid cron number '60', expected 0-59"},
		{"*/0 * * * *", "invalid step in '*/0'"},
		{"5-1 * * * *", "descending range '5-1'"},
		{"0 0 30 2 *", "cron '0 0 30 2 *' names no date that exists"},
	} {
		if got := errorOf(refused[0]); got != refused[1] {
			t.Errorf("%s: %q, want %q", refused[0], got, refused[1])
		}
	}
}

func TestMatchesDays(t *testing.T) {
	work := parsed(t, "*/15 9-17 * * 1-5")
	if !work.Matches(moment(30, 9, 14, 12, 1)) || work.Matches(moment(30, 9, 13, 12, 0)) || work.Matches(moment(31, 9, 14, 12, 1)) {
		t.Error("work hours")
	}
	if !parsed(t, "0 0 * * 7").Matches(moment(0, 0, 13, 12, 0)) {
		t.Error("day 7 is Sunday")
	}
	either := parsed(t, "0 0 1 * 1")
	if !either.Matches(moment(0, 0, 14, 12, 1)) || !either.Matches(moment(0, 0, 1, 12, 3)) {
		t.Error("either day field")
	}
}

func TestFindsTheNextRun(t *testing.T) {
	// 2026-12-16 00:00:30 UTC.
	if next, ok := parsed(t, "*/20 * * * *").NextRunAfter(1797379230); !ok || next != 1797380400 {
		t.Errorf("every 20 minutes: %d", next)
	}
	if next, ok := parsed(t, "0 0 29 2 *").NextRunAfter(1797379230); !ok || next != 1835395200 {
		t.Errorf("leap day: %d", next)
	}
}
