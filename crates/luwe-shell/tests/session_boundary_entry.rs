use std::process::Command;

use luwe_shell::{TRUSTED_RECOVERY_EXIT_CODE, TRUSTED_RECOVERY_PREFIX};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_luwe-shell")
}

#[test]
fn session_entry_without_runtime_context_stops_in_trusted_recovery_before_gtk() {
    let output = Command::new(binary())
        .env("LUWE_SHELL_SESSION_LOGIN_REF", "login-entry-boundary")
        .env_remove("LUWE_SHELL_SESSION_LEDGER_DIR")
        .env_remove("LUWE_SHELL_SESSION_AUTH_REVERIFIED")
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run luwe-shell");

    assert_eq!(output.status.code(), Some(TRUSTED_RECOVERY_EXIT_CODE));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(TRUSTED_RECOVERY_PREFIX),
        "stderr must identify trusted recovery: {stderr}"
    );
    assert!(stderr.contains("XDG_RUNTIME_DIR"), "{stderr}");
    assert!(
        !stderr.contains("GTK 4 初始化失败"),
        "the guard must stop before GTK initialization: {stderr}"
    );
}

#[test]
fn non_session_cli_entry_still_runs_without_the_launch_guard() {
    let output = Command::new(binary())
        .arg("--list-scenarios")
        .env_remove("LUWE_SHELL_SESSION_LOGIN_REF")
        .output()
        .expect("run luwe-shell --list-scenarios");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).lines().count(), 44);
}
