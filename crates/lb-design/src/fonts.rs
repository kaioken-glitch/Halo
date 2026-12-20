//! Embedded fonts (SIL OFL), matching the Liquid Bars web app.
//! Static instances; iced selects by family + weight.
//!   Syne    -> display: page titles, wordmark, card names (700/800)
//!   DM Sans -> body, controls, small text (400/500/600)

/// Body family.
pub const FAMILY: &str = "Inter";
/// Display family.
pub const DISPLAY_FAMILY: &str = "Syne";

pub const DM_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/DMSans-Regular.ttf");
pub const DM_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/DMSans-Medium.ttf");
pub const DM_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/DMSans-SemiBold.ttf");
pub const SYNE_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Syne-Bold.ttf");
pub const SYNE_EXTRABOLD: &[u8] = include_bytes!("../../../assets/fonts/Syne-ExtraBold.ttf");

pub const INTER_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
pub const INTER_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Inter-Medium.ttf");
pub const INTER_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf");
pub const INTER_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-Bold.ttf");
pub const INTER_DISPLAY_SEMIBOLD: &[u8] =
    include_bytes!("../../../assets/fonts/InterDisplay-SemiBold.ttf");
pub const INTER_DISPLAY_BOLD: &[u8] = include_bytes!("../../../assets/fonts/InterDisplay-Bold.ttf");
