//! mac, only in the instrumented build (`RUSTFLAGS="--cfg winmac_pgo -Cprofile-generate"`): writes the profile counters
//! while the title runs, for a profile-guided build.
//!
//! The runtime's own writer runs at `exit`, which a run that is killed never reaches. So a thread writes the counters
//! every `WINMAC_PGO_EVERY` seconds (15) into a file of their own under `WINMAC_PGO_DIR` (else the folder `pgo` beside
//! the program) and starts them over: a file a window of time, so that the start-up can be told from the play, and only
//! the window a kill falls into is lost. A file gets its name `<process>-<window>-<second it ends>.profraw` once it is
//! whole.

use std::ffi::{CString, c_char, c_int};
use std::path::PathBuf;
use std::time::{Duration, Instant};

// Of the compiler's profile runtime (compiler-rt `InstrProfilingFile.c`, `InstrProfiling.c`), linked by
// `-Cprofile-generate`.
unsafe extern "C" {
    fn __llvm_profile_set_filename(name: *const c_char);
    fn __llvm_profile_write_file() -> c_int;
    fn __llvm_profile_reset_counters();
}

/// Where the files go: `WINMAC_PGO_DIR` (a path of the Unix side is taken as one on Wine's drive `Z:`), else beside the
/// program.
fn folder() -> Option<PathBuf> {
    match std::env::var("WINMAC_PGO_DIR") {
        Ok(dir) if dir.starts_with('/') && cfg!(windows) => Some(PathBuf::from(format!("Z:{}", dir.replace('/', "\\")))),
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => Some(std::env::current_exe().ok()?.parent()?.join("pgo")),
    }
}

/// Starts the thread that writes the counters.
pub fn start() {
    let every = std::env::var("WINMAC_PGO_EVERY").ok().and_then(|v| v.trim().parse::<f64>().ok()).filter(|s| (0.2..=600.0).contains(s)).unwrap_or(15.0);
    let Some(dir) = folder() else {
        println!("profile        NOT written: no folder");
        return;
    };
    if let Err(why) = std::fs::create_dir_all(&dir) {
        println!("profile        NOT written: {}: {why}", dir.display());
        return;
    }
    println!("profile        counters written every {every} s into {}", dir.display());
    let begin = Instant::now();
    let write = move || {
        for window in 0u32.. {
            std::thread::sleep(Duration::from_secs_f64(every));
            let second = begin.elapsed().as_secs();
            let (part, whole) = (dir.join("part"), dir.join(format!("{}-{window:03}-{second:04}.profraw", std::process::id())));
            let _ = std::fs::remove_file(&part);
            let Some(name) = part.to_str().and_then(|p| CString::new(p).ok()) else { return };
            let started = Instant::now();
            // SAFETY: the runtime copies the name; it reads the counters and starts them over while other threads count
            // on, which loses single counts at most.
            let code = unsafe {
                __llvm_profile_set_filename(name.as_ptr());
                let code = __llvm_profile_write_file();
                __llvm_profile_reset_counters();
                code
            };
            let took = started.elapsed().as_millis();
            let done = code == 0 && std::fs::rename(&part, &whole).is_ok();
            let bytes = std::fs::metadata(&whole).map_or(0, |m| m.len());
            println!(
                "profile        window {window}, second {second}: {} ({} KiB, {took} ms)",
                if done { "written" } else { "FAILED" },
                bytes >> 10
            );
        }
    };
    if let Err(why) = std::thread::Builder::new().name("winmac pgo".to_owned()).spawn(write) {
        println!("profile        NOT written: {why}");
    }
}
