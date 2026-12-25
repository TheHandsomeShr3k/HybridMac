//! Implementations, one module per area of the console API.
//!
//! Adding an API: write an `extern "system"` function named exactly like
//! the import, then list it with `hle_export!` in the module's `module()`.
//! Run `winmac census` over your titles to see what is still missing.
//!
//! Planned areas (driven by census results, not by completeness):
//! `thread` (TLS callbacks for title threads), `xaudio2`.

#[cfg(windows)]
pub mod apu;
pub mod audio;
#[cfg(all(test, windows))]
mod audio_beat;
pub(crate) mod audio_watch;
pub mod d3d12x;
pub mod display;
pub mod dsp;
#[cfg(windows)]
pub mod dstorage;
#[cfg(windows)]
pub mod fidelityfx;
#[cfg(windows)]
pub mod files;
pub mod gameinput;
pub mod kernel;
#[cfg(windows)]
pub mod lifecycle;
#[cfg(windows)]
pub mod media;
#[cfg(windows)]
pub mod net;
#[cfg(windows)]
pub mod frame_waits;
#[cfg(windows)]
pub mod job_waits;
#[cfg(windows)]
pub mod own_events;
#[cfg(windows)]
pub mod clock_direct;
pub mod clock_start;
#[cfg(windows)]
pub mod fmodf_direct;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod crt_direct;
pub mod sleep_direct;
pub mod read_stats;
pub mod rpcrt4;
pub mod speech;
pub mod storage;
pub mod xasync;
pub mod xg;
pub mod xgame;
pub mod xgameruntime;
pub mod xgamesave;
pub mod xgameui;
#[cfg(windows)]
pub mod xmem;
pub mod xnetworking;
pub mod xpackage;
pub mod xstore;
pub mod xsystem;
pub mod xuser;

use std::sync::{Mutex, MutexGuard};

use crate::HleModule;

/// Locks `mutex`, taking the data even if a thread panicked holding it.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn all() -> Vec<HleModule> {
    let mut all = vec![
        kernel::module(),
        xgameruntime::module(),
        gameinput::module(),
        d3d12x::module(),
        audio::module(),
        dsp::module(),
        xg::module(),
    ];
    #[cfg(windows)]
    all.push(apu::module());
    #[cfg(windows)]
    all.push(audio::silent::module());
    #[cfg(windows)]
    all.push(media::module());
    #[cfg(windows)]
    all.push(dstorage::module());
    #[cfg(windows)]
    all.push(files::module());
    #[cfg(windows)]
    all.push(lifecycle::module());
    #[cfg(windows)]
    all.push(net::module());
    all.push(rpcrt4::module());
    #[cfg(windows)]
    all.push(xmem::module());
    #[cfg(windows)]
    all.push(xmem::virtual_free_module());
    #[cfg(windows)]
    all.push(xsystem::module());
    #[cfg(windows)]
    if fidelityfx::serving() {
        all.push(fidelityfx::module());
    }
    // macOS port, diagnostics: the title's waits counted by place (off unless asked for).
    #[cfg(windows)]
    if frame_waits::any_on() {
        all.push(frame_waits::module());
        if !frame_waits::hooks_sleep() && (sleep_direct::on() || audio_watch::on()) {
            all.push(sleep_direct::module());
        }
    } else if sleep_direct::on() || audio_watch::on() {
        // macOS port: the title's Sleep without Wine's yield (frame_waits passes its own through).
        all.push(sleep_direct::module());
    }
    // macOS port: the title's QueryPerformanceCounter without Wine (off unless asked for).
    #[cfg(windows)]
    if clock_direct::on() {
        all.push(clock_direct::module());
    }
    // macOS port: the title's fmodf by one division (off unless asked for).
    #[cfg(windows)]
    if fmodf_direct::on() {
        all.push(fmodf_direct::module());
    }
    // macOS port: the title's exp2f, expf, sinf, cosf and atan2f without Wine (off unless asked for).
    #[cfg(all(windows, target_arch = "x86_64"))]
    if crt_direct::on() {
        all.push(crt_direct::module());
    }
    // mac: the title's events kept in the process (off unless asked for), but not while the diagnostics have the waits.
    // Before `job_waits`, which has some of the same waits: this one meets the job threads for it.
    #[cfg(windows)]
    if own_events::on() && !frame_waits::any_on() {
        all.push(own_events::module());
    }
    // mac: the title's job threads at a priority of the switch's
    // (`WINMAC_THREAD_CLASS` with `job=`), but not while the diagnostics have the waits.
    #[cfg(windows)]
    if job_waits::on() && !frame_waits::any_on() {
        all.push(job_waits::module());
    }
    // mac: the title's calendar from a given start (off unless asked for).
    // After `own_events`, which has one of the same functions: that one asks here for the due time.
    #[cfg(windows)]
    if clock_start::on() {
        all.push(clock_start::module());
    }
    all
}
