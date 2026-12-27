//! Widgets of our own. The ones that follow the song read the playback clock
//! when they draw and ask only for the redraws they need.

pub mod bars;
pub mod drift;
pub mod grip;
pub mod lyrics;
pub mod one_line;
pub mod panes;
pub mod placed;
pub mod record;
pub mod seek_bar;
pub mod video;

pub use bars::Bars;
pub use grip::{Grip, Mark};
pub use one_line::one_line;
pub use panes::Panes;
pub use seek_bar::SeekBar;
