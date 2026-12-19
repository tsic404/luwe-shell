//! Notification record store (C-18, C-19, C-74, C-75).

use chrono::{DateTime, Duration, Utc};

use crate::model::{
    AppIdentity, CloseReason, NotificationAction, NotificationInput, NotificationPreferencesView,
};
use crate::schedule::{evaluate_dnd, DndStatus};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationRecord {
    pub id: u64,
    pub sender: AppIdentity,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<NotificationAction>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub expire_timeout_ms: i32,
    pub transient: bool,
    pub read: bool,
    pub closed: Option<CloseReason>,
    pub action_valid: Vec<bool>,
    pub revision: u64,
}

impl NotificationRecord {
    pub fn is_active(&self) -> bool {
        self.closed.is_none()
    }

    pub fn is_history(&self) -> bool {
        !self.transient && self.is_active()
    }

    pub fn valid_actions(&self) -> Vec<&NotificationAction> {
        self.actions
            .iter()
            .zip(self.action_valid.iter())
            .filter(|(_, valid)| **valid)
            .map(|(action, _)| action)
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationClosedEvent {
    pub id: u64,
    pub reason: CloseReason,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionInvocation {
    pub id: u64,
    pub sender: AppIdentity,
    pub action_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotifyOutcome {
    pub id: u64,
    pub replaced: bool,
    pub closed_events: Vec<NotificationClosedEvent>,
}

/// In-memory notification service record set for one login session.
///
/// IDs embed the service instance generation so a restarted Shell never
/// matches a new record with an old sender ID (C-18).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationStore {
    instance_generation: u64,
    next_counter: u64,
    records: Vec<NotificationRecord>,
    revision: u64,
}

impl NotificationStore {
    pub fn new(instance_generation: u64) -> Self {
        Self {
            instance_generation,
            next_counter: 1,
            records: Vec::new(),
            revision: 0,
        }
    }

    pub fn instance_generation(&self) -> u64 {
        self.instance_generation
    }

    fn allocate_id(&mut self) -> u64 {
        let counter = self.next_counter;
        self.next_counter += 1;
        let generation = self.instance_generation.max(1) & 0xffff_ffff;
        (generation << 32) | (counter & 0xffff_ffff)
    }

    fn bump(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    pub fn notify(&mut self, input: NotificationInput) -> NotifyOutcome {
        let revision = self.bump();
        if input.replaces_id != 0 {
            if let Some(existing) = self.records.iter_mut().find(|record| {
                record.id == input.replaces_id
                    && record.sender == input.sender
                    && record.is_active()
                    && !record.transient
            }) {
                existing.app_name = input.app_name;
                existing.summary = input.summary;
                existing.body = input.body;
                existing.actions = input.actions;
                existing.action_valid = existing.actions.iter().map(|_| true).collect::<Vec<_>>();
                existing.expire_timeout_ms = input.expire_timeout_ms;
                existing.updated_at = input.timestamp;
                existing.revision = revision;
                return NotifyOutcome {
                    id: existing.id,
                    replaced: true,
                    closed_events: Vec::new(),
                };
            }
        }
        let id = self.allocate_id();
        let action_valid = vec![true; input.actions.len()];
        let record = NotificationRecord {
            id,
            sender: input.sender,
            app_name: input.app_name,
            summary: input.summary,
            body: input.body,
            actions: input.actions,
            created_at: input.timestamp,
            updated_at: input.timestamp,
            expire_timeout_ms: input.expire_timeout_ms,
            transient: input.transient,
            // A transient notification is never counted as unread.
            read: input.transient,
            closed: None,
            action_valid,
            revision,
        };
        self.records.push(record);
        NotifyOutcome {
            id,
            replaced: false,
            closed_events: Vec::new(),
        }
    }

    pub fn close_by_sender(
        &mut self,
        id: u64,
        sender: &AppIdentity,
    ) -> Vec<NotificationClosedEvent> {
        let revision = self.bump();
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.id == id && &record.sender == sender && record.is_active())
        {
            record.closed = Some(CloseReason::ClosedBySender);
            record.action_valid = vec![false; record.action_valid.len()];
            record.revision = revision;
            return vec![NotificationClosedEvent {
                id,
                reason: CloseReason::ClosedBySender,
            }];
        }
        Vec::new()
    }

    /// User clear or clear-all: dismissal reason 2, exactly once.
    pub fn clear(&mut self, id: u64) -> Vec<NotificationClosedEvent> {
        let revision = self.bump();
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.id == id && record.is_active())
        {
            record.closed = Some(CloseReason::Dismissed);
            record.action_valid = vec![false; record.action_valid.len()];
            record.revision = revision;
            return vec![NotificationClosedEvent {
                id,
                reason: CloseReason::Dismissed,
            }];
        }
        Vec::new()
    }

    pub fn clear_history(&mut self) -> Vec<NotificationClosedEvent> {
        let ids: Vec<u64> = self
            .records
            .iter()
            .filter(|record| record.is_history())
            .map(|record| record.id)
            .collect();
        let mut events = Vec::new();
        for id in ids {
            events.extend(self.clear(id));
        }
        events
    }

    /// Protocol expiry: reason 1, exactly once per active record.
    pub fn expire(&mut self, now: DateTime<Utc>) -> Vec<NotificationClosedEvent> {
        let mut events = Vec::new();
        let expired_ids: Vec<u64> = self
            .records
            .iter()
            .filter(|record| {
                record.is_active()
                    && record.expire_timeout_ms > 0
                    && now
                        >= record.updated_at
                            + Duration::milliseconds(record.expire_timeout_ms as i64)
            })
            .map(|record| record.id)
            .collect();
        for id in expired_ids {
            let revision = self.bump();
            if let Some(record) = self
                .records
                .iter_mut()
                .find(|record| record.id == id && record.is_active())
            {
                record.closed = Some(CloseReason::Expired);
                record.action_valid = vec![false; record.action_valid.len()];
                record.revision = revision;
                events.push(NotificationClosedEvent {
                    id,
                    reason: CloseReason::Expired,
                });
            }
        }
        events
    }

    /// Marking read never closes the notification and never touches the
    /// banner's expiry.
    pub fn mark_read(&mut self, id: u64) -> bool {
        let Some(index) = self
            .records
            .iter()
            .position(|record| record.id == id && record.is_active())
        else {
            return false;
        };
        if !self.records[index].read {
            self.records[index].read = true;
            let revision = self.bump();
            self.records[index].revision = revision;
        }
        true
    }

    pub fn mark_all_read(&mut self) {
        let targets: Vec<u64> = self
            .records
            .iter()
            .filter(|record| record.is_history() && !record.read)
            .map(|record| record.id)
            .collect();
        for id in targets {
            self.mark_read(id);
        }
    }

    pub fn invoke_action(
        &mut self,
        id: u64,
        action_key: &str,
        now: DateTime<Utc>,
    ) -> Option<ActionInvocation> {
        self.expire(now);
        let index = self
            .records
            .iter()
            .position(|record| record.id == id && record.is_active())?;
        let action_index = self.records[index]
            .actions
            .iter()
            .position(|action| action.key == action_key)?;
        if !self.records[index]
            .action_valid
            .get(action_index)
            .copied()
            .unwrap_or(false)
        {
            return None;
        }
        // A delivered action is not delivered twice for the same record.
        self.records[index].action_valid[action_index] = false;
        let revision = self.bump();
        self.records[index].revision = revision;
        Some(ActionInvocation {
            id,
            sender: self.records[index].sender.clone(),
            action_key: action_key.to_string(),
        })
    }

    pub fn record(&self, id: u64) -> Option<&NotificationRecord> {
        self.records.iter().find(|record| record.id == id)
    }

    pub fn records(&self) -> &[NotificationRecord] {
        &self.records
    }

    /// Active non-transient records, newest first.
    pub fn history(&self) -> Vec<&NotificationRecord> {
        let mut records: Vec<&NotificationRecord> = self
            .records
            .iter()
            .filter(|record| record.is_history())
            .collect();
        records.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.id.cmp(&a.id))
        });
        records
    }

    pub fn active_records(&self) -> Vec<&NotificationRecord> {
        self.records
            .iter()
            .filter(|record| record.is_active())
            .collect()
    }

    pub fn unread_count(&self) -> usize {
        self.records
            .iter()
            .filter(|record| record.is_history() && !record.read)
            .count()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// Banner suppression from C-74/C-75: per verified application identity,
/// manual DND, scheduled DND and trusted/locked surfaces.
pub fn banner_allowed(
    record: &NotificationRecord,
    prefs: &NotificationPreferencesView,
    dnd: &DndStatus,
    trusted_or_locked: bool,
) -> bool {
    if trusted_or_locked || !record.is_active() {
        return false;
    }
    if prefs.banner_disabled.contains(&record.sender) {
        return false;
    }
    !dnd.effective
}

pub fn current_dnd(
    prefs: &NotificationPreferencesView,
    now: DateTime<Utc>,
    time_zone: &str,
) -> Result<DndStatus, String> {
    let schedule = prefs.dnd.schedule.as_ref();
    evaluate_dnd(schedule, prefs.dnd.manual, now, time_zone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DndSchedule;
    use chrono::TimeZone;

    fn input(id: u64, sender: &str, summary: &str, at: DateTime<Utc>) -> NotificationInput {
        NotificationInput {
            replaces_id: id,
            sender: AppIdentity::new(sender, "main"),
            app_name: "文件".into(),
            summary: summary.into(),
            body: "光谱素材".into(),
            actions: vec![NotificationAction {
                key: "open".into(),
                label: "打开".into(),
            }],
            expire_timeout_ms: 0,
            transient: false,
            timestamp: at,
        }
    }

    fn t(seconds: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 18, 10, 0, 0).unwrap() + Duration::seconds(seconds)
    }

    #[test]
    fn replace_updates_one_record_without_counting_extra_unread() {
        let mut store = NotificationStore::new(1);
        let first = store.notify(input(0, "files.desktop", "后台复制", t(0)));
        assert!(!first.replaced);
        assert_eq!(store.unread_count(), 1);

        let second = store.notify(input(first.id, "files.desktop", "后台复制完成", t(5)));
        assert!(second.replaced);
        assert_eq!(second.id, first.id);
        assert_eq!(store.history().len(), 1);
        assert_eq!(store.unread_count(), 1);
        assert_eq!(store.record(first.id).unwrap().summary, "后台复制完成");
    }

    #[test]
    fn replacement_only_matches_active_record_of_same_verified_sender() {
        let mut store = NotificationStore::new(1);
        let first = store.notify(input(0, "files.desktop", "A", t(0)));
        let other = store.notify(input(first.id, "terminal.desktop", "B", t(1)));
        assert!(!other.replaced);
        assert_ne!(other.id, first.id);
        assert_eq!(store.history().len(), 2);

        let mut closed_input = input(first.id, "files.desktop", "C", t(2));
        closed_input.replaces_id = first.id;
        store.clear(first.id);
        let after_close = store.notify(closed_input);
        assert!(!after_close.replaced);
    }

    #[test]
    fn dismissal_banner_expiry_and_sender_close_have_distinct_reasons() {
        let mut store = NotificationStore::new(1);
        let a = store.notify(input(0, "files.desktop", "A", t(0)));
        let b = store.notify(input(0, "terminal.desktop", "B", t(0)));
        let c = store.notify(input(0, "editor.desktop", "C", t(0)));

        let dismissed = store.clear(a.id);
        assert_eq!(
            dismissed,
            vec![NotificationClosedEvent {
                id: a.id,
                reason: CloseReason::Dismissed
            }]
        );
        assert!(store.clear(a.id).is_empty());

        let by_sender = store.close_by_sender(b.id, &AppIdentity::new("terminal.desktop", "main"));
        assert_eq!(by_sender[0].reason, CloseReason::ClosedBySender);
        assert!(store
            .close_by_sender(b.id, &AppIdentity::new("terminal.desktop", "main"))
            .is_empty());

        let mut expiring = input(0, "files.desktop", "D", t(0));
        expiring.expire_timeout_ms = 1000;
        let d = store.notify(expiring);
        let expired = store.expire(t(1));
        assert_eq!(
            expired,
            vec![NotificationClosedEvent {
                id: d.id,
                reason: CloseReason::Expired
            }]
        );
        assert!(store.expire(t(2)).is_empty());
        assert_eq!(store.record(c.id).unwrap().closed, None);
    }

    #[test]
    fn transient_notifications_do_not_enter_history_or_unread() {
        let mut store = NotificationStore::new(1);
        let mut transient = input(0, "files.desktop", "临时", t(0));
        transient.transient = true;
        let outcome = store.notify(transient);
        assert_eq!(store.unread_count(), 0);
        assert!(store.history().is_empty());
        assert!(store.record(outcome.id).is_some());
        assert_eq!(store.active_records().len(), 1);
    }

    #[test]
    fn dismissed_banner_does_not_close_or_change_read_state() {
        let mut store = NotificationStore::new(1);
        let a = store.notify(input(0, "files.desktop", "A", t(0)));
        // Banner dismissal is a Shell-side presentation event; the store is
        // unchanged and the record stays in history and unread.
        assert_eq!(store.record(a.id).unwrap().closed, None);
        assert!(!store.record(a.id).unwrap().read);
        assert_eq!(store.history().len(), 1);

        assert!(store.mark_read(a.id));
        assert!(store.record(a.id).unwrap().read);
        assert_eq!(store.record(a.id).unwrap().closed, None);
        assert_eq!(store.history().len(), 1);
        assert_eq!(store.unread_count(), 0);
    }

    #[test]
    fn actions_only_deliver_to_original_sender_and_never_twice() {
        let mut store = NotificationStore::new(1);
        let a = store.notify(input(0, "files.desktop", "A", t(0)));
        let invocation = store
            .invoke_action(a.id, "open", t(1))
            .expect("valid action");
        assert_eq!(invocation.sender, AppIdentity::new("files.desktop", "main"));
        assert_eq!(invocation.action_key, "open");
        assert!(store.invoke_action(a.id, "open", t(2)).is_none());
        assert!(store.invoke_action(a.id, "missing", t(2)).is_none());
    }

    #[test]
    fn replaced_or_closed_actions_are_invalidated() {
        let mut store = NotificationStore::new(1);
        let a = store.notify(input(0, "files.desktop", "A", t(0)));
        store.notify(input(a.id, "files.desktop", "A2", t(1)));
        // New actions are fresh, old action key is gone.
        assert!(store.invoke_action(a.id, "old", t(2)).is_none());
        store.clear(a.id);
        assert!(store.invoke_action(a.id, "open", t(3)).is_none());
    }

    #[test]
    fn old_ids_never_hit_new_instance_records() {
        let mut first = NotificationStore::new(1);
        let old = first.notify(input(0, "files.desktop", "A", t(0)));
        let mut restarted = NotificationStore::new(2);
        let fresh = restarted.notify(input(0, "files.desktop", "B", t(1)));
        assert_ne!(old.id, fresh.id);
        assert!(restarted.invoke_action(old.id, "open", t(2)).is_none());
        assert!(restarted.clear(old.id).is_empty());
    }

    #[test]
    fn per_app_identity_and_dnd_control_banners_only() {
        let mut store = NotificationStore::new(1);
        let a = store.notify(input(0, "files.desktop", "A", t(0)));
        let record = store.record(a.id).unwrap();
        let mut prefs = NotificationPreferencesView {
            banner_disabled: vec![AppIdentity::new("files.desktop", "main")],
            dnd: crate::model::DndPreferences {
                manual: false,
                schedule: None,
                confirmed_revision: None,
                save_failure_reason: None,
            },
            privacy_entry: crate::model::SettingsEntryState::Available,
        };
        let dnd = current_dnd(&prefs, t(0), "UTC").unwrap();
        assert!(!banner_allowed(record, &prefs, &dnd, false));
        // Same display name with a different verified identity is unaffected.
        let other = NotificationRecord {
            sender: AppIdentity::new("files.desktop", "badge"),
            ..record.clone()
        };
        assert!(banner_allowed(&other, &prefs, &dnd, false));
        // Disabling banners does not change history/unread.
        assert_eq!(store.unread_count(), 1);
        assert_eq!(store.history().len(), 1);

        prefs.banner_disabled.clear();
        prefs.dnd.schedule = Some(DndSchedule {
            enabled: true,
            start_weekdays: vec![5],
            start_minute: 22 * 60,
            end_minute: 7 * 60,
        });
        // Friday 23:00 UTC falls inside the Friday 22:00 -> 07:00 window.
        let dnd = current_dnd(&prefs, t(13 * 3600), "UTC").unwrap();
        assert!(!banner_allowed(record, &prefs, &dnd, false));
        assert!(!banner_allowed(record, &prefs, &dnd, true));
    }
}
