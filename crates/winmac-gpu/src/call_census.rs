//! macOS port, diagnostics (`WINMAC_CALL_CENSUS=1`; off unless set): how often the title calls the layer, by function.
//!
//! The title reaches the layer in two ways: through its imports (Windows and the console's libraries) and through the
//! function tables of the graphics objects it is handed. With the switch, each of these functions gets a stub of ours in
//! front that adds one to a counter of its own and jumps on:
//!
//! ```text
//! lock inc qword ptr [rip + counter]   ; F0 48 FF 05 rel32
//! jmp  qword ptr [rip + function]      ; FF 25 rel32
//! ```
//!
//! Registers, stack and return address stay as the title left them (only the flags change, which no call carries), so the
//! function behaves as before. Every ten seconds the calls since the last report are logged with the frames shown in that
//! time, most called first. Only the layer's side is looked at: which function was called, and how often. With the switch
//! off nothing here runs and no address changes.
//!
//! `WINMAC_CALL_CENSUS=2` looks besides at what a few small functions are called with: the lengths of copies and fills,
//! the kinds of numbers ([`values`]).
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

mod values;

/// The switch.
pub const SWITCH: &str = "WINMAC_CALL_CENSUS";

/// 0: nothing is counted, 1: the calls, 2: what they carry too.
fn depth() -> u8 {
    static DEPTH: OnceLock<u8> = OnceLock::new();
    *DEPTH.get_or_init(|| depth_of(std::env::var(SWITCH).ok().as_deref()))
}

fn depth_of(value: Option<&str>) -> u8 {
    match value {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    }
}

/// Whether calls are counted.
pub fn on() -> bool {
    depth() != 0
}

const STUB: usize = 16;
/// Counter and target of a stub, in a cache line pair of their own: threads counting different functions do not disturb
/// each other.
const CELL: usize = 128;
/// Stubs a batch has room for.
const STUBS: usize = 1024;
/// The cells start here: well away from the code, so a write to a counter never touches a page with code on it.
const CELLS_AT: usize = 64 * 1024;

/// One counted function.
struct Site {
    group: String,
    name: String,
    count: &'static AtomicU64,
    last: u64,
}

static SITES: Mutex<Vec<Site>> = Mutex::new(Vec::new());

/// The stub for a cell: `at` its own address, `cell` its counter's, with the target eight bytes on.
fn stub(at: usize, cell: usize) -> Option<[u8; STUB]> {
    let rel = |to: usize, from: usize| i32::try_from(to as i64 - from as i64).ok().map(i32::to_le_bytes);
    let mut code = [0xCC_u8; STUB];
    code[..4].copy_from_slice(&[0xF0, 0x48, 0xFF, 0x05]);
    code[4..8].copy_from_slice(&rel(cell, at + 8)?);
    code[8..10].copy_from_slice(&[0xFF, 0x25]);
    code[10..14].copy_from_slice(&rel(cell + 8, at + 14)?);
    Some(code)
}

/// Stubs made together: writable until [`Batch::done`], then only runnable. Never freed, the title keeps the addresses.
#[cfg(windows)]
pub struct Batch {
    base: usize,
    used: usize,
}

#[cfg(windows)]
impl Batch {
    /// Room for [`STUBS`] stubs; `None` where the memory is not to be had.
    pub fn new() -> Option<Batch> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: a fresh allocation, zeroed by the system.
        let base = unsafe { VirtualAlloc(std::ptr::null(), CELLS_AT + STUBS * CELL, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
        (base != 0).then_some(Batch { base, used: 0 })
    }

    /// A stub in front of `function` that counts under `group` and `name`. `function` itself comes back where it is no
    /// code (an imported variable) or the batch is full.
    pub fn counted(&mut self, group: &str, name: &str, function: usize) -> usize {
        // A function the arguments are looked at for is code by its name: Wine does not know every page we run on.
        let stand_in = if depth() == 2 { values::stand_in(name, function) } else { function };
        if self.used == STUBS || stand_in == function && !is_code(function) {
            return function;
        }
        let function = stand_in;
        let (at, cell) = (self.base + self.used * STUB, self.base + CELLS_AT + self.used * CELL);
        let Some(code) = stub(at, cell) else { return function };
        // SAFETY: inside this batch's allocation, still writable, aligned to 128; nobody has the address yet.
        let count = unsafe {
            (cell as *mut u64).add(1).write(function as u64);
            std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, STUB);
            &*(cell as *const AtomicU64)
        };
        self.used += 1;
        SITES.lock().unwrap_or_else(|e| e.into_inner()).push(Site { group: group.to_owned(), name: name.to_owned(), count, last: 0 });
        at
    }

    /// Makes the stubs runnable. Before the title may call them.
    pub fn done(self) {
        use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
        use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, VirtualProtect};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let (mut old, len) = (0, STUBS * STUB);
        // SAFETY: this batch's own code pages.
        unsafe {
            assert!(VirtualProtect(self.base as _, len, PAGE_EXECUTE_READ, &mut old) != 0, "{SWITCH}: the stubs cannot be made runnable");
            FlushInstructionCache(GetCurrentProcess(), self.base as _, len);
        }
    }
}

/// Whether `at` lies in memory that may be run.
#[cfg(windows)]
fn is_code(at: usize) -> bool {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    const EXECUTE: u32 = 0xF0;
    // SAFETY: an out structure of the size given.
    unsafe {
        let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        at != 0 && VirtualQuery(at as _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) != 0 && m.Protect & EXECUTE != 0
    }
}

/// Puts a stub in every slot of the function tables of our graphics objects, named by its offset (the source's tables
/// give the method). Before the title has its first object.
#[cfg(windows)]
pub fn count_tables() {
    let tables = crate::object::tables();
    let mut batch: Option<Batch> = None;
    for &(group, table) in &tables {
        if batch.as_ref().is_none_or(|b| b.used + table.len() > STUBS) {
            if let Some(full) = batch.take() {
                full.done();
            }
            batch = Batch::new();
        }
        let Some(b) = &mut batch else { return };
        let counted: Vec<usize> = table.iter().enumerate().map(|(i, &f)| b.counted(group, &format!("{:#x}", i * 8), f as usize)).collect();
        write_table(table, &counted);
    }
    if let Some(b) = batch {
        b.done();
    }
}

/// Writes `new` over a table that lies in our image's read-only data.
#[cfg(windows)]
fn write_table(table: &'static [*const ()], new: &[usize]) {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let (at, len) = (table.as_ptr() as usize, size_of_val(table));
    let mut old = 0;
    // SAFETY: a table of our own image, all of it; no title thread runs yet, and nothing of ours calls through it.
    unsafe {
        if VirtualProtect(at as _, len, PAGE_READWRITE, &mut old) == 0 {
            return;
        }
        for (i, &f) in new.iter().enumerate() {
            (at as *mut usize).add(i).write_volatile(f);
        }
        let mut ignored = 0;
        VirtualProtect(at as _, len, old, &mut ignored);
    }
}

/// Starts the report, for the life of the process.
pub fn start() {
    let _ = std::thread::Builder::new().name("winmac call census".into()).spawn(|| {
        let (mut then, mut frames) = (std::time::Instant::now(), crate::queue::presented());
        loop {
            std::thread::sleep(std::time::Duration::from_secs(10));
            let (now, shown) = (std::time::Instant::now(), crate::queue::presented());
            report(now.duration_since(then).as_secs_f64(), shown - frames);
            (then, frames) = (now, shown);
        }
    });
}

fn report(seconds: f64, frames: u64) {
    let mut called: Vec<(u64, String)> = Vec::new();
    for s in SITES.lock().unwrap_or_else(|e| e.into_inner()).iter_mut() {
        let count = s.count.load(Relaxed);
        if count != s.last {
            called.push((count - s.last, format!("{} {}", s.group, s.name)));
            s.last = count;
        }
    }
    called.sort_unstable_by(|a, b| b.cmp(a));
    let all: u64 = called.iter().map(|c| c.0).sum();
    tracing::info!("call census: {seconds:.2} s, {frames} frames, {} functions, {all} calls", called.len());
    for c in called.chunks(8) {
        tracing::info!("call census: {}", c.iter().map(|(n, name)| format!("{n} {name}")).collect::<Vec<_>>().join(" | "));
    }
    if depth() == 2 {
        for line in values::lines() {
            tracing::info!("argument census: {seconds:.2} s, {frames} frames, {line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_set() {
        assert!(!on());
        assert_eq!([None, Some(""), Some("0"), Some("1"), Some("2")].map(depth_of), [0, 0, 0, 1, 2]);
    }

    #[test]
    fn the_stub_reaches_its_cell() {
        let code = stub(0x1000, 0x1_0000).unwrap();
        let rel = |at: usize| i32::from_le_bytes(code[at..at + 4].try_into().unwrap()) as i64;
        assert_eq!(0x1000 + 8 + rel(4), 0x1_0000);
        assert_eq!(0x1000 + 14 + rel(10), 0x1_0008);
        assert!(stub(0x1000, 0x2_0000_0000_usize).is_none(), "out of reach");
    }

    #[cfg(windows)]
    extern "system" fn six(a: u64, b: f64, c: u64, d: f64, e: u64, f: f64) -> f64 {
        a as f64 + 10.0 * b + 100.0 * c as f64 + 1000.0 * d + 1e4 * e as f64 + 1e5 * f
    }

    /// Arguments in registers and on the stack arrive as before, from several threads at once, and every call is counted.
    #[cfg(windows)]
    #[test]
    fn a_counted_function_works_as_before() {
        let mut b = Batch::new().unwrap();
        let at = b.counted("test", "six", six as *const () as usize);
        assert_ne!(at, six as *const () as usize);
        let variable = 5_u64;
        assert_eq!(b.counted("test", "variable", &raw const variable as usize), &raw const variable as usize, "a variable stays itself");
        b.done();
        // SAFETY: the stub of a function of this type.
        let f: extern "system" fn(u64, f64, u64, f64, u64, f64) -> f64 = unsafe { std::mem::transmute(at) };
        std::thread::scope(|s| {
            for t in 0..4_u64 {
                s.spawn(move || {
                    for i in 0..5000 {
                        let (a, c, e) = (t, i, i + 1);
                        assert_eq!(f(a, 2.0, c, 3.0, e, 4.0), six(a, 2.0, c, 3.0, e, 4.0));
                    }
                });
            }
        });
        let sites = SITES.lock().unwrap();
        let s = sites.iter().find(|s| s.group == "test" && s.name == "six").unwrap();
        assert_eq!(s.count.load(Relaxed), 20_000);
    }
}
