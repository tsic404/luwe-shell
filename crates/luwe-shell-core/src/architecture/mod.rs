//! Shell 2.0 architecture: versioned layout configuration, stable object
//! composition, Host API capabilities, multi-output bindings, sizing and
//! supervision.
//!
//! The GTK layer renders the read models produced here; authority facts still
//! come from the compositor and services.

pub mod assembly;
pub mod capabilities;
pub mod config;
pub mod geometry;
pub mod host;
pub mod login_input;
pub mod objects;
pub mod registry;
pub mod runtime;
pub mod session_boundary;
pub mod supervision;
