//! `luwe-shell` desktop interface.
//!
//! The GTK front end owns no business state: every read model and user
//! intention passes through `luwe-shell-core`, and shared controls come from
//! `luwe-sdk-controls`.

pub mod config;
pub mod demo;
pub mod icons;
pub mod theme;
pub mod ui;
pub mod wallpaper;

pub use ui::run;
