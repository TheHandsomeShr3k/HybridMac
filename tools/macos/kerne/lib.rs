//! `winmac_kerne.so`, the native side of `WINMAC_KERNE`
//! (crates/winmac-hle/src/kerne): Opus, XMA and BCPack as ARM64 code behind
//! Wine's unix calls. Built by tools/macos/kerne.sh with rustc alone.
//!
//! It is made of the same files as the Windows side, taken in here by their
//! paths, and not a crate of the workspace: that would change `Cargo.lock`,
//! which is part of the key of every translated shader on disk
//! (`winmac-shader/build.rs`).

/// The name the shared files know `winmac_formats` by.
extern crate self as winmac_formats;
/// And `tracing`, of which they take two macros: here a line on stderr.
extern crate self as tracing;

#[macro_export]
macro_rules! info {
    ($($t:tt)*) => { eprintln!($($t)*) };
}
#[macro_export]
macro_rules! warn {
    ($($t:tt)*) => { eprintln!($($t)*) };
}

#[path = "../../../crates/winmac-hle/src/kerne/mod.rs"]
pub mod kerne;
#[path = "../../../crates/winmac-hle/src/opus/mod.rs"]
pub mod opus;

#[path = "../../../crates/winmac-formats/src"]
mod formats {
    pub mod bcpack;
    pub mod xma;
}
pub use formats::{bcpack, xma};
