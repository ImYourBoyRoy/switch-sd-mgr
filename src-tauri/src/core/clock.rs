// ./src-tauri/src/core/clock.rs
//! The one place the program reads the clock, formats a time for a file name or a saved record, or reads a saved time back.
//! Operational Notes: built on `jiff` (the `chrono` crate is unmaintained, RUSTSEC-2026-0543). The formats are the ones the program
//! has always written, so every saved file keeps its bytes: a saved record time is RFC 3339 in UTC with a `+00:00` ending and
//! 0, 3, 6 or 9 fraction digits (`rfc3339`); a stamp in a file name is `YYYYMMDD-HHMMSS` (`stamp`, UTC; `stamp_local_now`, the
//! computer's own time). Reading is lenient where it can be: `parse_rfc3339` takes a `Z` or any offset and any number of fraction
//! digits, and says `None` for anything else (a date alone, a time without an offset), never a guess. `fat_options` gives every
//! FAT file system the computer's own clock for the times it writes into directory entries (the `fatfs` crate's `chrono` feature,
//! which did this, is switched off). Nothing here touches a card or the network.
use jiff::ZonedDateTime;
use jiff::civil::Date;
use jiff::fmt::rfc2822;
use jiff::tz::{Offset, TimeZone};
pub use jiff::{SignedDuration, Timestamp};
use std::time::SystemTime;

/// The moment now.
pub fn now() -> Timestamp {
    Timestamp::now()
}

/// Whole seconds since 1970-01-01 UTC, now.
pub fn unix_seconds() -> i64 {
    Timestamp::now().as_second()
}

/// Whole microseconds since 1970-01-01 UTC, now.
pub fn unix_micros() -> i64 {
    Timestamp::now().as_microsecond()
}

/// The moment `seconds` after 1970-01-01 UTC (`None` when that is out of range).
pub fn from_unix_seconds(seconds: i64) -> Option<Timestamp> {
    Timestamp::from_second(seconds).ok()
}

/// The moment of a file's own time (`None` when it is out of range).
pub fn from_system_time(time: SystemTime) -> Option<Timestamp> {
    Timestamp::try_from(time).ok()
}

// ---------------------------------------------------------------------------------------------
// Durations (all exact: a day is 86 400 seconds)

pub fn seconds(count: i64) -> SignedDuration {
    SignedDuration::from_secs(count)
}

pub fn minutes(count: i64) -> SignedDuration {
    SignedDuration::from_secs(count.saturating_mul(60))
}

pub fn hours(count: i64) -> SignedDuration {
    SignedDuration::from_secs(count.saturating_mul(3_600))
}

pub fn days(count: i64) -> SignedDuration {
    SignedDuration::from_secs(count.saturating_mul(86_400))
}

/// Whole seconds from `earlier` to `later` (negative when `later` is first; the part of a second is dropped).
pub fn seconds_between(later: Timestamp, earlier: Timestamp) -> i64 {
    (later - earlier).as_secs()
}

// ---------------------------------------------------------------------------------------------
// Writing

/// A saved record time: RFC 3339 in UTC, `2026-12-02T12:00:00+00:00`, with `.123`, `.123456` or `.123456789` only when the time has
/// a fraction. The same bytes the program has always saved.
pub fn rfc3339(time: Timestamp) -> String {
    let utc = Offset::UTC.to_datetime(time);
    let nanos = utc.subsec_nanosecond();
    let fraction = if nanos == 0 {
        String::new()
    } else if nanos % 1_000_000 == 0 {
        format!(".{:03}", nanos / 1_000_000)
    } else if nanos % 1_000 == 0 {
        format!(".{:06}", nanos / 1_000)
    } else {
        format!(".{nanos:09}")
    };
    format!("{}{fraction}+00:00", utc.strftime("%Y-%m-%dT%H:%M:%S"))
}

/// A time to the whole second with a `Z` ending, `2026-12-02T12:00:00Z` (backup records).
pub fn rfc3339_seconds_z(time: Timestamp) -> String {
    let utc = Offset::UTC.to_datetime(time);
    format!("{}Z", utc.strftime("%Y-%m-%dT%H:%M:%S"))
}

/// `rfc3339` of now.
pub fn now_rfc3339() -> String {
    rfc3339(Timestamp::now())
}

/// `rfc3339_seconds_z` of now.
pub fn now_rfc3339_seconds_z() -> String {
    rfc3339_seconds_z(Timestamp::now())
}

/// `YYYYMMDD-HHMMSS` in UTC, for names of files and folders.
pub fn stamp(time: Timestamp) -> String {
    time.strftime("%Y%m%d-%H%M%S").to_string()
}

/// `stamp` of now.
pub fn stamp_now() -> String {
    stamp(Timestamp::now())
}

/// `YYYYMMDD-HHMMSS-NNNNNNNNN` in UTC (the last part is the nine digits of nanoseconds), for names that must not collide.
pub fn stamp_nanos(time: Timestamp) -> String {
    time.strftime("%Y%m%d-%H%M%S-%N").to_string()
}

/// `stamp_nanos` of now.
pub fn stamp_nanos_now() -> String {
    stamp_nanos(Timestamp::now())
}

/// `YYYYMMDD-HHMMSS` in this computer's own time, now.
pub fn stamp_local_now() -> String {
    ZonedDateTime::now().strftime("%Y%m%d-%H%M%S").to_string()
}

/// `YYYY-MM-DD` of a time in UTC.
pub fn date_utc(time: Timestamp) -> String {
    time.strftime("%Y-%m-%d").to_string()
}

/// `18:42`: the hour and minute of a time on this computer's own clock.
pub fn local_clock(time: Timestamp) -> String {
    time.to_zoned_datetime(TimeZone::system())
        .strftime("%H:%M")
        .to_string()
}

// ---------------------------------------------------------------------------------------------
// Reading

/// Reads a saved or served RFC 3339 time: `Z` or any offset, with or without a fraction. `None` for anything else (a date alone, a time
/// without an offset, words).
pub fn parse_rfc3339(text: &str) -> Option<Timestamp> {
    text.parse::<Timestamp>().ok()
}

/// Reads an RFC 2822 date such as an HTTP `Retry-After` or a feed `pubDate` (`Wed, 21 Oct 2015 07:28:00 GMT`).
pub fn parse_rfc2822(text: &str) -> Option<Timestamp> {
    rfc2822::parse(text).ok().map(|zoned| zoned.timestamp())
}

/// The `YYYY-MM-DD` of an RFC 2822 date as written in it (in the offset it names, not converted).
pub fn rfc2822_day(text: &str) -> Option<String> {
    rfc2822::parse(text)
        .ok()
        .map(|zoned| zoned.strftime("%Y-%m-%d").to_string())
}

/// Reads exactly `YYYY-MM-DD`.
pub fn parse_date(text: &str) -> Option<Date> {
    Date::strptime("%Y-%m-%d", text).ok()
}

/// The calendar day of a time, in UTC.
pub fn date_of_utc(time: Timestamp) -> Date {
    Offset::UTC.to_datetime(time).date()
}

/// `17 June 2026`: a day in English words (the month in full, no leading zero), for a sentence a person reads.
pub fn long_date(date: Date) -> String {
    date.strftime("%-d %B %Y").to_string()
}

/// The day a release or a store entry says it was published: an RFC 3339 time (UTC day), an RFC 2822 date, `YYYY-MM-DD` at the start, or the
/// store's own `DD/MM/YYYY`. `None` for anything else, never a guess.
pub fn parse_release_day(text: &str) -> Option<Date> {
    let text = text.trim();
    if let Some(time) = parse_rfc3339(text).or_else(|| parse_rfc2822(text)) {
        return Some(date_of_utc(time));
    }
    if let Some(date) = text.get(..10).and_then(parse_date) {
        return Some(date);
    }
    let mut parts = text.split('/');
    let (day, month, year) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    Date::new(
        year.trim().parse().ok()?,
        month.trim().parse().ok()?,
        day.trim().parse().ok()?,
    )
    .ok()
}

/// Today's date on this computer's own clock.
pub fn today_local() -> Date {
    ZonedDateTime::now().date()
}

/// Whole days from `earlier` to `later` (negative when `later` is first).
pub fn days_between(later: Date, earlier: Date) -> i64 {
    i64::from((later - earlier).get_days())
}

// ---------------------------------------------------------------------------------------------
// FAT file systems

/// The clock a FAT file system sees: this computer's own time, as the `fatfs` crate's `chrono` feature gave it, so a file the program
/// creates or changes in a card's FAT volume carries the time it was made.
#[derive(Debug)]
struct LocalFatClock;

static LOCAL_FAT_CLOCK: LocalFatClock = LocalFatClock;

fn fat_date(zoned: &ZonedDateTime) -> fatfs::Date {
    fatfs::Date {
        // A FAT directory entry holds the years 1980 to 2107 only.
        year: zoned.year().clamp(1980, 2107) as u16,
        month: zoned.month() as u16,
        day: zoned.day() as u16,
    }
}

impl fatfs::TimeProvider for LocalFatClock {
    fn get_current_date(&self) -> fatfs::Date {
        fat_date(&ZonedDateTime::now())
    }

    fn get_current_date_time(&self) -> fatfs::DateTime {
        let zoned = ZonedDateTime::now();
        fatfs::DateTime {
            date: fat_date(&zoned),
            time: fatfs::Time {
                hour: zoned.hour() as u16,
                min: zoned.minute() as u16,
                sec: zoned.second() as u16,
                millis: (zoned.subsec_nanosecond() / 1_000_000) as u16,
            },
        }
    }
}

/// The mount options every FAT file system of the program uses (default options plus the computer's own clock).
pub fn fat_options() -> fatfs::FsOptions {
    fatfs::FsOptions::new().time_provider(&LOCAL_FAT_CLOCK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fatfs::TimeProvider;

    fn at(text: &str) -> Timestamp {
        parse_rfc3339(text).unwrap()
    }

    #[test]
    fn every_saved_form_still_reads() {
        let noon = at("2026-12-02T12:00:00Z");
        assert_eq!(at("2026-12-02T12:00:00+00:00"), noon);
        assert_eq!(at("2026-12-02T13:00:00+01:00"), noon);
        assert_eq!(at("2026-12-02T07:00:00-05:00"), noon);
        assert_eq!(
            at("2026-12-02T12:00:00.250Z").subsec_nanosecond(),
            250_000_000
        );
        assert_eq!(
            at("2026-12-02T12:00:00.123456789+00:00").subsec_nanosecond(),
            123_456_789
        );
        assert_eq!(
            at("2026-12-02T12:00:00.5+02:00").subsec_nanosecond(),
            500_000_000
        );
        assert_eq!(at("1970-01-01T00:00:00Z").as_second(), 0);
        assert_eq!(at("1970-01-02T00:00:00Z").as_second(), 86_400);
    }

    #[test]
    fn what_is_not_a_time_with_an_offset_is_none() {
        for text in [
            "",
            "yesterday",
            "2026-12-02",
            "2026-12-02T12:00:00",
            "2026-12-02 12:00:00",
            "12:00",
        ] {
            assert!(parse_rfc3339(text).is_none(), "{text:?} must not read");
        }
    }

    #[test]
    fn saved_times_keep_the_bytes_chrono_wrote() {
        assert_eq!(
            rfc3339(Timestamp::from_second(0).unwrap()),
            "1970-01-01T00:00:00+00:00"
        );
        assert_eq!(
            rfc3339(Timestamp::new(1_700_000_000, 0).unwrap()),
            "2023-11-14T22:13:20+00:00"
        );
        assert_eq!(
            rfc3339(Timestamp::new(1_700_000_000, 500_000_000).unwrap()),
            "2023-11-14T22:13:20.500+00:00"
        );
        assert_eq!(
            rfc3339(Timestamp::new(1_700_000_000, 123_456_000).unwrap()),
            "2023-11-14T22:13:20.123456+00:00"
        );
        assert_eq!(
            rfc3339(Timestamp::new(1_700_000_000, 123_456_789).unwrap()),
            "2023-11-14T22:13:20.123456789+00:00"
        );
        assert_eq!(
            rfc3339(Timestamp::new(1_700_000_000, 5).unwrap()),
            "2023-11-14T22:13:20.000000005+00:00"
        );
        assert_eq!(
            rfc3339_seconds_z(Timestamp::new(1_700_000_000, 999_999_999).unwrap()),
            "2023-11-14T22:13:20Z"
        );
    }

    #[test]
    fn a_written_time_reads_back_to_the_same_moment() {
        for (whole, nanos) in [
            (0, 0),
            (1_700_000_000, 0),
            (1_700_000_000, 7),
            (1_796_212_800, 250_000_000),
        ] {
            let time = Timestamp::new(whole, nanos).unwrap();
            assert_eq!(parse_rfc3339(&rfc3339(time)), Some(time));
            assert_eq!(
                parse_rfc3339(&rfc3339_seconds_z(time)),
                Some(Timestamp::from_second(whole).unwrap())
            );
        }
        let now = now();
        assert_eq!(
            parse_rfc3339(&now_rfc3339()).map(|t| t.as_second() >= now.as_second() - 1),
            Some(true)
        );
    }

    #[test]
    fn stamps_are_the_file_name_forms() {
        let time = Timestamp::new(1_700_000_000, 26_490_000).unwrap();
        assert_eq!(stamp(time), "20231114-221320");
        assert_eq!(stamp_nanos(time), "20231114-221320-026490000");
        assert_eq!(date_utc(time), "2023-11-14");
        assert_eq!(stamp_now().len(), "20231114-221320".len());
        assert_eq!(stamp_local_now().len(), "20231114-221320".len());
        assert_eq!(stamp_nanos_now().len(), "20231114-221320-026490000".len());
    }

    #[test]
    fn durations_and_differences_are_exact() {
        let start = at("2026-11-26T00:00:00Z");
        assert_eq!(seconds_between(start + days(2), start), 172_800);
        assert_eq!(seconds_between(start, start + hours(5)), -18_000);
        assert_eq!(seconds_between(start + minutes(61), start), 3_660);
        assert_eq!(seconds_between(start + seconds(90), start), 90);
        assert_eq!((start + days(30)) - start, days(30));
        assert_eq!(
            seconds_between(start + SignedDuration::from_millis(1_999), start),
            1
        );
        assert_eq!(
            seconds_between(start, start + SignedDuration::from_millis(1_999)),
            -1
        );
    }

    #[test]
    fn rfc_2822_dates_read_as_served() {
        assert_eq!(
            parse_rfc2822("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(at("2015-10-21T07:28:00Z"))
        );
        assert_eq!(
            parse_rfc2822("Thu, 01 Jan 1970 00:00:01 GMT").map(|t| t.as_second()),
            Some(1)
        );
        // The day is the one written in the date, in the offset it names.
        assert_eq!(
            rfc2822_day("Wed, 21 Oct 2015 23:28:00 -0500").as_deref(),
            Some("2015-10-21")
        );
        assert!(parse_rfc2822("120").is_none());
        assert!(rfc2822_day("soon").is_none());
    }

    #[test]
    fn dates_and_day_counts() {
        let later = parse_date("2026-12-19").unwrap();
        let earlier = parse_date("2026-11-19").unwrap();
        assert_eq!(days_between(later, earlier), 30);
        assert_eq!(days_between(earlier, later), -30);
        assert_eq!(days_between(later, later), 0);
        assert!(parse_date("nonsense").is_none());
        assert!(parse_date("2026-13-40").is_none());
        assert!(today_local() > earlier);
    }

    #[test]
    fn days_are_written_in_english_and_release_days_are_read_in_every_form_served() {
        let day = parse_date("2026-06-17").unwrap();
        assert_eq!(long_date(day), "17 June 2026");
        assert_eq!(
            long_date(parse_date("2026-12-09").unwrap()),
            "9 December 2026"
        );
        assert_eq!(
            date_of_utc(at("2026-12-19T23:59:59Z")),
            parse_date("2026-12-19").unwrap()
        );
        for served in [
            "2026-12-19T10:00:00Z",
            "2026-12-19T10:00:00+00:00",
            "2026-12-19",
            "Sat, 19 Dec 2026 10:00:00 GMT",
            "19/12/2026",
            " 19/12/2026 ",
        ] {
            assert_eq!(
                parse_release_day(served),
                parse_date("2026-12-19"),
                "{served}"
            );
        }
        for nonsense in [
            "",
            "last tuesday",
            "31/02/2026",
            "1/2",
            "1/2/3/4",
            "32/13/2026",
        ] {
            assert_eq!(parse_release_day(nonsense), None, "{nonsense}");
        }
    }

    #[test]
    fn times_in_json_keep_their_shape() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Record {
            published_at: Option<Timestamp>,
        }
        let old: Record =
            serde_json::from_str(r#"{"published_at":"2026-11-11T17:43:29Z"}"#).unwrap();
        assert_eq!(old.published_at, Some(at("2026-11-11T17:43:29Z")));
        let offset: Record =
            serde_json::from_str(r#"{"published_at":"2026-11-11T18:43:29.5+01:00"}"#).unwrap();
        assert_eq!(
            offset.published_at.map(|t| t.subsec_nanosecond()),
            Some(500_000_000)
        );
        let none: Record = serde_json::from_str(r#"{"published_at":null}"#).unwrap();
        assert!(none.published_at.is_none());
        let missing: Record = serde_json::from_str("{}").unwrap();
        assert!(missing.published_at.is_none());
        assert_eq!(
            serde_json::to_string(&Record {
                published_at: Some(at("2026-11-11T17:43:29+00:00")),
            })
            .unwrap(),
            r#"{"published_at":"2026-11-11T17:43:29Z"}"#
        );
    }

    #[test]
    fn local_clock_and_system_times_work() {
        assert_eq!(local_clock(now()).len(), 5);
        let file_time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(86_400);
        assert_eq!(
            from_system_time(file_time).map(|t| t.as_second()),
            Some(86_400)
        );
        assert_eq!(from_unix_seconds(86_400), from_system_time(file_time));
        assert!(unix_seconds() > 1_700_000_000);
        assert!(unix_micros() > 1_700_000_000_000_000);
    }

    #[test]
    fn the_fat_clock_gives_a_valid_dos_time() {
        let date = LOCAL_FAT_CLOCK.get_current_date();
        assert!((1980..=2107).contains(&date.year));
        assert!((1..=12).contains(&date.month));
        assert!((1..=31).contains(&date.day));
        let when = LOCAL_FAT_CLOCK.get_current_date_time();
        assert!(
            when.time.hour < 24
                && when.time.min < 60
                && when.time.sec < 60
                && when.time.millis < 1_000
        );
        let _ = fat_options();
    }
}
