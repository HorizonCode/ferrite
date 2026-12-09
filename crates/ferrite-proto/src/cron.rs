//! Minimal five-field cron parser used by `cron_restart` and log rotation.

use jiff::civil::{DateTime, Weekday};
use jiff::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CronExpr {
    pub source: String,
    minute: Vec<u32>,
    hour: Vec<u32>,
    dom: Vec<u32>,
    month: Vec<u32>,
    dow: Vec<u32>,
    dom_restricted: bool,
    dow_restricted: bool,
}

impl CronExpr {
    pub fn parse(source: &str) -> Result<Self, String> {
        let fields: Vec<&str> = source.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(format!(
                "cron expression `{source}` must have 5 fields, found {}",
                fields.len()
            ));
        }
        let minute = parse_field(fields[0], 0, 59)?;
        let hour = parse_field(fields[1], 0, 23)?;
        let dom = parse_field(fields[2], 1, 31)?;
        let month = parse_field(fields[3], 1, 12)?;
        let mut dow = parse_field(fields[4], 0, 7)?;
        for d in dow.iter_mut() {
            if *d == 7 {
                *d = 0;
            }
        }
        dow.sort_unstable();
        dow.dedup();
        Ok(CronExpr {
            source: source.to_string(),
            minute,
            hour,
            dom,
            month,
            dow,
            dom_restricted: fields[2] != "*",
            dow_restricted: fields[4] != "*",
        })
    }

    pub fn matches(&self, dt: &DateTime) -> bool {
        if !self.minute.contains(&(dt.minute() as u32))
            || !self.hour.contains(&(dt.hour() as u32))
            || !self.month.contains(&(dt.month() as u32))
        {
            return false;
        }
        let dom_ok = self.dom.contains(&(dt.day() as u32));
        let dow_ok = self.dow.contains(&weekday_number(dt.weekday()));
        if self.dom_restricted && self.dow_restricted {
            dom_ok || dow_ok
        } else {
            dom_ok && dow_ok
        }
    }

    /// First matching minute strictly after `from`.
    pub fn next_after(&self, from: DateTime) -> Option<DateTime> {
        let base = from.with().second(0).subsec_nanosecond(0).build().ok()?;
        let minute = Span::new().minutes(1);
        let mut cur = base.checked_add(minute).ok()?;
        // Four years of minutes covers every valid cron expression.
        for _ in 0..(4 * 366 * 24 * 60) {
            if self.matches(&cur) {
                return Some(cur);
            }
            cur = cur.checked_add(minute).ok()?;
        }
        None
    }

    pub fn next_from_now(&self) -> Option<DateTime> {
        self.next_after(jiff::ZonedDateTime::now().datetime())
    }

    /// Next fire time in `tz`. A local time that DST skips is moved forward to
    /// the first valid time, the same way a clock does.
    pub fn next_in(
        &self,
        now: &jiff::ZonedDateTime,
        tz: &jiff::tz::TimeZone,
    ) -> Option<jiff::ZonedDateTime> {
        let next = self.next_after(now.datetime())?;
        tz.to_zoned_datetime(next).ok()
    }
}

fn weekday_number(day: Weekday) -> u32 {
    match day {
        Weekday::Sunday => 0,
        Weekday::Monday => 1,
        Weekday::Tuesday => 2,
        Weekday::Wednesday => 3,
        Weekday::Thursday => 4,
        Weekday::Friday => 5,
        Weekday::Saturday => 6,
    }
}

fn parse_field(field: &str, min: u32, max: u32) -> Result<Vec<u32>, String> {
    let mut out: Vec<u32> = Vec::new();
    for part in field.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err("empty cron field segment".into());
        }
        let (range_part, step) = match part.split_once('/') {
            Some((r, s)) => {
                let step: u32 = s
                    .parse()
                    .map_err(|_| format!("invalid cron step `{s}` in `{field}`"))?;
                if step == 0 {
                    return Err(format!("cron step must be > 0 in `{field}`"));
                }
                (r, step)
            }
            None => (part, 1),
        };
        let (lo, hi) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let a: u32 = a
                .parse()
                .map_err(|_| format!("invalid cron range `{range_part}`"))?;
            let b: u32 = b
                .parse()
                .map_err(|_| format!("invalid cron range `{range_part}`"))?;
            (a, b)
        } else {
            let v: u32 = range_part
                .parse()
                .map_err(|_| format!("invalid cron value `{range_part}`"))?;
            if part.contains('/') {
                (v, max)
            } else {
                (v, v)
            }
        };
        if lo > hi || lo < min || hi > max {
            return Err(format!(
                "cron value out of range in `{field}` (allowed {min}-{max})"
            ));
        }
        let mut v = lo;
        while v <= hi {
            out.push(v);
            v += step;
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(s: &str) -> DateTime {
        s.parse().unwrap()
    }

    #[test]
    fn parses_and_matches_daily_midnight() {
        let c = CronExpr::parse("0 0 * * *").unwrap();
        assert!(c.matches(&dt("2024-05-06T00:00:00")));
        assert!(!c.matches(&dt("2024-05-06T00:01:00")));
        assert_eq!(
            c.next_after(dt("2024-05-06T00:00:00")).unwrap(),
            dt("2024-05-07T00:00:00")
        );
    }

    #[test]
    fn steps_and_ranges() {
        let c = CronExpr::parse("*/15 * * * *").unwrap();
        assert!(c.matches(&dt("2024-01-01T10:45:00")));
        assert!(!c.matches(&dt("2024-01-01T10:46:00")));

        let weekdays = CronExpr::parse("0 9-17 * * 1-5").unwrap();
        // 2024-05-06 is a Monday.
        assert!(weekdays.matches(&dt("2024-05-06T09:00:00")));
        assert!(weekdays.matches(&dt("2024-05-10T17:00:00")));
        assert!(!weekdays.matches(&dt("2024-05-11T09:00:00")));
    }

    #[test]
    fn dow_seven_means_sunday() {
        let c = CronExpr::parse("0 0 * * 7").unwrap();
        assert!(c.matches(&dt("2024-05-12T00:00:00")));
    }

    #[test]
    fn rejects_bad_expressions() {
        assert!(CronExpr::parse("* * *").is_err());
        assert!(CronExpr::parse("60 * * * *").is_err());
        assert!(CronExpr::parse("*/0 * * * *").is_err());
    }

    #[test]
    fn next_run_crosses_days() {
        let c = CronExpr::parse("30 2 * * *").unwrap();
        assert_eq!(
            c.next_after(dt("2024-01-31T23:00:00")).unwrap(),
            dt("2024-02-01T02:30:00")
        );
    }

    #[test]
    fn spring_forward_moves_a_skipped_time_forward() {
        // New York skips 02:00-03:00 on 2026-03-08.
        let tz = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let now = tz.to_zoned_datetime(dt("2026-03-08T01:00:00")).unwrap();
        let c = CronExpr::parse("30 2 * * *").unwrap();

        // Cron works on civil time, so the next match is still 02:30.
        assert_eq!(
            c.next_after(now.datetime()).unwrap(),
            dt("2026-03-08T02:30:00")
        );

        // 02:30 does not exist that day, so it runs at 03:30 EDT.
        let next = c.next_in(&now, &tz).unwrap();
        assert_eq!(next.date(), jiff::civil::date(2026, 3, 8));
        assert_eq!(next.hour(), 3);
        assert_eq!(next.minute(), 30);
        assert_eq!(next.offset().seconds(), -4 * 3600);
    }
}
