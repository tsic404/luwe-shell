//! Cross-midnight weekly DND schedule evaluation (C-75 / TC-tech-95).

use std::str::FromStr;

use chrono::{DateTime, Datelike, Timelike, Utc};
use chrono_tz::Tz;

use crate::model::DndSchedule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DndReason {
    Off,
    Manual,
    Scheduled,
    ManualAndScheduled,
}

impl DndReason {
    pub fn label(self) -> &'static str {
        match self {
            DndReason::Off => "当前未生效",
            DndReason::Manual => "手动勿扰",
            DndReason::Scheduled => "本次按计划勿扰",
            DndReason::ManualAndScheduled => "手动与计划同时生效",
        }
    }
}

/// The concrete schedule instance that is active at the evaluated instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduleInstance {
    /// Monday = 1 .. Sunday = 7.
    pub start_weekday: u8,
    pub start_minute: u16,
    pub end_weekday: u8,
    pub end_minute: u16,
    pub cross_midnight: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DndStatus {
    pub manual: bool,
    pub scheduled: bool,
    pub effective: bool,
    pub reason: DndReason,
    pub active_instance: Option<ScheduleInstance>,
}

fn next_weekday(weekday: u8) -> u8 {
    if weekday >= 7 {
        1
    } else {
        weekday + 1
    }
}

/// Evaluates the login's effective plan at the supplied instant in the login's
/// display timezone. Returns `Err` when the timezone is unknown.
pub fn evaluate_dnd(
    schedule: Option<&DndSchedule>,
    manual: bool,
    now: DateTime<Utc>,
    time_zone: &str,
) -> Result<DndStatus, String> {
    let tz = Tz::from_str(time_zone).map_err(|_| format!("未知时区：{time_zone}"))?;
    let local = now.with_timezone(&tz);
    let local_date = local.date_naive();
    let minute = (local.hour() * 60 + local.minute()) as u16;
    let today = local_date.weekday().number_from_monday() as u8;
    let previous = local_date
        .pred_opt()
        .map(|date| date.weekday().number_from_monday() as u8);

    let mut scheduled = false;
    let mut active_instance = None;
    if let Some(plan) = schedule {
        if plan.enabled && plan.validate().is_ok() {
            let weekdays = plan.normalized_weekdays();
            if plan.start_minute < plan.end_minute {
                if weekdays.contains(&today)
                    && minute >= plan.start_minute
                    && minute < plan.end_minute
                {
                    scheduled = true;
                    active_instance = Some(ScheduleInstance {
                        start_weekday: today,
                        start_minute: plan.start_minute,
                        end_weekday: today,
                        end_minute: plan.end_minute,
                        cross_midnight: false,
                    });
                }
            } else {
                if weekdays.contains(&today) && minute >= plan.start_minute {
                    scheduled = true;
                    active_instance = Some(ScheduleInstance {
                        start_weekday: today,
                        start_minute: plan.start_minute,
                        end_weekday: next_weekday(today),
                        end_minute: plan.end_minute,
                        cross_midnight: true,
                    });
                } else if minute < plan.end_minute
                    && previous.is_some_and(|day| weekdays.contains(&day))
                {
                    scheduled = true;
                    active_instance = Some(ScheduleInstance {
                        start_weekday: previous.unwrap_or(today),
                        start_minute: plan.start_minute,
                        end_weekday: today,
                        end_minute: plan.end_minute,
                        cross_midnight: true,
                    });
                }
            }
        }
    }

    let reason = match (manual, scheduled) {
        (false, false) => DndReason::Off,
        (true, false) => DndReason::Manual,
        (false, true) => DndReason::Scheduled,
        (true, true) => DndReason::ManualAndScheduled,
    };
    Ok(DndStatus {
        manual,
        scheduled,
        effective: manual || scheduled,
        reason,
        active_instance,
    })
}

pub fn weekday_label(weekday: u8) -> &'static str {
    match weekday {
        1 => "周一",
        2 => "周二",
        3 => "周三",
        4 => "周四",
        5 => "周五",
        6 => "周六",
        _ => "周日",
    }
}

pub fn format_minute_of_day(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// Human-readable description of a schedule instance for the notification
/// center, e.g. `周五 22:00 – 次日 07:00`.
pub fn describe_instance(instance: &ScheduleInstance) -> String {
    let start = format!(
        "{} {}",
        weekday_label(instance.start_weekday),
        format_minute_of_day(instance.start_minute)
    );
    if instance.cross_midnight {
        format!(
            "{start} – 次日 {}",
            format_minute_of_day(instance.end_minute)
        )
    } else {
        format!("{start} – {}", format_minute_of_day(instance.end_minute))
    }
}

/// Description of the configured plan when no instance is currently active.
pub fn describe_plan(plan: &DndSchedule) -> String {
    let days = plan.normalized_weekdays();
    let first = days.first().copied().unwrap_or(1);
    let day_label = if days.len() > 1 {
        format!("{}等{}天", weekday_label(first), days.len())
    } else {
        weekday_label(first).to_string()
    };
    if plan.start_minute > plan.end_minute {
        format!(
            "{day_label} {} – 次日 {}",
            format_minute_of_day(plan.start_minute),
            format_minute_of_day(plan.end_minute)
        )
    } else {
        format!(
            "{day_label} {} – {}",
            format_minute_of_day(plan.start_minute),
            format_minute_of_day(plan.end_minute)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn plan(days: &[u8], start: u16, end: u16) -> DndSchedule {
        DndSchedule {
            enabled: true,
            start_weekdays: days.to_vec(),
            start_minute: start,
            end_minute: end,
        }
    }

    fn at(utc: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(utc)
            .expect("valid timestamp")
            .with_timezone(&Utc)
    }

    fn scheduled(is: &str, schedule: &DndSchedule, tz: &str) -> bool {
        evaluate_dnd(Some(schedule), false, at(is), tz)
            .expect("valid timezone")
            .scheduled
    }

    #[test]
    fn cross_midnight_tail_belongs_to_selected_start_day() {
        // Friday 22:00 -> Saturday 07:00. 2026-12-18 is a Friday.
        let friday_night = plan(&[5], 22 * 60, 7 * 60);

        // Evaluate in UTC directly for calendar clarity.
        let fri_night_utc = friday_night.clone();
        assert!(!scheduled("2026-12-18T21:59:00Z", &fri_night_utc, "UTC"));
        assert!(scheduled("2026-12-18T22:00:00Z", &fri_night_utc, "UTC"));
        assert!(scheduled("2026-12-19T00:00:00Z", &fri_night_utc, "UTC"));
        assert!(scheduled("2026-12-19T06:59:00Z", &fri_night_utc, "UTC"));
        assert!(!scheduled("2026-12-19T07:00:00Z", &fri_night_utc, "UTC"));
        assert!(!scheduled("2026-12-19T22:30:00Z", &fri_night_utc, "UTC"));
        // Friday evening before start.
        assert!(!scheduled("2026-12-18T21:00:00Z", &fri_night_utc, "UTC"));

        // The same instant shifts with the login display timezone.
        assert!(scheduled(
            "2026-12-18T21:30:00Z",
            &fri_night_utc,
            "Asia/Shanghai"
        )); // Sat 05:30 local -> Friday instance
        assert!(!scheduled("2026-12-18T21:30:00Z", &fri_night_utc, "UTC")); // Fri 21:30 local
    }

    #[test]
    fn sunday_cross_midnight_carries_into_monday() {
        let sunday_night = plan(&[7], 22 * 60, 7 * 60);
        assert!(scheduled("2026-12-20T22:00:00Z", &sunday_night, "UTC"));
        assert!(scheduled("2026-12-21T00:00:00Z", &sunday_night, "UTC"));
        assert!(scheduled("2026-12-21T06:59:00Z", &sunday_night, "UTC"));
        assert!(!scheduled("2026-12-21T07:00:00Z", &sunday_night, "UTC"));
        assert!(!scheduled("2026-12-21T22:30:00Z", &sunday_night, "UTC"));
    }

    #[test]
    fn same_day_window_is_half_open() {
        let friday_morning = plan(&[5], 8 * 60, 9 * 60);
        assert!(!scheduled("2026-12-18T07:59:00Z", &friday_morning, "UTC"));
        assert!(scheduled("2026-12-18T08:00:00Z", &friday_morning, "UTC"));
        assert!(!scheduled("2026-12-18T09:00:00Z", &friday_morning, "UTC"));
        assert!(!scheduled("2026-12-19T08:00:00Z", &friday_morning, "UTC"));
    }

    #[test]
    fn midnight_end_is_exclusive() {
        let friday_until_midnight = plan(&[5], 22 * 60, 0);
        assert!(scheduled(
            "2026-12-18T23:59:00Z",
            &friday_until_midnight,
            "UTC"
        ));
        assert!(!scheduled(
            "2026-12-19T00:00:00Z",
            &friday_until_midnight,
            "UTC"
        ));
    }

    #[test]
    fn spring_forward_gap_is_not_backfilled() {
        let sunday_gap = plan(&[7], 2 * 60 + 15, 2 * 60 + 45);
        // 2026-03-08 America/New_York springs forward 02:00 -> 03:00.
        assert!(!scheduled(
            "2026-03-08T06:59:00Z",
            &sunday_gap,
            "America/New_York"
        ));
        assert!(!scheduled(
            "2026-03-08T07:00:00Z",
            &sunday_gap,
            "America/New_York"
        ));
    }

    #[test]
    fn fall_back_repeated_local_hour_is_evaluated_per_instant() {
        let sunday_fold = plan(&[7], 60 + 15, 60 + 45);
        // 2026-11-01 America/New_York falls back 02:00 -> 01:00.
        assert!(scheduled(
            "2026-11-01T05:30:00Z",
            &sunday_fold,
            "America/New_York"
        ));
        assert!(scheduled(
            "2026-11-01T06:30:00Z",
            &sunday_fold,
            "America/New_York"
        ));
        assert!(!scheduled(
            "2026-11-01T06:45:00Z",
            &sunday_fold,
            "America/New_York"
        ));
    }

    #[test]
    fn manual_and_schedule_reasons_are_distinct() {
        let saturday_early = at("2026-12-19T00:00:00Z");
        let plan = plan(&[5], 22 * 60, 7 * 60);
        let manual_on = evaluate_dnd(Some(&plan), true, saturday_early, "UTC").unwrap();
        assert_eq!(manual_on.reason, DndReason::ManualAndScheduled);
        assert!(manual_on.effective);

        let manual_off = evaluate_dnd(Some(&plan), false, saturday_early, "UTC").unwrap();
        assert_eq!(manual_off.reason, DndReason::Scheduled);
        assert!(manual_off.effective);

        let outside_on =
            evaluate_dnd(Some(&plan), true, at("2026-12-19T22:30:00Z"), "UTC").unwrap();
        assert_eq!(outside_on.reason, DndReason::Manual);
        assert!(outside_on.effective);

        let outside_off =
            evaluate_dnd(Some(&plan), false, at("2026-12-19T22:30:00Z"), "UTC").unwrap();
        assert_eq!(outside_off.reason, DndReason::Off);
        assert!(!outside_off.effective);
    }

    #[test]
    fn disabled_or_missing_plan_only_follows_manual() {
        let mut disabled = plan(&[5], 22 * 60, 7 * 60);
        disabled.enabled = false;
        let status =
            evaluate_dnd(Some(&disabled), false, at("2026-12-18T22:00:00Z"), "UTC").unwrap();
        assert!(!status.scheduled);
        assert_eq!(status.reason, DndReason::Off);

        let none = evaluate_dnd(None, true, at("2026-12-18T22:00:00Z"), "UTC").unwrap();
        assert_eq!(none.reason, DndReason::Manual);
    }

    #[test]
    fn instance_description_distinguishes_next_day() {
        let friday = plan(&[5], 22 * 60, 7 * 60);
        let status = evaluate_dnd(
            Some(&friday),
            false,
            Utc.with_ymd_and_hms(2026, 12, 19, 0, 0, 0).unwrap(),
            "UTC",
        )
        .unwrap();
        let instance = status.active_instance.expect("active instance");
        assert_eq!(describe_instance(&instance), "周五 22:00 – 次日 07:00");
    }
}
