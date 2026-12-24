//! Work that comes back. When such a card is completed, the next one is made at once, with the next
//! date: the completed one stays as it is, as what was done that time.

use chrono::{Datelike, Duration, NaiveDate, Weekday};

/// How often, as it is kept, and in words.
pub const KINDS: &[(&str, &str)] = &[
    ("day", "every day"),
    ("weekday", "every working day"),
    ("week", "every week"),
    ("fortnight", "every two weeks"),
    ("month", "every month"),
    ("quarter", "every three months"),
    ("year", "every year"),
];

pub fn words(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|k| k.0 == kind).map(|k| k.1)
}

/// `months` later, on day `keep` of that month, or on its last day when it is shorter.
fn later(from: NaiveDate, months: i32, keep: u32) -> Option<NaiveDate> {
    let n = from.year() * 12 + from.month0() as i32 + months;
    let (y, m) = (n.div_euclid(12), n.rem_euclid(12) as u32 + 1);
    (28..=keep.clamp(1, 31)).rev().chain([keep.clamp(1, 28)]).find_map(|d| NaiveDate::from_ymd_opt(y, m, d))
}

/// The next date after `from`, and not in the past: what was missed isn't made up for. `keep` is the
/// day of the month it was given first, so that the 31st comes back after a short month.
pub fn next(kind: &str, from: NaiveDate, keep: u32, today: NaiveDate) -> Option<NaiveDate> {
    let days = |n: i64| {
        let behind = (today - from).num_days().max(0);
        // (The first of its dates that is after `from` and not before today.)
        from.checked_add_signed(Duration::days(((behind + n - 1) / n).max(1) * n))
    };
    let months = |n: i32| (1..=1200).filter_map(|i| later(from, i * n, keep)).find(|d| *d >= today);
    match kind {
        "day" => days(1),
        "weekday" => {
            let mut d = days(1)?;
            while matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
                d += Duration::days(1);
            }
            Some(d)
        }
        "week" => days(7),
        "fortnight" => days(14),
        "month" => months(1),
        "quarter" => months(3),
        "year" => months(12),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_date_is_after_this_one_and_never_past() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let n = |kind: &str, from: &str, keep: u32, today: &str| next(kind, d(from), keep, d(today)).unwrap().to_string();
        assert_eq!(n("day", "2026-12-24", 24, "2026-12-24"), "2026-12-25");
        assert_eq!(n("day", "2026-12-01", 1, "2026-12-24"), "2026-12-24", "late: today, not all the days between");
        assert_eq!(n("weekday", "2026-12-25", 25, "2026-12-25"), "2026-12-28", "a Friday's next is Monday");
        assert_eq!(n("week", "2026-12-25", 25, "2026-12-22"), "2027-01-01", "completed early");
        assert_eq!(n("week", "2026-12-04", 4, "2026-12-24"), "2026-12-25");
        assert_eq!(n("week", "2026-12-04", 4, "2026-12-25"), "2026-12-25");
        assert_eq!(n("fortnight", "2026-12-04", 4, "2026-12-05"), "2026-12-18");
        assert_eq!(n("month", "2027-01-31", 31, "2027-01-31"), "2027-02-28");
        assert_eq!(n("month", "2027-02-28", 31, "2027-02-28"), "2027-03-31", "the 31st comes back");
        assert_eq!(n("month", "2026-10-15", 15, "2027-01-20"), "2027-02-15");
        assert_eq!(n("quarter", "2026-11-30", 30, "2026-11-30"), "2027-02-28");
        assert_eq!(n("year", "2028-02-29", 29, "2028-02-29"), "2029-02-28");
        assert_eq!(n("year", "2029-02-28", 29, "2031-06-01"), "2032-02-29");
        assert!(next("never", d("2026-12-24"), 24, d("2026-12-24")).is_none());
    }
}
