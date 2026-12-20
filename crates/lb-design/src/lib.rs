//! HALO design system: tokens, colour, motion, shape.
//! Std-only core. GPU rendering lives in `lb-gfx`.

pub mod color;
pub mod fonts;
pub mod palette;
pub mod spring;
pub mod squircle;
pub mod tokens;

pub use color::{contrast_ratio, ensure_contrast, Rgb};
pub use spring::{Animator, Spring};
pub use tokens::{Theme, Tokens};
