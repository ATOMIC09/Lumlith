//! The date text on a tile.

use std::time::SystemTime;

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

/// The date of `time` in the machine's time zone, as seen at `now`.
pub fn local_date_text(time: SystemTime, now: SystemTime) -> String {
    match (Timestamp::try_from(time), Timestamp::try_from(now)) {
        (Ok(time), Ok(now)) => date_text(time, now, &TimeZone::system()),
        _ => String::new(),
    }
}

/// The local time now, as a scene's file name has it.
pub fn file_time_now() -> String {
    file_time(TimeZone::system().to_datetime(Timestamp::now()))
}

/// `2026-12-23 14.05.09`: a colon cannot be in a file name.
fn file_time(time: DateTime) -> String {
    time.strftime("%Y-%m-%d %H.%M.%S").to_string()
}

/// `Today`, `Yesterday`, `16 Nov` in the year of `now`, else `5 Dec 2025`, as days in `zone`.
pub fn date_text(time: Timestamp, now: Timestamp, zone: &TimeZone) -> String {
    let day = zone.to_datetime(time).date();
    let today = zone.to_datetime(now).date();
    if day == today {
        "Today".to_string()
    } else if today.yesterday().is_ok_and(|yesterday| yesterday == day) {
        "Yesterday".to_string()
    } else if day.year() == today.year() {
        day.strftime("%-d %b").to_string()
    } else {
        day.strftime("%-d %b %Y").to_string()
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use jiff::tz::Offset;

    use super::*;

    fn at(y: i16, m: i8, d: i8, h: i8) -> Timestamp {
        TimeZone::UTC
            .to_timestamp(date(y, m, d).at(h, 0, 0, 0))
            .unwrap()
    }

    #[test]
    fn each_form() {
        let now = at(2026, 11, 20, 9);
        let text = |time| date_text(time, now, &TimeZone::UTC);
        assert_eq!(text(at(2026, 11, 20, 0)), "Today");
        assert_eq!(text(at(2026, 11, 19, 23)), "Yesterday");
        assert_eq!(text(at(2026, 11, 16, 12)), "16 Nov");
        assert_eq!(text(at(2025, 12, 5, 12)), "5 Dec 2025");
    }

    #[test]
    fn the_time_of_a_file_name() {
        let time = date(2026, 1, 2).at(14, 5, 9, 0);
        assert_eq!(file_time(time), "2026-01-02 14.05.09");
    }

    #[test]
    fn yesterday_across_a_year() {
        let now = at(2026, 1, 1, 1);
        let text = |time| date_text(time, now, &TimeZone::UTC);
        assert_eq!(text(at(2025, 12, 31, 22)), "Yesterday");
        assert_eq!(text(at(2025, 12, 30, 22)), "30 Dec 2025");
    }

    #[test]
    fn days_follow_the_zone() {
        let zone = TimeZone::fixed(Offset::constant(7));
        let now = at(2026, 3, 10, 18);
        let time = at(2026, 3, 10, 16);
        assert_eq!(date_text(time, now, &zone), "Yesterday");
    }
}
