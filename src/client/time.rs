/// Seconds since the epoch for an RFC 3339 time.
pub fn epoch_of(time: &str) -> Option<f64> {
    let (date, clock) = time.split_once('T')?;
    let mut d = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    if !(0..=9999).contains(&y) || !(1..=12).contains(&m) {
        return None;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days_in_month = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if leap {
                29
            } else {
                28
            }
        } // February (m == 2)
    };
    if !(1..=days_in_month).contains(&day) {
        return None;
    }
    let (clock, offset) = if let Some(clock) = clock.strip_suffix('Z') {
        (clock, 0)
    } else {
        let at = clock.rfind(['+', '-'])?;
        let sign = if clock.as_bytes()[at] == b'+' { 1 } else { -1 };
        let (hours, minutes) = clock[at + 1..].split_once(':')?;
        let (hours, minutes): (i64, i64) = (hours.parse().ok()?, minutes.parse().ok()?);
        if !(0..=23).contains(&hours) || !(0..=59).contains(&minutes) {
            return None;
        }
        (&clock[..at], sign * (hours * 3600 + minutes * 60))
    };
    let (hms, fraction) = clock.split_once('.').unwrap_or((clock, "0"));
    let mut t = hms.splitn(3, ':').map(|p| p.parse::<i64>().ok());
    let (h, min, sec) = (t.next()??, t.next()??, t.next()??);
    if !(0..=23).contains(&h) || !(0..=59).contains(&min) || !(0..=60).contains(&sec) {
        return None;
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400; // [0, 399]
    let mp = (m + 9) % 12; // Mar=0, ..., Feb=11
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let fraction = format!(".{fraction}");
    let fraction: f64 = fraction.parse().ok()?;
    Some(days as f64 * 86400.0 + h as f64 * 3600.0 + min as f64 * 60.0 + sec as f64 + fraction - offset as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_epoch_of_known() {
        assert_eq!(epoch_of("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(epoch_of("2024-02-29T00:00:00Z"), Some(1709164800.0));
        assert_eq!(
            epoch_of("2024-02-29T00:00:00.123456Z"),
            Some(1709164800.123456)
        );
    }

    #[test]
    fn test_epoch_of_dates_before_epoch() {
        assert_eq!(epoch_of("1969-12-31T00:00:00Z"), Some(-86400.0));
    }

    #[test]
    fn test_epoch_of_date_only() {
        assert_eq!(epoch_of("2024-01-01"), None);
    }

    #[test]
    fn test_epoch_of_valid_timezones() {
        assert_eq!(epoch_of("2024-01-01T00:00:00+01:00"), Some(1704063600.0));
        assert_eq!(epoch_of("2024-01-01T00:00:00-01:00"), Some(1704070800.0));
    }

    #[test]
    fn test_epoch_of_invalid_timezones() {
        assert_eq!(epoch_of("2024-01-01T00:00:00+24:00"), None);
        assert_eq!(epoch_of("2024-01-01T00:00:00+00:60"), None);
    }

    #[test]
    fn test_epoch_of_invalid_date() {
        assert_eq!(epoch_of("2024-13-01T00:00:00Z"), None);
        assert_eq!(epoch_of("2024-00-01T00:00:00Z"), None);
        assert_eq!(epoch_of("2024-01-32T00:00:00Z"), None);
        assert_eq!(epoch_of("2024-01-00T00:00:00Z"), None);
        assert_eq!(epoch_of("2024-04-31T00:00:00Z"), None);
        assert_eq!(epoch_of("2023-02-29T00:00:00Z"), None);
        assert_eq!(epoch_of("1900-02-29T00:00:00Z"), None);
        assert_eq!(epoch_of("2000-02-29T00:00:00Z"), Some(951782400.0));
    }

    #[test]
    fn test_epoch_of_month_boundaries() {
        assert_eq!(epoch_of("2024-04-30T00:00:00Z"), Some(1714435200.0));
        assert_eq!(epoch_of("2024-05-01T00:00:00Z"), Some(1714521600.0));
    }
}
