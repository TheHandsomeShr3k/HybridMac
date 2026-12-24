//! mac: in an ARM64 Wine, a fault of the title's x86-64 code that the title catches itself (`__try`/`__except`).
//!
//! The ARM64 Wine finds the right `__except` for such a fault, but then unwinds to it from the thread's ARM64 state, somewhere in
//! CrossArchitecture's translated code, where it knows neither the function that faulted nor the registers it saved: the thread
//! unwinds for ever, or `__finally` blocks are left out (measured with CrossOver's ARM64 Wine of 2026-12-11: 10 of 13 forms;
//! the same program is right under Rosetta). An exception raised *from* an x86-64 state is unwound right. So the fault is raised
//! a second time, from the x86-64 state it came with, once every handler that repairs faults has been asked and has declined:
//! [`crate::report_crashes`]' handler is the last of ours. The title's `__except` and its unhandled-exception filter then see this
//! second one, with the same code, address, parameters and registers.
//!
//! Only where Wine's ntdll has `RtlIsEcCode`, which an x86-64 Wine (Rosetta) has not, and only for a fault in x86-64 code: ARM64
//! code (Wine's own, and ours in an ARM64EC build) is unwound right, and an x86-64 `CONTEXT` does not hold all of its state.
//! What a second raise does not carry is the upper halves of the 256-bit registers. That matters only to a filter that repairs a
//! fault and has the instruction run again; a handler that catches does not have them on Windows either.
//!
//! `WINMAC_ARM_RERAISE=0` leaves such faults as Wine raises them.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

use windows_sys::Win32::Foundation::{
    EXCEPTION_ACCESS_VIOLATION, EXCEPTION_BREAKPOINT, EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_INT_DIVIDE_BY_ZERO,
    EXCEPTION_PRIV_INSTRUCTION,
};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_POINTERS, EXCEPTION_RECORD};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

type IsEcCode = unsafe extern "system" fn(u64) -> u8;
type RaiseException = unsafe extern "system" fn(*const EXCEPTION_RECORD, *const CONTEXT, i32) -> i32;

/// The kinds raised again: those a title's code faults with, and [`crate::report_crashes`] reports. Not a stack overflow, which has
/// no room for it, and nothing that is no fault (a `RaiseException` comes from Wine's ARM64 code).
const KINDS: [i32; 5] = [
    EXCEPTION_ACCESS_VIOLATION,
    EXCEPTION_ILLEGAL_INSTRUCTION,
    EXCEPTION_PRIV_INSTRUCTION,
    EXCEPTION_INT_DIVIDE_BY_ZERO,
    EXCEPTION_BREAKPOINT,
];

/// In a record raised by [`raise_again`], combined with the fault's address: its last parameter, which no kind of [`KINDS`] uses.
const OURS: usize = 0x5769_6e4d_6163_2132;
const LAST: usize = 14;

/// No code lies here or above: `RtlIsEcCode` looks an address up in a map that ends here.
const CODE_END: u64 = 0x7fff_ffff_0000;

/// Records raised by us that did not come back marked. More than a few at once means that the mark gets lost on the way, and
/// raising again would never end.
static UNSEEN: AtomicI32 = AtomicI32::new(0);
const UNSEEN_MOST: i32 = 64;

static WINE: OnceLock<Option<(IsEcCode, RaiseException)>> = OnceLock::new();

/// Looks for the ARM64 Wine; before the handler is installed that asks [`raise_again`].
pub(crate) fn prepare() {
    WINE.get_or_init(|| {
        let find = |name: &std::ffi::CStr| {
            // SAFETY: ntdll is always loaded, and both names end with a NUL.
            unsafe { GetProcAddress(GetModuleHandleA(c"ntdll.dll".as_ptr().cast()), name.as_ptr().cast()) }
        };
        find(c"wine_get_version")?;
        let (is_ec_code, raise) = (find(c"RtlIsEcCode")?, find(c"NtRaiseException")?);
        if std::env::var("WINMAC_ARM_RERAISE").is_ok_and(|v| v == "0") {
            tracing::info!("ARM64 Wine: a fault the title catches itself is left as Wine raises it (WINMAC_ARM_RERAISE=0)");
            return None;
        }
        tracing::info!("ARM64 Wine: a fault in x86-64 code that nobody repairs is raised once more from its x86-64 state (WINMAC_ARM_RERAISE)");
        // SAFETY: ntdll's functions of these names have these signatures.
        Some(unsafe {
            (
                std::mem::transmute::<unsafe extern "system" fn() -> isize, IsEcCode>(is_ec_code),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, RaiseException>(raise),
            )
        })
    });
}

/// Whether `record` is one [`raise_again`] raised: whoever repairs faults has declined it already, and it has been reported.
pub(crate) fn raised_by_us(record: &EXCEPTION_RECORD) -> bool {
    let ours = record.ExceptionInformation[LAST] == OURS ^ record.ExceptionAddress as usize && KINDS.contains(&record.ExceptionCode);
    if ours {
        UNSEEN.fetch_sub(1, Relaxed);
    }
    ours
}

/// Raises the fault `info` tells of once more, from its x86-64 state, and does not return then. Returns where that is not wanted.
///
/// # Safety
/// `info` comes from the system, for an exception being dispatched on this thread, and the caller holds nothing it would have to
/// give back: its frames are gone when the exception is raised.
pub(crate) unsafe fn raise_again(info: *mut EXCEPTION_POINTERS) {
    let Some(Some((is_ec_code, raise))) = WINE.get() else { return };
    // SAFETY: the system passes valid exception pointers.
    let (record, context) = unsafe { (*(*info).ExceptionRecord, (*info).ContextRecord) };
    // SAFETY: as above.
    let at = unsafe { (*context).Rip };
    // SAFETY: a look at the process's map of ARM64 pages, which reaches up to `CODE_END`.
    if !KINDS.contains(&record.ExceptionCode) || at < CODE_END && unsafe { is_ec_code(at) } != 0 {
        return;
    }
    if UNSEEN.load(Relaxed) >= UNSEEN_MOST {
        return;
    }
    let mut again = record;
    again.ExceptionInformation[LAST] = OURS ^ again.ExceptionAddress as usize;
    UNSEEN.fetch_add(1, Relaxed);
    // SAFETY: a first-chance exception for this thread from the state it faulted in. The system copies both before it uses the
    // stack below that state again.
    unsafe { raise(&again, context, 1) };
    // Only when it could not be raised.
    UNSEEN.fetch_sub(1, Relaxed);
}
