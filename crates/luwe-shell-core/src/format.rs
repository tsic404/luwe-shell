//! Login clock, calendar and locale formatting (C-84, Settings C-7).
//!
//! The login's formatting context is authoritative. When the pinned
//! `luwe-sdk-locale` data packs are installed the formatter delegates to
//! `LocaleContext`; otherwise it renders a deterministic fallback in the
//! requested language, timezone and hour cycle.

use std::str::FromStr;

use chrono::{DateTime, Datelike, NaiveDate, Timelike, Utc};
use chrono_tz::Tz;
use luwe_sdk_locale::{
    DateStyle as SdkDateStyle, Instant as SdkInstant, LocaleContext, TimeStyle as SdkTimeStyle,
};

use crate::model::{DateStyle, FormattingContext, TimeStyle};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarMonth {
    pub year: i32,
    pub month: u32,
    /// Displayed month title, e.g. `2026 年 12 月`.
    pub title: String,
    pub weekday_labels: Vec<String>,
    /// Leading blanks for days before the first of the month, then day numbers.
    pub cells: Vec<Option<u32>>,
    pub today: Option<u32>,
    pub time_zone_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormattedClock {
    pub time: String,
    pub date: String,
    pub calendar: CalendarMonth,
    pub used_sdk_locale: bool,
}

pub fn primary_language(ctx: &FormattingContext) -> &str {
    ctx.language_preferences
        .first()
        .map(String::as_str)
        .unwrap_or("zh-Hans")
}

fn is_chinese(ctx: &FormattingContext) -> bool {
    primary_language(ctx).to_ascii_lowercase().starts_with("zh")
}

fn parse_tz(name: &str) -> Option<Tz> {
    Tz::from_str(name).ok()
}

fn time_zone_label(name: &str) -> String {
    match name {
        "Asia/Shanghai" => "上海".into(),
        "UTC" | "Etc/UTC" => "UTC".into(),
        "America/New_York" => "纽约".into(),
        "Europe/Berlin" => "柏林".into(),
        "Africa/Cairo" => "开罗".into(),
        other => other.rsplit('/').next().unwrap_or(other).replace('_', " "),
    }
}

fn minute_to_clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn fallback_time(local: &chrono::DateTime<Tz>, ctx: &FormattingContext) -> String {
    let hour = local.hour();
    let minute = local.minute();
    match ctx.hour_cycle.as_str() {
        "h12" | "h11" => {
            let hour12 = match hour % 12 {
                0 => 12,
                value => value,
            };
            if is_chinese(ctx) {
                let marker = if hour < 12 { "上午" } else { "下午" };
                format!("{marker} {hour12}:{minute:02}")
            } else {
                let marker = if hour < 12 { "AM" } else { "PM" };
                format!("{hour12}:{minute:02} {marker}")
            }
        }
        _ => format!("{hour:02}:{minute:02}"),
    }
}

fn month_name_en(month: u32) -> &'static str {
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
        _ => "December",
    }
}

fn month_short_en(month: u32) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}

fn fallback_date(local: &chrono::DateTime<Tz>, ctx: &FormattingContext) -> String {
    let date = local.date_naive();
    if is_chinese(ctx) {
        match ctx.date_style {
            DateStyle::Long | DateStyle::Full => {
                format!("{}年{}月{}日", date.year(), date.month(), date.day())
            }
            _ => format!("{:04}/{:02}/{:02}", date.year(), date.month(), date.day()),
        }
    } else {
        match ctx.date_style {
            DateStyle::Long | DateStyle::Full => format!(
                "{} {}, {}",
                month_name_en(date.month()),
                date.day(),
                date.year()
            ),
            _ => format!(
                "{} {}, {}",
                month_short_en(date.month()),
                date.day(),
                date.year()
            ),
        }
    }
}

fn weekday_labels(ctx: &FormattingContext) -> Vec<String> {
    if is_chinese(ctx) {
        ["一", "二", "三", "四", "五", "六", "日"]
            .iter()
            .map(|day| day.to_string())
            .collect()
    } else {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .iter()
            .map(|day| day.to_string())
            .collect()
    }
}

fn calendar_month(
    year: i32,
    month: u32,
    today: Option<u32>,
    ctx: &FormattingContext,
) -> CalendarMonth {
    let first = NaiveDate::from_ymd_opt(year, month, 1);
    let leading = first
        .map(|date| date.weekday().num_days_from_monday() as usize)
        .unwrap_or(0);
    let days = first
        .and_then(|date| {
            let next = if month == 12 {
                NaiveDate::from_ymd_opt(year + 1, 1, 1)
            } else {
                NaiveDate::from_ymd_opt(year, month + 1, 1)
            };
            next.map(|next| (next - date).num_days() as u32)
        })
        .unwrap_or(0);
    let mut cells = vec![None; leading];
    cells.extend((1..=days).map(Some));
    let title = if is_chinese(ctx) {
        format!("{year} 年 {month} 月")
    } else {
        format!("{} {year}", month_name_en(month))
    };
    CalendarMonth {
        year,
        month,
        title,
        weekday_labels: weekday_labels(ctx),
        cells,
        today,
        time_zone_label: time_zone_label(&ctx.time_zone),
    }
}

fn sdk_date_style(style: DateStyle) -> SdkDateStyle {
    match style {
        DateStyle::Short => SdkDateStyle::Short,
        DateStyle::Medium => SdkDateStyle::Medium,
        DateStyle::Long => SdkDateStyle::Long,
        DateStyle::Full => SdkDateStyle::Full,
        DateStyle::None => SdkDateStyle::None,
    }
}

fn sdk_time_style(style: TimeStyle) -> SdkTimeStyle {
    match style {
        TimeStyle::Short => SdkTimeStyle::Short,
        TimeStyle::Medium => SdkTimeStyle::Medium,
        TimeStyle::Long => SdkTimeStyle::Long,
        TimeStyle::Full => SdkTimeStyle::Full,
        TimeStyle::None => SdkTimeStyle::None,
    }
}

fn try_sdk_format(now: DateTime<Utc>, ctx: &FormattingContext) -> Option<(String, String)> {
    let locale_data_version = ctx.locale_data_version.as_deref()?;
    let tzdb_version = ctx.tzdb_version.as_deref()?;
    let languages: Vec<&str> = if ctx.language_preferences.is_empty() {
        vec!["zh-Hans"]
    } else {
        ctx.language_preferences
            .iter()
            .map(String::as_str)
            .collect()
    };
    let locale = LocaleContext::create(
        &languages,
        &ctx.region,
        &ctx.time_zone,
        &ctx.hour_cycle,
        locale_data_version,
        tzdb_version,
    )
    .ok()?;
    let instant = SdkInstant::parse(&now.to_rfc3339()).ok()?;
    let date = locale
        .format_date_time(&instant, sdk_date_style(ctx.date_style), SdkTimeStyle::None)
        .ok()?;
    let time = locale
        .format_date_time(&instant, SdkDateStyle::None, sdk_time_style(ctx.time_style))
        .ok()?;
    Some((date.text, time.text))
}

/// Formats the login clock and the current month calendar.
pub fn format_clock(now: DateTime<Utc>, ctx: &FormattingContext) -> FormattedClock {
    let tz = parse_tz(&ctx.time_zone).unwrap_or(chrono_tz::UTC);
    let local = now.with_timezone(&tz);
    let today = local.date_naive();
    let (time, date, used_sdk_locale) = if let Some((sdk_date, sdk_time)) = try_sdk_format(now, ctx)
    {
        (sdk_time, sdk_date, true)
    } else {
        (
            fallback_time(&local, ctx),
            fallback_date(&local, ctx),
            false,
        )
    };
    let calendar = calendar_month(today.year(), today.month(), Some(today.day()), ctx);
    FormattedClock {
        time,
        date,
        calendar,
        used_sdk_locale,
    }
}

/// Builds the calendar for an explicitly navigated month.
pub fn calendar_for_month(
    year: i32,
    month: u32,
    now: DateTime<Utc>,
    ctx: &FormattingContext,
) -> CalendarMonth {
    let tz = parse_tz(&ctx.time_zone).unwrap_or(chrono_tz::UTC);
    let local = now.with_timezone(&tz);
    let today = local.date_naive();
    let today_day = if today.year() == year && today.month() == month {
        Some(today.day())
    } else {
        None
    };
    calendar_month(year, month, today_day, ctx)
}

/// Returns the first day of the month following the supplied one.
pub fn next_month(year: i32, month: u32) -> (i32, u32) {
    if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    }
}

/// Returns the first day of the month preceding the supplied one.
pub fn previous_month(year: i32, month: u32) -> (i32, u32) {
    if month == 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    }
}

/// Formats a time-of-day for display in the notification schedule summary.
pub fn format_time_of_day(minute: u16, ctx: &FormattingContext) -> String {
    let hour = minute / 60;
    let mins = minute % 60;
    if matches!(ctx.hour_cycle.as_str(), "h12" | "h11") {
        let hour12 = match hour % 12 {
            0 => 12,
            value => value,
        };
        if is_chinese(ctx) {
            let marker = if hour < 12 { "上午" } else { "下午" };
            format!("{marker} {hour12}:{mins:02}")
        } else {
            let marker = if hour < 12 { "AM" } else { "PM" };
            format!("{hour12}:{mins:02} {marker}")
        }
    } else {
        minute_to_clock(minute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn context(language: &str, tz: &str, hour_cycle: &str) -> FormattingContext {
        FormattingContext {
            language_preferences: vec![language.into()],
            region: "CN".into(),
            time_zone: tz.into(),
            hour_cycle: hour_cycle.into(),
            locale_data_version: None,
            tzdb_version: None,
            date_style: DateStyle::Short,
            time_style: TimeStyle::Short,
        }
    }

    #[test]
    fn renders_chinese_clock_and_calendar_in_login_timezone() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 2, 24, 0).unwrap();
        let ctx = context("zh-Hans-CN", "Asia/Shanghai", "h23");
        let clock = format_clock(now, &ctx);
        assert_eq!(clock.time, "10:24");
        assert_eq!(clock.date, "2026/12/17");
        assert_eq!(clock.calendar.title, "2026 年 12 月");
        assert_eq!(clock.calendar.time_zone_label, "上海");
        assert_eq!(clock.calendar.today, Some(17));
        // 2026-12-01 is a Tuesday (Monday-first index 1).
        assert_eq!(clock.calendar.cells[0], None);
        assert_eq!(clock.calendar.cells[1], Some(1));
        assert_eq!(clock.calendar.cells.len(), 1 + 31);
    }

    #[test]
    fn renders_english_clock_with_12_hour_cycle() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 14, 5, 0).unwrap();
        let ctx = context("en-US", "UTC", "h12");
        let clock = format_clock(now, &ctx);
        assert_eq!(clock.time, "2:05 PM");
        assert_eq!(clock.date, "Dec 17, 2026");
        assert_eq!(clock.calendar.title, "December 2026");
        assert_eq!(clock.calendar.weekday_labels[0], "Mon");
    }

    #[test]
    fn calendar_month_navigation_wraps_year() {
        assert_eq!(next_month(2026, 12), (2027, 1));
        assert_eq!(previous_month(2026, 1), (2025, 12));
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 2, 24, 0).unwrap();
        let ctx = context("zh-Hans-CN", "Asia/Shanghai", "h23");
        let january = calendar_for_month(2027, 1, now, &ctx);
        assert_eq!(january.title, "2027 年 1 月");
        assert_eq!(january.today, None);
        assert_eq!(
            january.cells.iter().filter(|cell| cell.is_some()).count(),
            31
        );
    }

    #[test]
    fn unknown_timezone_falls_back_to_utc_instead_of_panicking() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 2, 24, 0).unwrap();
        let ctx = context("zh-Hans-CN", "Not/AZone", "h23");
        let clock = format_clock(now, &ctx);
        assert_eq!(clock.time, "02:24");
        assert_eq!(clock.calendar.time_zone_label, "AZone");
    }
}
