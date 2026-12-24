//! mac: faults the title's own x86-64 code catches (`__try`, `__except`, `__finally`), with the program's handlers installed.
//!
//! `title_seh/title.c` stands for the title; it is x86-64 code whatever this program is built for, and is named by
//! `WINMAC_SEH_TITLE` (without the variable nothing is tested).
//! The loader maps it as it maps a title. Each case runs on a thread of its own: where the ARM64 Wine unwinds to an `__except`
//! wrongly (`src/raise_again.rs`), that thread never comes back.
//!
//! `WINMAC_SEH_ONLY=3,17` runs some cases, `WINMAC_SEH_TIMES` says how often each fault is made, and with
//! `WINMAC_SEH_SHOW=1` the cases only tell what they do (to see what a Wine does without `raise_again`).
#![cfg(all(windows, any(target_arch = "x86_64", target_arch = "arm64ec")))]

use std::ffi::CString;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use winmac_loader::{ImportResolver, Provenance, Resolution, UnimplementedPolicy, prepare};
use winmac_pe::ImportSymbol;
use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
use windows_sys::Win32::System::Threading::{CreateThread, TerminateThread, WaitForSingleObject};

/// The host's DLLs, for every import.
struct Host;
impl ImportResolver for Host {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        let ImportSymbol::Name { name, .. } = symbol else { return Resolution::Missing };
        let (dll, name) = (CString::new(dll).unwrap(), CString::new(name.as_str()).unwrap());
        // SAFETY: NUL-terminated names of system DLLs.
        let found = unsafe {
            let module = LoadLibraryA(dll.as_ptr().cast());
            (!module.is_null()).then(|| GetProcAddress(module, name.as_ptr().cast())).flatten()
        };
        found.map_or(Resolution::Missing, |f| Resolution::Found { address: f as *const () as usize, provenance: Provenance::Host })
    }
}

/// The loaded title's functions.
#[derive(Clone, Copy)]
struct Title {
    cases: extern "system" fn() -> i32,
    run: extern "system" fn(i32, i32, *mut u8, i32) -> i32,
    crash: extern "system" fn(),
}

fn title() -> Option<Title> {
    let file = std::env::var_os("WINMAC_SEH_TITLE")?;
    let prepared = prepare(&std::fs::read(file).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let image = winmac_loader::load(&prepared, dir.path()).unwrap();
    let bound = image.bind_imports(&Host, UnimplementedPolicy::ReturnZero).unwrap();
    assert!(bound.missing.is_empty());
    let at = |name: &str| image.export(name).unwrap();
    // SAFETY: the functions of `title.c`, whose imports are bound; the image stays loaded.
    unsafe {
        let ready: extern "system" fn() -> i32 = std::mem::transmute(at("bereit"));
        assert_ne!(ready(), 0);
        let ours: extern "system" fn(usize) = std::mem::transmute(at("ours"));
        ours(writes as *const () as usize);
        let title = Title { cases: std::mem::transmute(at("faelle")), run: std::mem::transmute(at("pruefe")), crash: std::mem::transmute(at("absturz")) };
        std::mem::forget((image, dir));
        Some(title)
    }
}

/// A function of ours the title calls with an address nothing is at.
unsafe extern "system" fn writes(to: *mut i32) {
    // SAFETY: none; the title catches what comes of it.
    unsafe { to.write_volatile(std::hint::black_box(1)) };
}

#[repr(C)]
struct Job {
    title: Title,
    case: i32,
    times: i32,
    wrong: i32,
    text: [u8; 512],
}

unsafe extern "system" fn work(job: *mut core::ffi::c_void) -> u32 {
    // SAFETY: the job is the starting thread's, which waits, or leaks it.
    let job = unsafe { &mut *job.cast::<Job>() };
    job.wrong = (job.title.run)(job.case, job.times, job.text.as_mut_ptr(), job.text.len() as i32);
    0
}

#[test]
fn a_title_catches_its_own_faults() {
    let Some(title) = title() else {
        println!("no WINMAC_SEH_TITLE");
        return;
    };
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<i32>().ok());
    let only: Vec<i32> = std::env::var("WINMAC_SEH_ONLY").map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect()).unwrap_or_default();
    winmac_loader::report_crashes();
    let (mut wrong, mut hung) = (0, 0);
    let start = Instant::now();
    for case in (1..=(title.cases)()).filter(|n| only.is_empty() || only.contains(n)) {
        let job = Box::into_raw(Box::new(Job { title, case, times: number("WINMAC_SEH_TIMES").unwrap_or(5), wrong: -1, text: [0; 512] }));
        // SAFETY: a thread with a job of its own; it is ended by force only where it would never end.
        let came_back = unsafe {
            let thread = CreateThread(std::ptr::null(), 1 << 20, Some(work), job.cast(), 0, std::ptr::null_mut());
            assert!(!thread.is_null());
            let back = WaitForSingleObject(thread, number("WINMAC_SEH_WAIT").unwrap_or(10_000) as u32) == WAIT_OBJECT_0;
            if !back {
                TerminateThread(thread, 1);
            }
            CloseHandle(thread);
            back
        };
        // SAFETY: the thread has ended.
        let job = unsafe { &*job };
        let text = job.text.split(|&b| b == 0).next().unwrap();
        let text = String::from_utf8_lossy(text);
        println!("SEH {case:>2} {} {text}{}", if !came_back { "HAENGT" } else if job.wrong == 0 { "gut   " } else { "FALSCH" }, if came_back { "" } else { " (Faden beendet)" });
        hung += i32::from(!came_back);
        wrong += i32::from(!came_back || job.wrong != 0);
    }
    println!("SEH ende: falsch {wrong}, davon haengend {hung}, {} ms", start.elapsed().as_millis());
    assert!(wrong == 0 || std::env::var_os("WINMAC_SEH_SHOW").is_some());
}

/// A fault nobody catches ends the program, and is reported once as it happens and once in the crash log.
#[test]
fn a_fault_nobody_catches_ends_the_program() {
    const LOG: &str = "WINMAC_SEH_LOG";
    if let Some(log) = std::env::var_os(LOG) {
        let title = title().unwrap();
        winmac_loader::log_crashes_to(PathBuf::from(log));
        winmac_loader::report_crashes();
        (title.crash)();
        unreachable!();
    }
    if std::env::var_os("WINMAC_SEH_TITLE").is_none() {
        println!("no WINMAC_SEH_TITLE");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("crashes.log");
    let out = dir.path().join("stderr.txt");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_fault_nobody_catches_ends_the_program", "--nocapture"])
        .env(LOG, &log)
        .stderr(std::fs::File::create(&out).unwrap())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if start.elapsed() > Duration::from_secs(20) {
            child.kill().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    println!("SEH absturz: {status:?} nach {} ms", start.elapsed().as_millis());
    let said = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    assert!(status.is_some_and(|s| !s.success()), "the program goes on after a fault nobody caught\n{said}");
    assert_eq!(said.matches("first-chance exception 0xc0000005").count(), 1, "{said}");
    assert_eq!(said.matches("unhandled exception 0xc0000005").count(), 1, "{said}");
    let report = std::fs::read_to_string(&log).unwrap();
    assert_eq!(report.matches("unhandled exception 0xc0000005").count(), 1, "{report}");
}
