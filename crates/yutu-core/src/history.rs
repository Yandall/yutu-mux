//! Play-history date bucketing (UTC day math, std only, no chrono).
//!
//! The History page groups plays into Today / Yesterday / This week /
//! This month / older months. The day math itself is UTC (the same as
//! the log pruner in [`crate::app_log`]: deterministic and testable
//! without timezone data); the page shifts timestamps by the viewer's
//! UTC offset first ([`history_section_local`]), so days follow the
//! wall clock.

/// Whole days since the Unix epoch (UTC) for a timestamp.
#[must_use]
pub fn history_day(unix: i64) -> i64 {
    unix.div_euclid(86_400)
}

/// Monday-start week index for a day count (1970-01-01 was a Thursday,
/// so the +3 anchors weeks on Monday).
#[must_use]
pub fn history_week(day: i64) -> i64 {
    (day + 3).div_euclid(7)
}

/// Proleptic Gregorian (year, month, day) for days-since-epoch
/// (Hinnant's civil algorithm, std only — same math as the log
/// pruner in [`crate::app_log`]).
#[must_use]
pub fn history_ymd(day: i64) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// English month name (1-based; unknown numbers render numbered).
#[must_use]
pub fn month_name(month: u32) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "Month ?",
    }
}

/// `HH:MM` (UTC) for a timestamp, for today's entries.
#[must_use]
pub fn history_hhmm(unix: i64) -> String {
    let tod = unix.rem_euclid(86_400);
    format!("{:02}:{:02}", tod / 3_600, (tod % 3_600) / 60)
}

/// `YYYY-MM-DD` (UTC) for a timestamp, for older entries.
#[must_use]
pub fn history_date(unix: i64) -> String {
    let (y, m, d) = history_ymd(history_day(unix));
    format!("{y:04}-{m:02}-{d:02}")
}

/// One History page bucket. `Older` carries its calendar month so
/// distant plays group by month label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistorySection {
    Today,
    Yesterday,
    ThisWeek,
    ThisMonth,
    Older { year: i64, month: u32 },
}

/// Bucket one play for `now_unix`: Today / Yesterday / the rest of
/// the current Monday-start week / the rest of the calendar month /
/// the entry's calendar month. Future timestamps (clock skew) read
/// as Today rather than vanishing.
#[must_use]
pub fn history_section(entry_unix: i64, now_unix: i64) -> HistorySection {
    if entry_unix > now_unix {
        return HistorySection::Today;
    }
    let day = history_day(entry_unix);
    let today = history_day(now_unix);
    match today - day {
        0 => HistorySection::Today,
        1 => HistorySection::Yesterday,
        _ if history_week(day) == history_week(today) => HistorySection::ThisWeek,
        _ => {
            let (y, m, _) = history_ymd(day);
            let (ty, tm, _) = history_ymd(today);
            if (y, m) == (ty, tm) {
                HistorySection::ThisMonth
            } else {
                HistorySection::Older { year: y, month: m }
            }
        }
    }
}

/// [`history_section`] on the viewer's wall clock: `offset_secs` is the
/// local UTC offset (east positive), so "Today" starts at local
/// midnight like YouTube Music's own page, not at UTC midnight.
#[must_use]
pub fn history_section_local(entry_unix: i64, now_unix: i64, offset_secs: i64) -> HistorySection {
    history_section(entry_unix + offset_secs, now_unix + offset_secs)
}

/// Display header for a section (`"February 2026"` for older months).
#[must_use]
pub fn history_section_label(section: &HistorySection) -> String {
    match *section {
        HistorySection::Today => "Today".to_string(),
        HistorySection::Yesterday => "Yesterday".to_string(),
        HistorySection::ThisWeek => "This week".to_string(),
        HistorySection::ThisMonth => "This month".to_string(),
        HistorySection::Older { year, month } => {
            format!("{} {year}", month_name(month))
        }
    }
}

/// One row of the account's YouTube Music history, as the server
/// sends it: newest first, one row per song (YouTube keeps only each
/// song's latest play), grouped under the server's own period label.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerHistoryEntry {
    /// The period header the row sits under (`"Today"`, `"Hoy"`, ...).
    pub period: String,
    pub track: crate::models::Track,
}

/// A server period header read back into something the app can label
/// in its own language: the common ones map to the local buckets, the
/// rest (month names, mostly) show as the server wrote them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerPeriod {
    Known(HistorySection),
    LastWeek,
    Other(String),
}

/// Read a server period header (English or Spanish account language;
/// anything else passes through untouched).
#[must_use]
pub fn server_period(label: &str) -> ServerPeriod {
    let key = label.trim().to_lowercase();
    match key.as_str() {
        "today" | "hoy" => ServerPeriod::Known(HistorySection::Today),
        "yesterday" | "ayer" => ServerPeriod::Known(HistorySection::Yesterday),
        "this week" | "esta semana" => ServerPeriod::Known(HistorySection::ThisWeek),
        "this month" | "este mes" => ServerPeriod::Known(HistorySection::ThisMonth),
        "last week" | "la semana pasada" | "semana pasada" => ServerPeriod::LastWeek,
        _ => month_year(&key)
            .map(|(year, month)| ServerPeriod::Known(HistorySection::Older { year, month }))
            .unwrap_or_else(|| ServerPeriod::Other(label.trim().to_string())),
    }
}

/// `"november 2026"` (lowercased English, the language the app asks
/// YouTube for) as (year, month).
fn month_year(key: &str) -> Option<(i64, u32)> {
    let (name, year) = key.split_once(' ')?;
    let month = (1..=12).find(|&m| month_name(m).eq_ignore_ascii_case(name))?;
    let year: i64 = year.trim().parse().ok()?;
    Some((year, month))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-10-23 12:00 UTC (a Friday).
    const NOW: i64 = 1_792_756_800;

    fn days(n: i64) -> i64 {
        NOW - n * 86_400
    }

    #[test]
    fn local_offset_moves_the_day_boundary() {
        use HistorySection as S;
        // 2026-10-23 03:00 UTC is still the 22nd at 22:00 in UTC-5.
        let now = NOW - 9 * 3_600;
        let early = now - 3_600; // 02:00 UTC, 21:00 local on the 22nd
        let prev_evening = NOW - 20 * 3_600; // 16:00 UTC on the 22nd
        assert_eq!(history_section(prev_evening, now), S::Yesterday);
        assert_eq!(
            history_section_local(prev_evening, now, -5 * 3_600),
            S::Today
        );
        assert_eq!(history_section_local(early, now, -5 * 3_600), S::Today);
        // East of UTC: 23:30 UTC on the 22nd is already the 23rd in UTC+9.
        let late = NOW - 12 * 3_600 - 1_800;
        assert_eq!(history_section(late, NOW), S::Yesterday);
        assert_eq!(history_section_local(late, NOW, 9 * 3_600), S::Today);
    }

    #[test]
    fn server_periods_read_in_english_and_spanish() {
        use HistorySection as S;
        assert_eq!(server_period("Today"), ServerPeriod::Known(S::Today));
        assert_eq!(server_period(" Hoy "), ServerPeriod::Known(S::Today));
        assert_eq!(server_period("Ayer"), ServerPeriod::Known(S::Yesterday));
        assert_eq!(server_period("This week"), ServerPeriod::Known(S::ThisWeek));
        assert_eq!(server_period("Este mes"), ServerPeriod::Known(S::ThisMonth));
        assert_eq!(server_period("Last week"), ServerPeriod::LastWeek);
        assert_eq!(server_period("La semana pasada"), ServerPeriod::LastWeek);
        // English month headers read back as months (then shown in the
        // app's language); anything else passes through.
        assert_eq!(
            server_period("November 2026"),
            ServerPeriod::Known(S::Older {
                year: 2026,
                month: 11
            })
        );
        assert_eq!(
            server_period("noviembre de 2026"),
            ServerPeriod::Other("noviembre de 2026".into())
        );
    }

    #[test]
    fn day_math_matches_known_calendar() {
        // Sanity on the anchor math first.
        assert_eq!(history_ymd(history_day(NOW)), (2026, 10, 23));
        assert_eq!(history_hhmm(NOW), "12:00");
        assert_eq!(history_date(days(40)), "2026-09-13");
        assert_eq!(month_name(2), "February");
    }

    #[test]
    fn sections_bucket_by_recency() {
        use HistorySection as S;
        assert_eq!(history_section(NOW, NOW), S::Today);
        assert_eq!(history_section(NOW - 3_600, NOW), S::Today);
        assert_eq!(history_section(days(1), NOW), S::Yesterday);
        // Same Monday-start week (Mon 19th-Sun 25th), past yesterday.
        assert_eq!(history_section(days(2), NOW), S::ThisWeek);
        assert_eq!(history_section(days(4), NOW), S::ThisWeek);
        // Previous week, same calendar month.
        assert_eq!(history_section(days(7), NOW), S::ThisMonth);
        // September: older month group.
        assert_eq!(
            history_section(days(40), NOW),
            S::Older {
                year: 2026,
                month: 9
            }
        );
        // Future timestamps (clock skew) read as today.
        assert_eq!(history_section(NOW + 3_600, NOW), S::Today);
    }

    #[test]
    fn section_labels_read_naturally() {
        use HistorySection as S;
        assert_eq!(history_section_label(&S::Today), "Today");
        assert_eq!(history_section_label(&S::Yesterday), "Yesterday");
        assert_eq!(history_section_label(&S::ThisWeek), "This week");
        assert_eq!(history_section_label(&S::ThisMonth), "This month");
        assert_eq!(
            history_section_label(&S::Older {
                year: 2026,
                month: 2
            }),
            "February 2026"
        );
    }
}
