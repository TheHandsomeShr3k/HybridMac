//! mac (`WINMAC_FILE_CACHE_LEAN`, off unless set): files nobody reads twice do not stay in macOS's file cache.
//!
//! macOS sets a part of its memory aside for the pages of files. While they hold less than 10/27 of what is neither wired
//! nor the compressor's (`vm.vm_page_filecache_min`), it makes room with programs' pages alone: those go into the
//! compressor and, being in use, come out of it again. In a mission of 23 December 2026 (twelve minutes, up to 17 GiB of
//! footprint) files held 1.1 to 1.7 GiB, always as much as that share and never less, while 120 to 980 MiB of programs'
//! pages a second went round through the compressor, at some 0.6 of a core of kernel time.
//!
//! What lies there is of little use. The title reads 70 MB a second through the cache from files of many gigabytes: such a
//! page is looked at once and lies there until the ones after it push it out. Read past the cache (`reads`), they leave
//! nothing behind; that costs the kernel as much as a read that finds nothing there, 19 us each. Then nothing pushes out
//! what was read while the title started either, and it would stay for good: the pipeline archives (5 GB; Metal looks into
//! them as it makes a pipeline) and the pack of translated shaders. Their pages go every half minute, and with them what
//! somebody read of the title's files another way (`drop`): 14 us of kernel time a megabyte that goes, 0.06 ms a gigabyte
//! to look for it.
//!
//! `WINMAC_FILE_CACHE_LEAN=1` does both; `reads` and `drop` are one each, and `log` changes nothing and says how much of our
//! own files lies there (0.3 s of a core each time); a list takes what it names. No file changes and no read returns other
//! bytes: what is gone is read from the disk again where somebody wants it.

use std::sync::OnceLock;

/// What the switch asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Plan {
    /// The title's streamed files are read past the cache.
    reads: bool,
    /// The pages of our own files go, every [`ROUND`].
    drop: bool,
    /// They are counted, every [`ROUND`].
    log: bool,
}

/// The plan `value` names; `Err` is the word of it that means nothing.
fn parse(value: &str) -> Result<Plan, &str> {
    let mut plan = Plan::default();
    for word in value.split(',').map(str::trim) {
        match word {
            "" | "0" => {}
            "1" => (plan.reads, plan.drop) = (true, true),
            "reads" => plan.reads = true,
            "drop" => plan.drop = true,
            "log" => plan.log = true,
            other => return Err(other),
        }
    }
    Ok(plan)
}

fn plan() -> Plan {
    static PLAN: OnceLock<Plan> = OnceLock::new();
    *PLAN.get_or_init(|| {
        let value = std::env::var("WINMAC_FILE_CACHE_LEAN").unwrap_or_default();
        let plan = parse(&value).unwrap_or_else(|word| {
            tracing::warn!(word, "WINMAC_FILE_CACHE_LEAN: neither 1, reads, drop nor log; nothing is done");
            Plan::default()
        });
        if plan != Plan::default() {
            tracing::info!(target: "winmac_gpu::metal", reads = plan.reads, drop = plan.drop, log = plan.log, "WINMAC_FILE_CACHE_LEAN: files in macOS's cache");
        }
        plan
    })
}

#[cfg(windows)]
pub use windows::streamed;

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::io::AsRawHandle;
    use std::sync::{Once, OnceLock};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    use super::{Plan, plan};

    /// What the bridge does with a file's pages (`file_pages` in `metal-bridge.sh`): reads leave none from now on; those
    /// that are there go; they are counted; the file is one of those every round is for.
    pub(super) const PAST: u64 = 1;
    pub(super) const DROP: u64 = 2;
    pub(super) const COUNT: u64 = 4;
    pub(super) const KEEP: u64 = 8;

    /// How often our own files are looked at.
    const ROUND: Duration = Duration::from_secs(30);

    /// The title streams from `file` from now on: called before its first read. What an earlier run left of it goes too, as
    /// nothing would push it out.
    pub fn streamed(file: &File) {
        let plan = plan();
        if plan == Plan::default() {
            return;
        }
        static ROUNDS: Once = Once::new();
        ROUNDS.call_once(|| {
            if plan.drop || plan.log {
                let _ = std::thread::Builder::new().name("winmac file pages".into()).spawn(move || rounds(plan));
            }
        });
        let what = if plan.reads { PAST | DROP } else { 0 } | if plan.drop { DROP | KEEP } else { 0 };
        if what != 0 && pages(file, what).is_none() {
            tracing::warn!(?file, "WINMAC_FILE_CACHE_LEAN: this file stays in macOS's cache");
        }
    }

    /// Does `what` with the pages macOS keeps of `file`: the bytes that were there and those that are left, of this file with
    /// [`COUNT`], else of all files. `None` without the bridge, or where a step failed.
    pub(super) fn pages(file: &File, what: u64) -> Option<(u64, u64)> {
        crate::metal::made()?.file_pages(descriptor(file)?, what)
    }

    /// A macOS descriptor of the open file behind a Wine handle; whoever gets it closes it.
    fn descriptor(file: &File) -> Option<i32> {
        type HandleToFd = unsafe extern "C" fn(*mut c_void, u32, *mut i32, *mut u32) -> i32;
        static TO_FD: OnceLock<Option<HandleToFd>> = OnceLock::new();
        let to_fd = (*TO_FD.get_or_init(|| {
            // SAFETY: ntdll is always loaded, and the type is that of Wine's export (`wine/server.h`).
            unsafe {
                let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
                GetProcAddress(ntdll, c"wine_server_handle_to_fd".as_ptr().cast())
                    .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, HandleToFd>(f))
            }
        }))?;
        const FILE_READ_DATA: u32 = 1;
        let (mut fd, mut options) = (-1, 0);
        // SAFETY: a live handle, and two words of ours.
        let status = unsafe { to_fd(file.as_raw_handle(), FILE_READ_DATA, &mut fd, &mut options) };
        (status == 0 && fd >= 0).then_some(fd)
    }

    fn rounds(plan: Plan) {
        let what = if plan.drop { DROP } else { 0 } | if plan.log { COUNT } else { 0 };
        let mut packed = false;
        loop {
            std::thread::sleep(ROUND);
            if !packed && let Some(pack) = crate::pipeline::dxil_pack::file() {
                packed = pages(pack, KEEP).is_some();
            }
            let began = Instant::now();
            let Some((files, there, left)) = crate::metal::made().and_then(|m| m.kept_files(what)) else { continue };
            let us = began.elapsed().as_micros() as u64;
            let (there, left) = (there >> 20, left >> 20);
            if plan.log {
                tracing::info!(target: "winmac_gpu::metal", files, there_mib = there, left_mib = left, us, "file pages: the archives' and the pack's in macOS's cache");
            } else {
                tracing::info!(target: "winmac_gpu::metal", files, there_mib = there, left_mib = left, us, "file pages: macOS's cache before ours went and after");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_off_unset_and_takes_a_list() {
        let plan = |reads, drop, log| Ok(Plan { reads, drop, log });
        assert_eq!(parse(""), plan(false, false, false));
        assert_eq!(parse("0"), plan(false, false, false));
        assert_eq!(parse("1"), plan(true, true, false));
        assert_eq!(parse("log"), plan(false, false, true));
        assert_eq!(parse(" reads , log"), plan(true, false, true));
        assert_eq!(parse("drop"), plan(false, true, false));
        assert_eq!(parse("1,log"), plan(true, true, true));
        assert_eq!(parse("reads,all"), Err("all"));
    }

    /// The macOS side under Wine: a file read as ever lies in the cache, goes from it when told, and leaves nothing there
    /// once it is read past it, whatever the place, the length and the target of a read; its bytes stay the same.
    #[cfg(windows)]
    #[test]
    fn a_streamed_file_leaves_nothing_in_the_cache() {
        use std::fs::File;
        use std::os::windows::fs::FileExt;

        use super::windows::{COUNT, DROP, KEEP, PAST, pages};
        let Some(metal) = crate::metal::metal() else {
            println!("SKIPPED a_streamed_file_leaves_nothing_in_the_cache: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        const LEN: usize = 24 << 20;
        let path = std::env::temp_dir().join(format!("winmac-file-pages-{}.bin", std::process::id()));
        let mut word = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            word ^= word << 13;
            word ^= word >> 7;
            word ^= word << 17;
            word
        };
        let bytes: Vec<u8> = (0..LEN / 8).flat_map(|_| next().to_le_bytes()).collect();
        std::fs::write(&path, &bytes).unwrap();
        let file = File::open(&path).unwrap();
        // Written back first, so that nothing keeps a page.
        File::options().write(true).open(&path).unwrap().sync_all().unwrap();
        let mut read = |file: &File| {
            for _ in 0..300 {
                let (at, len, skew) = (next() as usize % (LEN - 200_000), 1 + next() as usize % 200_000, next() as usize % 64);
                let mut into = vec![0u8; len + skew];
                let mut done = 0;
                while done < len {
                    done += file.seek_read(&mut into[skew + done..], (at + done) as u64).unwrap();
                }
                assert_eq!(into[skew..], bytes[at..at + len], "{len} bytes at {at}");
            }
        };
        let there = |file: &File| pages(file, COUNT).expect("the count").0 >> 20;
        read(&file);
        assert!(there(&file) >= 12, "read as ever, a file lies in the cache: {} MiB", there(&file));
        let (before, after) = pages(&file, DROP | COUNT).expect("the drop");
        assert!(before >> 20 >= 12 && after == 0, "{before} bytes were there and {after} are left");
        assert!(pages(&file, PAST | DROP | KEEP).is_some());
        read(&file);
        assert!(there(&file) <= 1, "read past it, {} MiB of the file stay in the cache", there(&file));
        // Opened another way it lies there again, until the next round; told of twice, it is one file.
        let other = File::open(&path).unwrap();
        read(&other);
        assert!(there(&file) >= 12);
        let kept = || metal.kept_files(DROP).expect("the round").0;
        let files = kept();
        assert!(files >= 1);
        assert_eq!(there(&other), 0, "the round left pages of a file it was told of");
        assert!(pages(&other, KEEP).is_some());
        assert_eq!(kept(), files);
        read(&other);
        drop(other);
        drop(file);
        std::fs::remove_file(&path).unwrap();
    }
}
