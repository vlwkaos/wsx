// Package cron is crates/wsx-core/src/routine/cron.rs in Go, with its two outside names (the
// error and the local clock) inlined.
//
// Five-field cron (minute hour day-of-month month day-of-week) on the local clock: `*`,
// numbers, `a-b`, lists and `/step`; day of week 0-7, 0 and 7 are Sunday. When both day
// fields are restricted, a day matching either runs, as in Vixie cron.
package cron

import (
	"errors"
	"fmt"
	"strconv"
	"strings"
	"time"
)

type LocalTime struct {
	Minute, Hour, DayOfMonth, Month, DayOfWeek uint8
}

// At reads epoch seconds on the local clock with the time package, so the sample needs no cgo.
func At(epoch int64) LocalTime {
	t := time.Unix(epoch, 0)
	return LocalTime{uint8(t.Minute()), uint8(t.Hour()), uint8(t.Day()), uint8(t.Month()), uint8(t.Weekday())}
}

type cronField struct {
	allowed    []bool
	restricted bool
}

type Schedule struct {
	minute, hour, dayOfMonth, month, dayOfWeek cronField
}

var longest = [13]int{0, 31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31}

func Parse(input string) (*Schedule, error) {
	parts := strings.Fields(input)
	if len(parts) != 5 {
		return nil, errors.New("cron must contain exactly five fields")
	}
	bounds := [5][2]int{{0, 59}, {0, 23}, {1, 31}, {1, 12}, {0, 7}}
	var fields [5]cronField
	// ^ The day of week is read first, as in the Rust.
	for _, i := range [5]int{4, 0, 1, 2, 3} {
		field, err := parseField(parts[i], bounds[i][0], bounds[i][1])
		if err != nil {
			return nil, err
		}
		fields[i] = field
	}
	s := &Schedule{fields[0], fields[1], fields[2], fields[3], fields[4]}
	if s.dayOfWeek.allowed[7] {
		s.dayOfWeek.allowed[0] = true
	}
	// ^ Only a day of month alone can name no real date, like February 30.
	someDate := false
	for month := 1; month <= 12; month++ {
		for day := 1; day <= longest[month]; day++ {
			someDate = someDate || s.month.allowed[month] && s.dayOfMonth.allowed[day]
		}
	}
	if s.dayOfMonth.restricted && !s.dayOfWeek.restricted && !someDate {
		return nil, fmt.Errorf("cron '%s' names no date that exists", input)
	}
	return s, nil
}

func (s *Schedule) Matches(t LocalTime) bool {
	return s.minute.allowed[t.Minute] && s.hour.allowed[t.Hour] && s.dateMatches(t)
}

func (s *Schedule) dateMatches(t LocalTime) bool {
	dom := s.dayOfMonth.allowed[t.DayOfMonth]
	dow := s.dayOfWeek.allowed[t.DayOfWeek]
	day := dom && dow
	if s.dayOfMonth.restricted && s.dayOfWeek.restricted {
		day = dom || dow
	}
	return s.month.allowed[t.Month] && day
}

// NextRunAfter is the first matching minute strictly after epoch, as epoch seconds.
func (s *Schedule) NextRunAfter(epoch int64) (int64, bool) {
	candidate := (epoch/60 + 1) * 60
	// ^ Eight years cover the longest gap a numeric schedule has (Feb 29 over a century).
	deadline := candidate + 8*366*24*3600
	for candidate < deadline {
		t := At(candidate)
		if s.Matches(t) {
			return candidate, true
		}
		// ^ Skip the rest of an hour that cannot match, else to the next allowed minute.
		next := 60
		if s.dateMatches(t) && s.hour.allowed[t.Hour] {
			for m := int(t.Minute) + 1; m < 60; m++ {
				if s.minute.allowed[m] {
					next = m
					break
				}
			}
		}
		candidate += int64(next-int(t.Minute)) * 60
	}
	return 0, false
}

func parseField(text string, min, max int) (cronField, error) {
	field := cronField{allowed: make([]bool, max+1), restricted: true}
	for _, item := range strings.Split(text, ",") {
		base, stepText, hasStep := strings.Cut(item, "/")
		step := 1
		if hasStep {
			var ok bool
			if step, ok = parseByte(stepText); !ok || step == 0 {
				return field, fmt.Errorf("invalid step in '%s'", item)
			}
		}
		start, end := min, max
		if base == "*" {
			field.restricted = false
		} else if a, b, isRange := strings.Cut(base, "-"); isRange {
			var err error
			if start, err = parseNumber(a, min, max); err != nil {
				return field, err
			}
			if end, err = parseNumber(b, min, max); err != nil {
				return field, err
			}
		} else {
			value, err := parseNumber(base, min, max)
			if err != nil {
				return field, err
			}
			start = value
			if !hasStep {
				end = value
			}
		}
		if start > end {
			return field, fmt.Errorf("descending range '%s'", base)
		}
		for value := start; value <= end; value += step {
			field.allowed[value] = true
		}
	}
	return field, nil
}

func parseNumber(text string, min, max int) (int, error) {
	value, ok := parseByte(text)
	if !ok || value < min || value > max {
		return 0, fmt.Errorf("invalid cron number '%s', expected %d-%d", text, min, max)
	}
	return value, nil
}

// ^ Rust's u8 parse: digits with one optional leading plus.
func parseByte(text string) (int, bool) {
	value, err := strconv.ParseUint(strings.TrimPrefix(text, "+"), 10, 8)
	return int(value), err == nil
}
