use chrono::{DateTime, NaiveTime, Utc, Weekday};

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
}
