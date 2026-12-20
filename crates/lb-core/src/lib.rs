//! Models and navigation state. No UI, audio or network.

pub mod nav;
pub mod route;
pub mod shelf;
pub mod song;

pub use song::Song;

/// Placeholder product name. Change here only.
pub const APP_NAME: &str = "HALO";
