//! `WINMAC_SLOT_DIRECT`, `WINMAC_KEY_FOLD` and `WINMAC_SHAPE_HINTS` checked and timed outside the title: see
//! `src/descriptor/slotprobe.rs`.

#[cfg(windows)]
#[global_allocator]
static ALLOC: winmac_gpu::heapprof::HeapProfile = winmac_gpu::heapprof::HeapProfile;

fn main() {
    #[cfg(windows)]
    {
        if std::env::var_os("SLOTPROBE_LOG").is_some() {
            tracing_subscriber::fmt().with_ansi(false).init();
        }
        // The settings of a run of the title, `NAME=value` a line (values may hold spaces).
        if let Some(path) = std::env::var_os("SLOTPROBE_ENV").or_else(|| std::env::var_os("WINMAC_SLOTPROBE_ENV")) {
            for line in std::fs::read_to_string(path).expect("the settings").lines() {
                if let Some((name, value)) = line.split_once('=') {
                    // SAFETY: before any other thread.
                    unsafe { std::env::set_var(name, value) };
                }
            }
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        let code = match winmac_gpu::slotprobe(&args) {
            Ok(()) => 0,
            Err(why) => {
                println!("FEHLER: {why}");
                1
            }
        };
        // `ExitProcess` runs no `atexit` writer of the instrumented build's counters.
        #[cfg(winmac_pgo)]
        {
            unsafe extern "C" {
                fn __llvm_profile_write_file() -> i32;
            }
            // SAFETY: the profile runtime's own writer; the run is over.
            println!("Profil geschrieben: {}", unsafe { __llvm_profile_write_file() });
        }
        std::process::exit(code);
    }
}
