use jiff::{tz::TimeZone, Timestamp, ZonedDateTime};

pub fn normalize_ts_ms(ts: i64) -> i64 {
    if ts <= 0 {
        0
    } else if ts < 10_000_000_000 {
        ts.saturating_mul(1000)
    } else {
        ts
    }
}

fn datetime_in_tz(ts: i64, tz: &TimeZone) -> Option<ZonedDateTime> {
    let ms = normalize_ts_ms(ts);
    if ms <= 0 {
        return None;
    }
    Timestamp::from_millisecond(ms)
        .ok()
        .map(|instant| instant.to_zoned_datetime(tz.clone()))
}

fn message_time_in(ts: i64, tz: &TimeZone) -> String {
    datetime_in_tz(ts, tz)
        .map(|dt| format!("{:02}:{:02}", dt.hour(), dt.minute()))
        .unwrap_or_default()
}

pub fn local_datetime(ts: i64) -> Option<ZonedDateTime> {
    datetime_in_tz(ts, &TimeZone::system())
}

pub fn message_time(ts: i64) -> String {
    message_time_in(ts, &TimeZone::system())
}

/// Sidebar timestamps switch at an elapsed 24 hours, not at local midnight.
pub fn sidebar_time_at(ts: i64, now: i64) -> String {
    sidebar_time_in(ts, now, TimeZone::system())
}

pub fn sidebar_time_in(ts: i64, now: i64, tz: TimeZone) -> String {
    let ts_ms = normalize_ts_ms(ts);
    let now_ms = normalize_ts_ms(now);
    let Some(date) = datetime_in_tz(ts_ms, &tz) else {
        return String::new();
    };
    if now_ms.saturating_sub(ts_ms) < 86_400_000 {
        return format!("{:02}:{:02}", date.hour(), date.minute());
    }
    let same_year =
        datetime_in_tz(now_ms, &tz).is_some_and(|current| current.year() == date.year());
    if same_year {
        format!("{:02}/{:02}", date.day(), date.month())
    } else {
        format!("{:02}/{:02}/{:04}", date.day(), date.month(), date.year())
    }
}

fn local_day_in(ts: i64, tz: &TimeZone) -> Option<i64> {
    datetime_in_tz(ts, tz)
        .map(|dt| i64::from((dt.date() - jiff::civil::date(1970, 1, 1)).get_days()))
}

pub fn local_day(ts: i64) -> Option<i64> {
    local_day_in(ts, &TimeZone::system())
}

pub fn now_clock() -> String {
    let now = ZonedDateTime::now();
    format!("{:02}:{:02}:{:02}", now.hour(), now.minute(), now.second())
}

/// Return the current Unix timestamp in milliseconds (`0` if system clock precedes `UNIX_EPOCH`).
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Return the current Unix timestamp in nanoseconds (`0` if system clock precedes `UNIX_EPOCH`).
pub fn now_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Return the current Unix timestamp in seconds (`0` if system clock precedes `UNIX_EPOCH`).
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz;

    #[test]
    fn normalize_ts_ms_returns_zero_when_non_positive() {
        for ts in [i64::MIN, -1, 0] {
            assert_eq!(normalize_ts_ms(ts), 0, "timestamp {ts}");
        }
    }

    #[test]
    fn normalize_ts_ms_scales_seconds_when_below_threshold() {
        assert_eq!(normalize_ts_ms(1), 1_000);
        assert_eq!(normalize_ts_ms(1_793_425_680), 1_793_425_680_000);
        assert_eq!(normalize_ts_ms(9_999_999_999), 9_999_999_999_000);
    }

    #[test]
    fn normalize_ts_ms_preserves_millis_when_at_or_above_threshold() {
        assert_eq!(normalize_ts_ms(10_000_000_000), 10_000_000_000);
        assert_eq!(normalize_ts_ms(1_793_425_680_000), 1_793_425_680_000);
        assert_eq!(normalize_ts_ms(i64::MAX), i64::MAX);
    }

    #[test]
    fn message_time_when_seconds_and_milliseconds_represent_same_instant() {
        let tz = tz::offset(7).to_time_zone();
        assert_eq!(message_time_in(1793467800, &tz), "00:30");
        assert_eq!(message_time_in(1793467800000, &tz), "00:30");
    }

    #[test]
    fn message_time_when_timezone_changes_across_midnight() {
        let east = tz::offset(7).to_time_zone();
        let west = tz::offset(-5).to_time_zone();
        let utc = TimeZone::UTC;
        assert_eq!(message_time_in(1793467800000, &east), "00:30");
        assert_eq!(message_time_in(1793467800000, &west), "12:30");
        assert_eq!(message_time_in(1793467800000, &utc), "17:30");
    }

    #[test]
    fn message_time_when_timestamp_is_invalid_or_out_of_range() {
        let tz = tz::offset(7).to_time_zone();
        for ts in [i64::MIN, -1, 0, i64::MAX] {
            assert_eq!(message_time_in(ts, &tz), "", "timestamp {ts}");
        }
    }

    #[test]
    fn message_time_in_zero_pads_when_hour_or_minute_is_single_digit() {
        let tz = tz::offset(7).to_time_zone();
        assert_eq!(message_time_in(1_772_676_300_000, &tz), "09:05");
    }

    #[test]
    fn message_time_in_applies_dst_offset_when_instant_crosses_transition() {
        let tz = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        assert_eq!(message_time_in(1_772_951_400_000, &tz), "01:30");
        assert_eq!(message_time_in(1_772_955_000_000, &tz), "03:30");
    }

    #[test]
    fn message_time_returns_empty_when_timestamp_is_invalid() {
        for ts in [0, -1, i64::MAX] {
            assert_eq!(message_time(ts), "", "timestamp {ts}");
        }
    }

    #[test]
    fn local_datetime_preserves_instant_when_timestamp_is_valid() {
        let dt_ms = local_datetime(1_793_467_800_000).unwrap();
        assert_eq!(dt_ms.timestamp().as_millisecond(), 1_793_467_800_000);
        let dt_s = local_datetime(1_793_467_800).unwrap();
        assert_eq!(dt_s.timestamp().as_millisecond(), 1_793_467_800_000);
    }

    #[test]
    fn local_datetime_returns_none_when_timestamp_is_invalid() {
        for ts in [i64::MIN, -1, 0, i64::MAX] {
            assert!(local_datetime(ts).is_none(), "timestamp {ts}");
        }
    }

    #[test]
    fn sidebar_time_at_returns_empty_when_timestamp_is_invalid() {
        assert_eq!(sidebar_time_at(0, 1_793_467_800_000), "");
        assert_eq!(sidebar_time_at(i64::MAX, 1_793_467_800_000), "");
    }

    #[test]
    fn now_clock_formats_valid_hms_when_called_from_spawned_thread() {
        let handle = std::thread::spawn(|| {
            assert!(local_datetime(1_793_467_800_000).is_some());
            let clock = now_clock();
            let parts: Vec<&str> = clock.split(':').collect();
            assert_eq!(parts.len(), 3, "clock={clock}");
            for part in &parts {
                assert_eq!(part.len(), 2, "clock={clock}");
                assert!(part.bytes().all(|b| b.is_ascii_digit()), "clock={clock}");
            }
            let hh: u8 = parts[0].parse().unwrap();
            let mm: u8 = parts[1].parse().unwrap();
            let ss: u8 = parts[2].parse().unwrap();
            assert!(hh <= 23, "hour={hh}");
            assert!(mm <= 59, "minute={mm}");
            assert!(ss <= 59, "second={ss}");
        });
        handle.join().unwrap();
    }

    #[test]
    fn now_ms_and_unix_now_are_coherent_when_sampled_together() {
        let before = unix_now();
        let ms = now_ms();
        let after = unix_now();
        assert!(before > 0);
        assert!(ms > 0);
        let secs = (ms / 1000) as i64;
        assert!(secs >= before, "secs={secs} before={before}");
        assert!(secs <= after, "secs={secs} after={after}");
    }

    #[test]
    fn sidebar_time_in_returns_dd_mm_when_elapsed_is_at_least_24h_in_same_year() {
        let tz = tz::offset(7).to_time_zone();
        let ts = 1_772_676_300_000;
        let now = 1_772_762_700_000;
        assert_eq!(sidebar_time_in(ts, now, tz), "05/03");
    }

    #[test]
    fn sidebar_time_in_returns_dd_mm_yyyy_when_elapsed_crosses_calendar_year() {
        let tz = tz::offset(7).to_time_zone();
        let ts = 1_767_199_500_000;
        let now = 1_767_287_700_000;
        assert_eq!(sidebar_time_in(ts, now, tz), "31/12/2025");
    }

    #[test]
    fn sidebar_time_in_returns_hh_mm_when_elapsed_is_under_24h_across_midnight() {
        let tz = tz::offset(7).to_time_zone();
        assert_eq!(
            sidebar_time_in(1_772_728_200_000, 1_772_731_800_000, tz.clone()),
            "23:30"
        );
        assert_eq!(
            sidebar_time_in(1_772_676_300_000, 1_772_762_699_999, tz),
            "09:05"
        );
    }

    #[test]
    fn sidebar_time_in_normalizes_mixed_seconds_and_millis() {
        let tz = tz::offset(7).to_time_zone();
        assert_eq!(
            sidebar_time_in(1_772_676_300, 1_772_762_700_000, tz.clone()),
            "05/03"
        );
        assert_eq!(
            sidebar_time_in(1_772_676_300_000, 1_772_762_700, tz),
            "05/03"
        );
    }

    #[test]
    fn sidebar_time_in_returns_hh_mm_when_timestamp_is_in_future() {
        let tz = tz::offset(7).to_time_zone();
        assert_eq!(
            sidebar_time_in(1_772_762_700_000, 1_772_676_300_000, tz),
            "09:05"
        );
    }

    #[test]
    fn sidebar_time_in_returns_empty_when_timestamp_is_invalid() {
        let tz = tz::offset(7).to_time_zone();
        for ts in [i64::MIN, -1, 0, i64::MAX] {
            assert_eq!(
                sidebar_time_in(ts, 1_772_762_700_000, tz.clone()),
                "",
                "timestamp {ts}"
            );
        }
    }

    #[test]
    fn sidebar_time_in_handles_invalid_now_timestamps() {
        let tz = tz::offset(7).to_time_zone();
        let ts = 1_772_676_300_000;
        assert_eq!(sidebar_time_in(ts, 0, tz.clone()), "09:05");
        assert_eq!(sidebar_time_in(ts, i64::MAX, tz), "05/03/2026");
    }

    #[test]
    fn sidebar_time_in_evaluates_year_boundary_in_target_timezone() {
        let ts = 1_767_202_200_000;
        let now = 1_767_375_000_000;
        assert_eq!(
            sidebar_time_in(ts, now, tz::offset(7).to_time_zone()),
            "01/01"
        );
        assert_eq!(sidebar_time_in(ts, now, TimeZone::UTC), "31/12/2025");
    }

    #[test]
    fn sidebar_time_in_preserves_historical_offset_across_dst() {
        let tz = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        assert_eq!(
            sidebar_time_in(1_772_951_400_000, 1_772_955_000_000, tz),
            "01:30"
        );
    }

    #[test]
    fn local_day_in_counts_days_from_unix_epoch_when_utc() {
        assert_eq!(local_day_in(1, &TimeZone::UTC), Some(0));
        assert_eq!(local_day_in(86_399, &TimeZone::UTC), Some(0));
        assert_eq!(local_day_in(86_400, &TimeZone::UTC), Some(1));
        assert_eq!(
            local_day_in(1_793_467_800_000, &tz::offset(7).to_time_zone()),
            Some(20_758)
        );
    }

    #[test]
    fn local_day_in_rolls_day_when_timezone_crosses_midnight() {
        assert_eq!(local_day_in(1, &tz::offset(-5).to_time_zone()), Some(-1));
        assert_eq!(local_day_in(86_399, &tz::offset(7).to_time_zone()), Some(1));
        assert_eq!(
            local_day_in(1_793_467_800_000, &tz::offset(7).to_time_zone()),
            Some(20_758)
        );
        assert_eq!(
            local_day_in(1_793_467_800_000, &TimeZone::UTC),
            Some(20_757)
        );
    }

    #[test]
    fn local_day_in_matches_when_given_seconds_or_milliseconds() {
        let tz = tz::offset(7).to_time_zone();
        assert_eq!(local_day_in(1_793_467_800, &tz), Some(20_758));
        assert_eq!(local_day_in(1_793_467_800_000, &tz), Some(20_758));
    }

    #[test]
    fn local_day_returns_none_when_timestamp_is_invalid() {
        for ts in [i64::MIN, -1, 0, i64::MAX] {
            assert!(local_day_in(ts, &TimeZone::UTC).is_none(), "timestamp {ts}");
            assert!(local_day(ts).is_none(), "timestamp {ts}");
        }
    }
}
