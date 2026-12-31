//! VFX Conform Manager core: no window, no host application. Reads edits, checks them, links
//! footage and writes what After Effects and the conform package need.
pub mod ae;
pub mod ae_color;
mod aep;
pub mod color;
pub mod compare;
pub mod export;
pub mod format;
pub mod develop;
pub mod exr;
pub mod job;
pub mod link;
pub mod media;
pub mod model;
pub mod preflight;
pub mod prep;
mod prproj;
pub mod read;
pub mod refcheck;
pub mod resolve;
pub mod render;
mod retime;
pub mod screen;
pub mod swap;
pub mod write;

pub use craft_timeline::{FrameRate, Tick};
pub use model::*;
pub use preflight::App;
pub use read::{ReadOptions, read_edit};

pub type Result<T> = std::result::Result<T, String>;
