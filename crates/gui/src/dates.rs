//! The date text on a tile.

use std::time::SystemTime;

use chrono::{DateTime, Datelike as _, Local, TimeZone};

/// The date of `time` in the machine's time zone, as seen at `now`.
pub fn local_date_text(time: SystemTime, now: SystemTime) -> String {
    date_text(
        &DateTime::<Local>::from(time),
        &DateTime::<Local>::from(now),
    )
}

/// `Today`, `Yesterday`, `16 Nov` in the year of `now`, else `5 Dec 2025`.
pub fn date_text<Z: TimeZone>(time: &DateTime<Z>, now: &DateTime<Z>) -> String
where
    Z::Offset: std::fmt::Display,
{
    let day = time.date_naive();
    let today = now.date_naive();
    if day == today {
        "Today".to_string()
    } else if today.pred_opt() == Some(day) {
        "Yesterday".to_string()
    } else if day.year() == today.year() {
        time.format("%-d %b").to_string()
    } else {
        time.format("%-d %b %Y").to_string()
    }
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, Utc};

    use super::*;

    fn at(y: i32, m: u32, d: u32, h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap()
    }

    #[test]
    fn each_form() {
        let now = at(2026, 11, 20, 9);
        assert_eq!(date_text(&at(2026, 11, 20, 0), &now), "Today");
        assert_eq!(date_text(&at(2026, 11, 19, 23), &now), "Yesterday");
        assert_eq!(date_text(&at(2026, 11, 16, 12), &now), "16 Nov");
        assert_eq!(date_text(&at(2025, 12, 5, 12), &now), "5 Dec 2025");
    }

    #[test]
    fn yesterday_across_a_year() {
        let now = at(2026, 1, 1, 1);
        assert_eq!(date_text(&at(2025, 12, 31, 22), &now), "Yesterday");
        assert_eq!(date_text(&at(2025, 12, 30, 22), &now), "30 Dec 2025");
    }

    #[test]
    fn days_follow_the_zone() {
        let zone = FixedOffset::east_opt(7 * 3600).unwrap();
        let now = at(2026, 3, 10, 18).with_timezone(&zone);
        let time = at(2026, 3, 10, 16).with_timezone(&zone);
        assert_eq!(date_text(&time, &now), "Yesterday");
    }
}
