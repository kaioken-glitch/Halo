//! Audio logic for HALO: queue, listen timer, and the playback engine.

mod dsp;
pub mod generation;
pub mod listen;
pub mod output;
pub mod queue;

pub use generation::{Generation, Loads};
pub use listen::ListenTimer;
pub use dsp::EQ_BANDS;
pub use output::{output_devices, Player};
pub use queue::{Queue, Repeat};
