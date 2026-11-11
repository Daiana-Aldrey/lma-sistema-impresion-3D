use chrono::{DateTime, Datelike, Duration, NaiveTime, Utc, Weekday};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimeRange {
    Absolute {
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    },
    #[allow(dead_code)]
    WeeklyRecurring {
        day: Weekday,
        start_time: NaiveTime,
        end_time: NaiveTime,
    },
}

impl TimeRange {
    pub fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (
                TimeRange::Absolute { start: s1, end: e1 },
                TimeRange::Absolute { start: s2, end: e2 },
            ) => s1 < e2 && s2 < e1,

            (
                TimeRange::WeeklyRecurring {
                    day: d1,
                    start_time: s1,
                    end_time: e1,
                },
                TimeRange::WeeklyRecurring {
                    day: d2,
                    start_time: s2,
                    end_time: e2,
                },
            ) => d1 == d2 && s1 < e2 && s2 < e1,

            _ => false,
        }
    }

    /// Si este turno se superpone con [start, end), hasta cuándo lo bloquea. Un bloqueo
    /// semanal se mira en cada día que abarca el intervalo (una impresión larga puede
    /// cruzar varios días).
    pub fn blocks_until(&self, start: DateTime<Utc>, end: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            TimeRange::Absolute {
                start: slot_start,
                end: slot_end,
            } => (*slot_start < end && start < *slot_end).then_some(*slot_end),
            TimeRange::WeeklyRecurring {
                day,
                start_time,
                end_time,
            } => {
                let mut date = start.date_naive();
                while date <= end.date_naive() {
                    if date.weekday() == *day {
                        let blocked_start = date.and_time(*start_time).and_utc();
                        let blocked_end = date.and_time(*end_time).and_utc();
                        if blocked_start < end && start < blocked_end {
                            return Some(blocked_end);
                        }
                    }
                    date += Duration::days(1);
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn test_consecutive_overlap_true() {
        let s1 = Utc.with_ymd_and_hms(2026, 10, 22, 10, 0, 0).unwrap();
        let e1 = Utc.with_ymd_and_hms(2026, 10, 22, 12, 0, 0).unwrap();
        let r1 = TimeRange::Absolute { start: s1, end: e1 };

        let s2 = Utc.with_ymd_and_hms(2026, 10, 22, 11, 0, 0).unwrap();
        let e2 = Utc.with_ymd_and_hms(2026, 10, 22, 13, 0, 0).unwrap();
        let r2 = TimeRange::Absolute { start: s2, end: e2 };

        assert!(r1.overlaps(&r2));
    }

    #[test]
    fn test_consecutive_overlap_false() {
        let s1 = Utc.with_ymd_and_hms(2026, 10, 22, 10, 0, 0).unwrap();
        let e1 = Utc.with_ymd_and_hms(2026, 10, 22, 12, 0, 0).unwrap();
        let r1 = TimeRange::Absolute { start: s1, end: e1 };

        let s3 = Utc.with_ymd_and_hms(2026, 10, 22, 12, 0, 0).unwrap();
        let e3 = Utc.with_ymd_and_hms(2026, 10, 22, 14, 0, 0).unwrap();
        let r3 = TimeRange::Absolute { start: s3, end: e3 };

        assert!(!r1.overlaps(&r3));
    }

    #[test]
    fn blocks_until_returns_end_of_overlapping_slot() {
        let at = |hour| Utc.with_ymd_and_hms(2026, 10, 26, hour, 0, 0).unwrap();
        let absolute = TimeRange::Absolute { start: at(10), end: at(12) };
        assert_eq!(absolute.blocks_until(at(11), at(13)), Some(at(12)));
        assert_eq!(absolute.blocks_until(at(12), at(13)), None);

        // El 26/10/2026 es lunes; una impresión del domingo al martes cruza el bloqueo.
        let weekly = TimeRange::WeeklyRecurring {
            day: Weekday::Mon,
            start_time: NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            end_time: NaiveTime::from_hms_opt(11, 0, 0).unwrap(),
        };
        let sunday = Utc.with_ymd_and_hms(2026, 10, 25, 20, 0, 0).unwrap();
        let tuesday = Utc.with_ymd_and_hms(2026, 10, 27, 8, 0, 0).unwrap();
        assert_eq!(weekly.blocks_until(sunday, tuesday), Some(at(11)));
        assert_eq!(weekly.blocks_until(at(11), at(15)), None);
    }
}
