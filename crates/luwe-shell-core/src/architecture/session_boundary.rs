//! Durable Session-owned Shell launch boundary for C-R7 / C-207.
//!
//! Session launches one managed Shell per graphical login and owns the
//! trusted-recovery decision. This module gives the Shell process a real
//! startup boundary backed by a per-login ledger that survives Session
//! restarts: the first launch proceeds, an unexpected exit allows at most one
//! automatic rebuild for that login generation (shared across seats), and a
//! second failure or unverified authorization stops before starting the GTK
//! host so the launcher can stay in Seatloom trusted recovery.
//!
//! The launcher sets `LUWE_SHELL_SESSION_LOGIN_REF` (opaque login instance and
//! generation) and, after re-verifying authorization, sets
//! `LUWE_SHELL_SESSION_AUTH_REVERIFIED=1`. When `LUWE_SHELL_SESSION_LOGIN_REF`
//! is absent (local development, screenshots, CI), the Shell runs unguarded.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::supervision::decide_shell_rebuild;

pub const LOGIN_REF_ENV: &str = "LUWE_SHELL_SESSION_LOGIN_REF";
pub const SEAT_ID_ENV: &str = "LUWE_SHELL_SESSION_SEAT_ID";
pub const AUTH_REVERIFIED_ENV: &str = "LUWE_SHELL_SESSION_AUTH_REVERIFIED";
pub const LEDGER_DIR_ENV: &str = "LUWE_SHELL_SESSION_LEDGER_DIR";

/// Exit status used to tell the Session/system launcher that the Shell refused
/// to start a further rebuild and requires Seatloom trusted recovery.
pub const TRUSTED_RECOVERY_EXIT_CODE: i32 = 78;
pub const TRUSTED_RECOVERY_PREFIX: &str = "TRUSTED_RECOVERY:";

const LEDGER_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchContext {
    /// Opaque login instance + generation assigned by Session.
    pub login_ref: String,
    pub seat_id: String,
    pub authorization_reverified: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchStop {
    TrustedRecovery { login_ref: String, reason: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LaunchPhase {
    /// The Shell process of this launch is expected to be running.
    Running,
    /// The Shell reported a fatal exit and consumed this launch.
    Fatal,
    /// The Shell exited through the normal logout path.
    Orderly,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RebuildLedger {
    version: u32,
    login_ref: String,
    rebuilds_used: u32,
    phase: LaunchPhase,
    pid: u32,
    seat_id: String,
    #[serde(default)]
    last_failure: String,
}

#[derive(Clone, Debug)]
pub struct SessionBoundary {
    ledger_path: PathBuf,
    login_ref: String,
    pid: u32,
    rebuild: bool,
    rebuilds_used: u32,
}

impl SessionBoundary {
    /// Engages the boundary only when the launcher supplied a login reference.
    pub fn enter_from_env() -> Result<Option<Self>, LaunchStop> {
        let login_ref = match std::env::var(LOGIN_REF_ENV) {
            Ok(value) if !value.trim().is_empty() => value,
            _ => return Ok(None),
        };
        let seat_id = std::env::var(SEAT_ID_ENV).unwrap_or_default();
        let authorization_reverified =
            std::env::var(AUTH_REVERIFIED_ENV).ok().as_deref() == Some("1");
        let ledger_dir = match std::env::var_os(LEDGER_DIR_ENV) {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => match std::env::var_os("XDG_RUNTIME_DIR") {
                Some(runtime) if !runtime.is_empty() => PathBuf::from(runtime)
                    .join("luwe-shell")
                    .join("rebuild-ledger"),
                _ => {
                    return Err(LaunchStop::TrustedRecovery {
                        login_ref,
                        reason: "缺少 XDG_RUNTIME_DIR，无法记录每登录代重建账".into(),
                    });
                }
            },
        };
        Self::begin(
            LaunchContext {
                login_ref,
                seat_id,
                authorization_reverified,
            },
            ledger_dir,
            std::process::id(),
        )
        .map(Some)
    }

    /// Applies the C-R7 budget to this launch. Only one automatic rebuild is
    /// allowed per login generation; the ledger file keeps the count across
    /// Session restarts and across seats.
    pub fn begin(
        context: LaunchContext,
        ledger_dir: PathBuf,
        pid: u32,
    ) -> Result<Self, LaunchStop> {
        let ledger_path = ledger_dir.join(ledger_filename(&context.login_ref));
        let existing = read_ledger(&ledger_path).map_err(|reason| LaunchStop::TrustedRecovery {
            login_ref: context.login_ref.clone(),
            reason,
        })?;

        let (rebuild, rebuilds_used) = match existing {
            None => (false, 0),
            Some(ledger) => {
                if ledger.login_ref != context.login_ref {
                    return Err(LaunchStop::TrustedRecovery {
                        login_ref: context.login_ref.clone(),
                        reason: "重建账的登录代与本次启动不一致".into(),
                    });
                }
                match ledger.phase {
                    LaunchPhase::Orderly => (false, ledger.rebuilds_used),
                    LaunchPhase::Running if process_alive(ledger.pid) => {
                        return Err(LaunchStop::TrustedRecovery {
                            login_ref: context.login_ref.clone(),
                            reason: format!(
                                "本登录代已有活动的 Shell 实例（pid {}），不启动第二个实例",
                                ledger.pid
                            ),
                        });
                    }
                    LaunchPhase::Running | LaunchPhase::Fatal => {
                        let next = decide_shell_rebuild(
                            ledger.rebuilds_used,
                            context.authorization_reverified,
                        )
                        .map_err(|reason| LaunchStop::TrustedRecovery {
                            login_ref: context.login_ref.clone(),
                            reason,
                        })?;
                        (true, next)
                    }
                }
            }
        };

        let ledger = RebuildLedger {
            version: LEDGER_VERSION,
            login_ref: context.login_ref.clone(),
            rebuilds_used,
            phase: LaunchPhase::Running,
            pid,
            seat_id: context.seat_id,
            last_failure: String::new(),
        };
        write_ledger(&ledger_path, &ledger).map_err(|reason| LaunchStop::TrustedRecovery {
            login_ref: context.login_ref.clone(),
            reason,
        })?;
        Ok(Self {
            ledger_path,
            login_ref: context.login_ref,
            pid,
            rebuild,
            rebuilds_used,
        })
    }

    pub fn login_ref(&self) -> &str {
        &self.login_ref
    }

    pub fn is_rebuild(&self) -> bool {
        self.rebuild
    }

    pub fn rebuilds_used(&self) -> u32 {
        self.rebuilds_used
    }

    pub fn ledger_path(&self) -> &Path {
        &self.ledger_path
    }

    /// Records a clean Shell exit (logout or normal shutdown) so the next
    /// launch in this login generation does not count it as a fatal exit.
    pub fn finish_orderly(self) -> Result<(), String> {
        self.finish(LaunchPhase::Orderly, String::new())
    }

    /// Records a fatal Shell exit so the next launch consumes the one
    /// automatic rebuild for this login generation, or enters trusted
    /// recovery if the budget is already spent.
    pub fn finish_fatal(self, reason: impl Into<String>) -> Result<(), String> {
        self.finish(LaunchPhase::Fatal, reason.into())
    }

    fn finish(self, phase: LaunchPhase, failure: String) -> Result<(), String> {
        let mut ledger = read_ledger(&self.ledger_path)?
            .ok_or_else(|| format!("重建账丢失：{}", self.ledger_path.display()))?;
        if ledger.login_ref != self.login_ref || ledger.pid != self.pid {
            return Err("重建账已被本次启动之外的实例更新，保留现值".into());
        }
        ledger.phase = phase;
        ledger.last_failure = failure;
        write_ledger(&self.ledger_path, &ledger)
    }
}

fn ledger_filename(login_ref: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in login_ref.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}.toml")
}

fn read_ledger(path: &Path) -> Result<Option<RebuildLedger>, String> {
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("无法读取重建账 {}：{error}", path.display())),
    };
    let ledger: RebuildLedger =
        toml::from_str(&source).map_err(|error| format!("重建账格式无效：{error}"))?;
    if ledger.version != LEDGER_VERSION {
        return Err(format!(
            "重建账版本 {} 不被宿主支持（期望 {LEDGER_VERSION}）",
            ledger.version
        ));
    }
    Ok(Some(ledger))
}

fn write_ledger(path: &Path, ledger: &RebuildLedger) -> Result<(), String> {
    let Some(parent) = path.parent() else {
        return Err("重建账路径没有父目录".into());
    };
    fs::create_dir_all(parent)
        .map_err(|error| format!("无法创建重建账目录 {}：{error}", parent.display()))?;
    restrict_directory(parent);
    let source = toml::to_string(ledger).map_err(|error| format!("无法序列化重建账：{error}"))?;
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("ledger"),
        std::process::id()
    ));
    write_private_file(&temporary, source.as_bytes())
        .map_err(|error| format!("无法写入重建账临时文件：{error}"))?;
    fs::rename(&temporary, path)
        .map_err(|error| format!("无法提交重建账 {}：{error}", path.display()))
}

#[cfg(unix)]
fn restrict_directory(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn restrict_directory(_path: &Path) {}

#[cfg(unix)]
fn write_private_file(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_private_file(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        Path::new("/proc").join(pid.to_string()).exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    struct TempLedgerDir(PathBuf);

    impl TempLedgerDir {
        fn new() -> Self {
            let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!(
                "luwe-shell-session-boundary-{}-{id}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("temp ledger dir");
            Self(path)
        }

        fn path(&self) -> PathBuf {
            self.0.clone()
        }
    }

    impl Drop for TempLedgerDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn context(login_ref: &str, seat: &str, authorized: bool) -> LaunchContext {
        LaunchContext {
            login_ref: login_ref.to_string(),
            seat_id: seat.to_string(),
            authorization_reverified: authorized,
        }
    }

    fn current_pid() -> u32 {
        std::process::id()
    }

    const DEAD_PID: u32 = 4_000_000_000;

    #[test]
    fn first_launch_and_orderly_relaunch_do_not_consume_the_rebuild_budget() {
        let dir = TempLedgerDir::new();
        let first =
            SessionBoundary::begin(context("login-a", "seat-1", false), dir.path(), DEAD_PID)
                .expect("first launch");
        assert!(!first.is_rebuild());
        assert_eq!(first.rebuilds_used(), 0);
        first.finish_orderly().expect("orderly exit");

        let relaunch = SessionBoundary::begin(
            context("login-a", "seat-1", false),
            dir.path(),
            current_pid(),
        )
        .expect("orderly relaunch");
        assert!(!relaunch.is_rebuild());
        assert_eq!(relaunch.rebuilds_used(), 0);
    }

    #[test]
    fn unexpected_exit_allows_one_rebuild_shared_across_seats_then_trusted_recovery() {
        let dir = TempLedgerDir::new();
        // First launch; dropping the boundary without finish_orderly models a
        // fatal/crashed exit leaving the ledger in Running with a dead pid.
        let first =
            SessionBoundary::begin(context("login-b", "seat-1", false), dir.path(), DEAD_PID)
                .expect("first launch");
        drop(first);

        // The same login generation on another seat auto-rebuilds once.
        let rebuild =
            SessionBoundary::begin(context("login-b", "seat-2", true), dir.path(), DEAD_PID)
                .expect("single rebuild shared across seats");
        assert!(rebuild.is_rebuild());
        assert_eq!(rebuild.rebuilds_used(), 1);
        let ledger_path = rebuild.ledger_path().to_path_buf();
        drop(rebuild);

        // A second unexpected exit in the same login generation must not
        // auto-rebuild; it stays in trusted recovery without starting GTK.
        let error = SessionBoundary::begin(
            context("login-b", "seat-1", true),
            dir.path(),
            current_pid(),
        )
        .expect_err("budget exhausted");
        match error {
            LaunchStop::TrustedRecovery { login_ref, reason } => {
                assert_eq!(login_ref, "login-b");
                assert!(reason.contains("每登录代 1 次"), "{reason}");
            }
        }
        let persisted = read_ledger(&ledger_path).unwrap().expect("ledger kept");
        assert_eq!(persisted.rebuilds_used, 1);
        assert_eq!(persisted.pid, DEAD_PID);

        // A new login generation starts with a fresh budget.
        let new_login = SessionBoundary::begin(
            context("login-b2", "seat-1", true),
            dir.path(),
            current_pid(),
        )
        .expect("new login generation");
        assert!(!new_login.is_rebuild());
        assert_eq!(new_login.rebuilds_used(), 0);
    }

    #[test]
    fn rebuild_requires_reverified_authorization_before_starting_the_shell() {
        let dir = TempLedgerDir::new();
        let first =
            SessionBoundary::begin(context("login-c", "seat-1", false), dir.path(), DEAD_PID)
                .expect("first launch");
        drop(first);

        let error = SessionBoundary::begin(
            context("login-c", "seat-1", false),
            dir.path(),
            current_pid(),
        )
        .expect_err("unverified authorization");
        match error {
            LaunchStop::TrustedRecovery { reason, .. } => {
                assert!(reason.contains("授权无法重验"), "{reason}");
            }
        }
        // The refused launch did not consume the one rebuild or overwrite the
        // previous ledger process.
        let ledger_path = dir.path().join(ledger_filename("login-c"));
        let persisted = read_ledger(&ledger_path).unwrap().expect("ledger kept");
        assert_eq!(persisted.rebuilds_used, 0);
        assert_eq!(persisted.pid, DEAD_PID);

        // Once authorization is re-verified the rebuild proceeds.
        let rebuild = SessionBoundary::begin(
            context("login-c", "seat-1", true),
            dir.path(),
            current_pid(),
        )
        .expect("reverified rebuild");
        assert!(rebuild.is_rebuild());
        assert_eq!(rebuild.rebuilds_used(), 1);
    }

    #[test]
    fn live_shell_instance_blocks_second_launch_in_same_login_generation() {
        let dir = TempLedgerDir::new();
        let live = SessionBoundary::begin(
            context("login-d", "seat-1", false),
            dir.path(),
            current_pid(),
        )
        .expect("first live launch");
        let error = SessionBoundary::begin(context("login-d", "seat-2", true), dir.path(), 999_999)
            .expect_err("second live instance refused");
        match error {
            LaunchStop::TrustedRecovery { reason, .. } => {
                assert!(reason.contains("活动的 Shell 实例"), "{reason}");
            }
        }
        live.finish_orderly().expect("orderly exit");

        let ledger_path = dir.path().join(ledger_filename("login-d"));
        let persisted = read_ledger(&ledger_path).unwrap().expect("ledger");
        assert_eq!(persisted.phase, LaunchPhase::Orderly);

        // After an orderly exit the login can launch again without treating
        // the previous run as a fatal rebuild.
        let next = SessionBoundary::begin(
            context("login-d", "seat-1", false),
            dir.path(),
            current_pid(),
        )
        .expect("orderly relaunch");
        assert!(!next.is_rebuild());
    }

    #[test]
    fn fatal_exit_is_recorded_so_the_next_launch_consumes_the_rebuild() {
        let dir = TempLedgerDir::new();
        let first =
            SessionBoundary::begin(context("login-e", "seat-1", false), dir.path(), DEAD_PID)
                .expect("first launch");
        first.finish_fatal("GTK fatal").expect("fatal recorded");
        let persisted = read_ledger(&dir.path().join(ledger_filename("login-e")))
            .unwrap()
            .expect("ledger");
        assert_eq!(persisted.phase, LaunchPhase::Fatal);
        assert_eq!(persisted.last_failure, "GTK fatal");

        let rebuild = SessionBoundary::begin(
            context("login-e", "seat-1", true),
            dir.path(),
            current_pid(),
        )
        .expect("auto rebuild");
        assert!(rebuild.is_rebuild());
        assert_eq!(rebuild.rebuilds_used(), 1);
    }
}
