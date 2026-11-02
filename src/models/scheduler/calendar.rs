use chrono::{DateTime, Datelike, Duration, NaiveTime, Utc};

use super::time_range::TimeRange;

pub fn find_available_slot(
    current_time: DateTime<Utc>,
    duration_minutes: u32,
    active_days: &[bool; 7],
    shift_start: NaiveTime,
    shift_end: NaiveTime,
    occupied_slots: &[TimeRange],
) -> Option<TimeRange> {
    let duration = Duration::minutes(i64::from(duration_minutes));
    if duration_minutes == 0 || shift_start >= shift_end || shift_end - shift_start < duration {
        return None;
    }

    let first_day = current_time.date_naive();
    let latest_occupied_day = occupied_slots
        .iter()
        .filter_map(|slot| match slot {
            TimeRange::Absolute { end, .. } => Some(end.date_naive()),
            TimeRange::WeeklyRecurring { .. } => None,
        })
        .max()
        .unwrap_or(first_day)
        .max(first_day);
    let last_day = latest_occupied_day + Duration::days(7);
    let mut day = first_day;

    while day <= last_day {
        if active_days[day.weekday().num_days_from_monday() as usize] {
            let opening = day.and_time(shift_start).and_utc();
            let closing = day.and_time(shift_end).and_utc();
            let mut candidate_start = current_time.max(opening);

            loop {
                let candidate_end = candidate_start + duration;
                if candidate_end > closing {
                    break;
                }

                let overlapping_end = occupied_slots.iter().find_map(|slot| match slot {
                    TimeRange::Absolute { start, end }
                        if candidate_start < *end && *start < candidate_end =>
                    {
                        Some(*end)
                    }
                    TimeRange::WeeklyRecurring {
                        day: recurring_day,
                        start_time,
                        end_time,
                    } if day.weekday() == *recurring_day
                        && candidate_start.time() < *end_time
                        && *start_time < candidate_end.time() =>
                    {
                        Some(day.and_time(*end_time).and_utc())
                    }
                    _ => None,
                });

                match overlapping_end {
                    Some(end) => candidate_start = end,
                    None => {
                        return Some(TimeRange::Absolute {
                            start: candidate_start,
                            end: candidate_end,
                        });
                    }
                }
            }
        }

        day += Duration::days(1);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn finds_next_open_day_after_hours() {
        let current = Utc.with_ymd_and_hms(2026, 10, 30, 18, 0, 0).unwrap();
        let mut active_days = [false; 7];
        active_days[..5].fill(true);
        let slot = find_available_slot(
            current,
            60,
            &active_days,
            NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            NaiveTime::from_hms_opt(17, 0, 0).unwrap(),
            &[],
        )
        .unwrap();

        assert_eq!(
            slot,
            TimeRange::Absolute {
                start: Utc.with_ymd_and_hms(2026, 11, 2, 9, 0, 0).unwrap(),
                end: Utc.with_ymd_and_hms(2026, 11, 2, 10, 0, 0).unwrap(),
            }
        );
    }

    #[test]
    fn moves_candidate_past_overlapping_reservation() {
        let current = Utc.with_ymd_and_hms(2026, 10, 26, 9, 0, 0).unwrap();
        let occupied = [TimeRange::Absolute {
            start: current,
            end: Utc.with_ymd_and_hms(2026, 10, 26, 11, 0, 0).unwrap(),
        }];
        let slot = find_available_slot(
            current,
            60,
            &[true; 7],
            NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            NaiveTime::from_hms_opt(17, 0, 0).unwrap(),
            &occupied,
        )
        .unwrap();

        assert_eq!(
            slot,
            TimeRange::Absolute {
                start: Utc.with_ymd_and_hms(2026, 10, 26, 11, 0, 0).unwrap(),
                end: Utc.with_ymd_and_hms(2026, 10, 26, 12, 0, 0).unwrap(),
            }
        );
    }

    #[test]
    fn skips_weekly_recurring_reservation() {
        let current = Utc.with_ymd_and_hms(2026, 10, 26, 9, 0, 0).unwrap();
        let occupied = [TimeRange::WeeklyRecurring {
            day: current.weekday(),
            start_time: NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            end_time: NaiveTime::from_hms_opt(11, 0, 0).unwrap(),
        }];
        let slot = find_available_slot(
            current,
            60,
            &[true; 7],
            NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            NaiveTime::from_hms_opt(17, 0, 0).unwrap(),
            &occupied,
        )
        .unwrap();

        assert_eq!(
            slot,
            TimeRange::Absolute {
                start: Utc.with_ymd_and_hms(2026, 10, 26, 11, 0, 0).unwrap(),
                end: Utc.with_ymd_and_hms(2026, 10, 26, 12, 0, 0).unwrap(),
            }
        );
    }
}
