//! Headless models, state transitions and authority intents for `luwe-shell`.
//!
//! The GTK front end holds no business state of its own: it reads models from
//! this crate, renders them and forwards user intents back here. Authority
//! facts (windows, focus, devices, capture) are never written by the shell; the
//! records in this crate only track the shell's own pending wishes until a new
//! authoritative readback confirms them.

pub mod architecture;
pub mod calculator;
pub mod contrast;
pub mod desktop;
pub mod format;
pub mod ids;
pub mod intent;
pub mod launcher;
pub mod model;
pub mod notifications;
pub mod panel;
pub mod quick;
pub mod schedule;
pub mod shell;
pub mod window_switch;
