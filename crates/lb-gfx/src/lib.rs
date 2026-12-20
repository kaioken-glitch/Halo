//! GPU passes for HALO. Phase 0: instanced squircle surfaces + glass.

pub mod glass;
pub mod surface;

pub use glass::Glass;
pub use surface::{Layer, Squircle};
