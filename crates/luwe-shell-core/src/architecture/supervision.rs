//! Extension instance degradation, restart budgets and login-generation Shell
//! rebuild limits (M-204, C-207, C-R7, AC-210).

use std::collections::{BTreeMap, BTreeSet};

use super::config::ObjectId;

pub const MAX_AUTO_RESTARTS: u32 = 2;
pub const HEALTHY_RESET_SECONDS: u64 = 60;
pub const MAX_SHELL_REBUILDS_PER_LOGIN: u32 = 1;

/// C-R7 decision rule shared by the in-memory budget and the durable Session
/// launch ledger. Returns the updated rebuild count for this login
/// generation, or the trusted-recovery reason when another rebuild is not
/// allowed.
pub fn decide_shell_rebuild(
    rebuilds_used: u32,
    authorization_reverified: bool,
) -> Result<u32, String> {
    if !authorization_reverified {
        return Err("授权无法重验，进入 Seatloom 可信恢复且不启动旧实现".into());
    }
    if rebuilds_used < MAX_SHELL_REBUILDS_PER_LOGIN {
        Ok(rebuilds_used + 1)
    } else {
        Err(format!(
            "已用尽每登录代 {MAX_SHELL_REBUILDS_PER_LOGIN} 次自动重建额度，进入可信恢复"
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailureKind {
    UnknownProvider(String),
    ManifestError(String),
    PermissionDenied(String),
    ReportableError(String),
    AsyncTimeout(String),
    InstanceCrash(String),
}

impl FailureKind {
    pub fn is_crash(&self) -> bool {
        matches!(self, FailureKind::InstanceCrash(_))
    }

    pub fn reason(&self) -> String {
        match self {
            FailureKind::UnknownProvider(detail) => format!("未知 provider：{detail}"),
            FailureKind::ManifestError(detail) => format!("清单错误：{detail}"),
            FailureKind::PermissionDenied(detail) => format!("权限拒绝：{detail}"),
            FailureKind::ReportableError(detail) => format!("组件报告错误：{detail}"),
            FailureKind::AsyncTimeout(detail) => format!("异步调用超时：{detail}"),
            FailureKind::InstanceCrash(detail) => format!("实例崩溃：{detail}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstancePhase {
    Running {
        healthy_since_secs: u64,
    },
    Placeholder {
        reason: String,
        can_recover: bool,
        can_disable: bool,
    },
    Disabled {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceAction {
    AutoRestart { attempt: u32 },
    DegradedPlaceholder { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SupervisedInstance {
    pub object_id: ObjectId,
    pub login_generation: u64,
    pub phase: InstancePhase,
    pub auto_restarts_used: u32,
}

impl SupervisedInstance {
    pub fn running(object_id: ObjectId, login_generation: u64, now_secs: u64) -> Self {
        Self {
            object_id,
            login_generation,
            phase: InstancePhase::Running {
                healthy_since_secs: now_secs,
            },
            auto_restarts_used: 0,
        }
    }

    /// Checks whether the instance has been continuously healthy for at least
    /// `HEALTHY_RESET_SECONDS` (60s) and resets the crash restart counter only
    /// once that full window has elapsed.
    pub fn tick_healthy(&mut self, now_secs: u64) {
        if let InstancePhase::Running { healthy_since_secs } = self.phase {
            if now_secs.saturating_sub(healthy_since_secs) >= HEALTHY_RESET_SECONDS {
                self.auto_restarts_used = 0;
            }
        }
    }

    /// Records a failure on one instance without disturbing the rest of the
    /// desktop. Non-crash errors become local placeholders immediately; crashes
    /// auto-restart up to `MAX_AUTO_RESTARTS` (2) times unless the continuous
    /// 60s healthy window cleared the budget.
    pub fn record_failure(&mut self, failure: FailureKind, now_secs: u64) -> InstanceAction {
        self.tick_healthy(now_secs);
        if !failure.is_crash() {
            let reason = failure.reason();
            self.phase = InstancePhase::Placeholder {
                reason: reason.clone(),
                can_recover: true,
                can_disable: true,
            };
            return InstanceAction::DegradedPlaceholder { reason };
        }
        if self.auto_restarts_used < MAX_AUTO_RESTARTS {
            self.auto_restarts_used += 1;
            self.phase = InstancePhase::Running {
                healthy_since_secs: now_secs,
            };
            InstanceAction::AutoRestart {
                attempt: self.auto_restarts_used,
            }
        } else {
            let reason = format!(
                "{}（已达自动重启上限 {} 次，停留在占位等待手动恢复）",
                failure.reason(),
                MAX_AUTO_RESTARTS
            );
            self.phase = InstancePhase::Placeholder {
                reason: reason.clone(),
                can_recover: true,
                can_disable: true,
            };
            InstanceAction::DegradedPlaceholder { reason }
        }
    }

    /// Manual recovery brings a placeholder back to running while keeping its
    /// used restart count until it stays healthy for a full 60s window
    /// (TC-tech-210: 59s keeps count, 60s clears count).
    pub fn manual_recover(&mut self, now_secs: u64) -> bool {
        match self.phase {
            InstancePhase::Placeholder {
                can_recover: true, ..
            } => {
                self.phase = InstancePhase::Running {
                    healthy_since_secs: now_secs,
                };
                true
            }
            _ => false,
        }
    }

    pub fn disable(&mut self, reason: impl Into<String>) {
        self.phase = InstancePhase::Disabled {
            reason: reason.into(),
        };
    }
}

#[derive(Clone, Debug)]
pub struct InstanceSupervisor {
    login_generation: u64,
    instances: BTreeMap<ObjectId, SupervisedInstance>,
}

impl InstanceSupervisor {
    pub fn new(login_generation: u64) -> Self {
        Self {
            login_generation,
            instances: BTreeMap::new(),
        }
    }

    pub fn login_generation(&self) -> u64 {
        self.login_generation
    }

    pub fn start_instance(&mut self, object_id: ObjectId, now_secs: u64) {
        self.instances.insert(
            object_id.clone(),
            SupervisedInstance::running(object_id, self.login_generation, now_secs),
        );
    }

    pub fn instance(&self, object_id: &ObjectId) -> Option<&SupervisedInstance> {
        self.instances.get(object_id)
    }

    pub fn instance_mut(&mut self, object_id: &ObjectId) -> Option<&mut SupervisedInstance> {
        self.instances.get_mut(object_id)
    }

    pub fn instances(&self) -> impl Iterator<Item = &SupervisedInstance> {
        self.instances.values()
    }

    pub fn instances_mut(&mut self) -> impl Iterator<Item = &mut SupervisedInstance> {
        self.instances.values_mut()
    }

    /// Drops supervision for objects that no longer exist after a replacement.
    pub fn retain_ids(&mut self, keep: &BTreeSet<ObjectId>) {
        self.instances.retain(|id, _| keep.contains(id));
    }

    /// A new login generation clears all instance restart counters so counts
    /// are never inherited across logins (C-207).
    pub fn start_new_login_generation(&mut self, next_login_generation: u64) {
        self.login_generation = next_login_generation;
        self.instances.clear();
    }
}

// ---------------------------------------------------------------------------
// Shell-level fatal exit and C-R7 rebuild budget (per login generation)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EphemeralShellUi {
    pub open_popups: Vec<String>,
    pub active_toasts: Vec<u64>,
    pub pending_actions: Vec<u64>,
    pub pending_wishes: Vec<String>,
}

impl EphemeralShellUi {
    pub fn empty() -> Self {
        Self {
            open_popups: Vec::new(),
            active_toasts: Vec::new(),
            pending_actions: Vec::new(),
            pending_wishes: Vec::new(),
        }
    }

    pub fn is_clean(&self) -> bool {
        self.open_popups.is_empty()
            && self.active_toasts.is_empty()
            && self.pending_actions.is_empty()
            && self.pending_wishes.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FatalRecoveryDecision {
    AutoRebuild {
        login_generation: u64,
        rebuild_count: u32,
        rebuilt_ui: EphemeralShellUi,
    },
    TrustedRecovery {
        login_generation: u64,
        reason: String,
    },
}

/// Enforces C-R7 / C-207: at most one automatic Shell rebuild per login
/// generation, shared across all seats in that login. A second fatal exit or
/// failed authorization re-check enters Seatloom trusted recovery.
#[derive(Clone, Debug, Default)]
pub struct ShellRebuildBudget {
    rebuilds_by_login: BTreeMap<u64, u32>,
}

impl ShellRebuildBudget {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn rebuilds_used(&self, login_generation: u64) -> u32 {
        self.rebuilds_by_login
            .get(&login_generation)
            .copied()
            .unwrap_or(0)
    }

    pub fn record_fatal_exit(
        &mut self,
        login_generation: u64,
        _seat_id: &str,
        authorization_reverified: bool,
        _previous_ui: EphemeralShellUi,
    ) -> FatalRecoveryDecision {
        let used = self.rebuilds_used(login_generation);
        match decide_shell_rebuild(used, authorization_reverified) {
            Ok(next) => {
                self.rebuilds_by_login.insert(login_generation, next);
                FatalRecoveryDecision::AutoRebuild {
                    login_generation,
                    rebuild_count: next,
                    rebuilt_ui: EphemeralShellUi::empty(),
                }
            }
            Err(reason) => FatalRecoveryDecision::TrustedRecovery {
                login_generation,
                reason,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_faults_degrade_only_the_affected_instance() {
        let mut supervisor = InstanceSupervisor::new(1);
        let broken = ObjectId::new("widget.weather");
        let healthy = ObjectId::new("widget.clock");
        supervisor.start_instance(broken.clone(), 10);
        supervisor.start_instance(healthy.clone(), 10);

        for fault in [
            FailureKind::UnknownProvider("org.example.missing".into()),
            FailureKind::ManifestError("sdk mismatch".into()),
            FailureKind::PermissionDenied("network.access".into()),
            FailureKind::ReportableError("invalid payload".into()),
            FailureKind::AsyncTimeout("service.network 5s".into()),
        ] {
            let action = supervisor
                .instance_mut(&broken)
                .expect("broken instance")
                .record_failure(fault, 15);
            assert!(matches!(action, InstanceAction::DegradedPlaceholder { .. }));
            assert!(matches!(
                supervisor.instance(&broken).expect("broken").phase,
                InstancePhase::Placeholder {
                    can_recover: true,
                    can_disable: true,
                    ..
                }
            ));
            assert!(matches!(
                supervisor.instance(&healthy).expect("healthy").phase,
                InstancePhase::Running { .. }
            ));
        }
    }

    #[test]
    fn instance_crash_restarts_twice_then_stops_and_resets_only_after_60_healthy_seconds() {
        let mut supervisor = InstanceSupervisor::new(7);
        let target = ObjectId::new("widget.audio");
        supervisor.start_instance(target.clone(), 100);

        let inst = supervisor.instance_mut(&target).expect("inst");
        assert_eq!(
            inst.record_failure(FailureKind::InstanceCrash("panic 1".into()), 110),
            InstanceAction::AutoRestart { attempt: 1 }
        );
        assert_eq!(
            inst.record_failure(FailureKind::InstanceCrash("panic 2".into()), 120),
            InstanceAction::AutoRestart { attempt: 2 }
        );
        assert!(matches!(
            inst.record_failure(FailureKind::InstanceCrash("panic 3".into()), 130),
            InstanceAction::DegradedPlaceholder { .. }
        ));
        assert_eq!(inst.auto_restarts_used, MAX_AUTO_RESTARTS);

        // Manual recovery enters running; two independent branches test 59s vs 60s.
        let mut branch_59s = inst.clone();
        assert!(branch_59s.manual_recover(200));
        assert!(matches!(
            branch_59s.record_failure(FailureKind::InstanceCrash("crash at 59s".into()), 259),
            InstanceAction::DegradedPlaceholder { .. }
        ));
        assert_eq!(branch_59s.auto_restarts_used, MAX_AUTO_RESTARTS);

        let mut branch_60s = inst.clone();
        assert!(branch_60s.manual_recover(200));
        assert_eq!(
            branch_60s.record_failure(FailureKind::InstanceCrash("crash at 60s".into()), 260),
            InstanceAction::AutoRestart { attempt: 1 }
        );
        assert_eq!(
            branch_60s.record_failure(FailureKind::InstanceCrash("second after reset".into()), 265),
            InstanceAction::AutoRestart { attempt: 2 }
        );
        assert!(matches!(
            branch_60s.record_failure(FailureKind::InstanceCrash("third after reset".into()), 270),
            InstanceAction::DegradedPlaceholder { .. }
        ));

        // New login generation clears restart counts and never inherits them.
        supervisor.start_new_login_generation(8);
        assert!(supervisor.instance(&target).is_none());
        supervisor.start_instance(target.clone(), 300);
        assert_eq!(
            supervisor
                .instance(&target)
                .expect("fresh")
                .auto_restarts_used,
            0
        );
    }

    #[test]
    fn shell_fatal_rebuild_budget_is_shared_across_seats_per_login_generation() {
        let mut budget = ShellRebuildBudget::new();
        let dirty_ui = EphemeralShellUi {
            open_popups: vec!["popup.start-menu".into()],
            active_toasts: vec![1, 2],
            pending_actions: vec![42],
            pending_wishes: vec!["activate:w1".into()],
        };

        // First fatal exit on seat-1 auto-rebuilds cleanly without old UI state.
        let first = budget.record_fatal_exit(10, "seat-1", true, dirty_ui.clone());
        match first {
            FatalRecoveryDecision::AutoRebuild {
                login_generation,
                rebuild_count,
                rebuilt_ui,
            } => {
                assert_eq!(login_generation, 10);
                assert_eq!(rebuild_count, 1);
                assert!(rebuilt_ui.is_clean());
            }
            other => panic!("expected AutoRebuild, got {other:?}"),
        }
        assert_eq!(budget.rebuilds_used(10), 1);

        // Second fatal exit on seat-2 in the same login generation shares the
        // budget and must enter trusted recovery instead of auto-rebuilding.
        let second = budget.record_fatal_exit(10, "seat-2", true, dirty_ui.clone());
        assert!(matches!(
            second,
            FatalRecoveryDecision::TrustedRecovery {
                login_generation: 10,
                ..
            }
        ));

        // A new login generation starts with a fresh 1-rebuild budget, unless
        // authorization cannot be re-verified.
        let unverified = budget.record_fatal_exit(11, "seat-1", false, dirty_ui.clone());
        assert!(matches!(
            unverified,
            FatalRecoveryDecision::TrustedRecovery {
                login_generation: 11,
                ..
            }
        ));
        assert_eq!(budget.rebuilds_used(11), 0);
        let fresh_login = budget.record_fatal_exit(11, "seat-1", true, dirty_ui);
        assert!(matches!(
            fresh_login,
            FatalRecoveryDecision::AutoRebuild {
                login_generation: 11,
                rebuild_count: 1,
                ..
            }
        ));
    }
}
