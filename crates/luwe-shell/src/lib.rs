//! `luwe-shell` desktop interface.
//!
//! The GTK front end owns no business state: every read model and user
//! intention passes through `luwe-shell-core`, and shared controls come from
//! `luwe-sdk-controls`.

pub mod capture;
pub mod config;
pub mod demo;
pub mod formal;
pub mod icons;
mod login_capture;
pub mod login_source;
pub mod login_transport;
pub mod panel_wayland;
pub mod theme;
pub mod ui;
pub mod wallpaper;

pub use luwe_shell_core::architecture::session_boundary::{
    TRUSTED_RECOVERY_EXIT_CODE, TRUSTED_RECOVERY_PREFIX,
};

/// Starts the Shell through the Session launch boundary (C-R7). Local runs
/// without `LUWE_SHELL_SESSION_LOGIN_REF` proceed to the GTK host unguarded.
pub fn run() -> Result<(), String> {
    use luwe_shell_core::architecture::session_boundary::{LaunchStop, SessionBoundary};

    match SessionBoundary::enter_from_env() {
        Ok(None) => ui::run(login_transport::process_startup_input()),
        Ok(Some(boundary)) => {
            let outcome = ui::run(login_transport::process_startup_input());
            match &outcome {
                Ok(()) => {
                    if let Err(error) = boundary.finish_orderly() {
                        eprintln!("luwe-shell: 记录正常退出失败：{error}");
                    }
                }
                Err(error) => {
                    if let Err(record_error) = boundary.finish_fatal(error) {
                        eprintln!("luwe-shell: 记录致命退出失败：{record_error}");
                    }
                }
            }
            outcome
        }
        Err(LaunchStop::TrustedRecovery { reason, .. }) => {
            Err(format!("{TRUSTED_RECOVERY_PREFIX} {reason}"))
        }
    }
}
