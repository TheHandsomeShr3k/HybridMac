//! schutz DATEI [HOECHSTENS]: entpackt die BCPack-Auftraege einer Datei ueber den Weg der Schicht in Speicher, dessen Seiten
//! teils schreibgeschuetzt sind, wie unter dem Schreibwaechter der Schicht. Ein Behandler oeffnet eine Seite beim ersten
//! Schreiben, wie `winmac-gpu` (`watch.rs`) es tut. Das Ergebnis muss dasselbe sein und jede geschuetzte Seite gemeldet.
//! Die Schicht selbst oeffnet die Seiten vorher (`kernel_will_write`); hier geht es darum, was ohne das geschieht.
//! Dazu jeder Strom mit anderen Tafeln (alte BC7-Lesart): Die hat die Bibliothek nicht, das muss hier gerechnet werden.
#[cfg(windows)]
#[path = "gemeinsam/mod.rs"]
mod gemeinsam;

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use gemeinsam::*;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use winmac_kerne::bcpack;

    #[repr(C)]
    struct Record {
        code: u32,
        flags: u32,
        next: *const Record,
        at: *const c_void,
        count: u32,
        info: [usize; 15],
    }
    #[repr(C)]
    struct Pointers {
        record: *const Record,
        context: *mut c_void,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(at: *mut c_void, len: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualProtect(at: *mut c_void, len: usize, protect: u32, old: *mut u32) -> i32;
        fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*const Pointers) -> i32) -> *mut c_void;
    }
    const PAGE: usize = 4096;
    const LEN: usize = 8 << 20;
    static BASE: AtomicUsize = AtomicUsize::new(0);
    static OPENED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn handler(p: *const Pointers) -> i32 {
        // SAFETY: Windows gibt einen gueltigen Satz.
        let r = unsafe { &*(*p).record };
        let base = BASE.load(Relaxed);
        if r.code == 0xc000_0005 && r.count >= 2 && r.info[0] == 1 && (base..base + LEN).contains(&r.info[1]) {
            let mut old = 0;
            // SAFETY: eine eigene Seite.
            unsafe { VirtualProtect((r.info[1] & !(PAGE - 1)) as *mut c_void, PAGE, 4, &mut old) };
            OPENED.fetch_add(1, Relaxed);
            return -1;
        }
        0
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = std::fs::read(&args[0]).unwrap();
    let most = args.get(1).map_or(usize::MAX, |n| n.parse().unwrap());
    // SAFETY: neuer eigener Speicher und ein Behandler, der nur ihn anfasst.
    let base = unsafe {
        let at = VirtualAlloc(std::ptr::null_mut(), LEN, 0x3000, 4).cast::<u8>();
        assert!(!at.is_null());
        BASE.store(at as usize, Relaxed);
        AddVectoredExceptionHandler(1, handler);
        at
    };
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as usize % n
    };
    let tables = bcpack::native_tables();
    let others = bcpack::Tables::parse_with(include_bytes!("../../../../crates/winmac-formats/src/bcpack-tables.bin"), true).unwrap();
    assert!(tables.are_native() && !others.are_native());
    let mut apart = 0u64;
    let kernels = winmac_kerne::kerne::kernels();
    // WINMAC_MXCSR: der Rechenmodus des Fadens (hexadezimal), 9fc0 zum Beispiel ohne kleinste Zahlen, wie Spiele ihn stellen.
    if let Ok(v) = std::env::var("WINMAC_MXCSR") {
        // SAFETY: nur der eigene Faden.
        #[allow(deprecated)]
        unsafe { std::arch::x86_64::_mm_setcsr(u32::from_str_radix(&v, 16).unwrap()) };
    }
    // SAFETY: liest nur den Rechenmodus.
    #[allow(deprecated)]
    let mode = || unsafe { std::arch::x86_64::_mm_getcsr() } & !0x3f;
    let before = mode();
    // Was der Modus wirklich tut; MXCSR allein zeigt es nicht: Bei uebersetztem Code haengt am FPCR des Fadens auch, dass ein
    // Einzelwert-Befehl die oberen Stellen stehen laesst und dass eine ungueltige Rechnung x86s negative Nichtzahl gibt. Bricht ein
    // Schreibfehler einen nativen Aufruf ab, kehrt Wine mit dem Modus zurueck, der gerade gilt.
    let ways = || {
        let (a, b, tiny) = ([1.0f32, 2.0, 3.0, 4.0], [0.25f32, 9.0, 9.0, 9.0], [3u32, 7, 7, 7]);
        let mut got = [0u32; 16];
        // SAFETY: rechnet mit eigenen Zahlen.
        unsafe {
            std::arch::asm!(
                "movups {x}, [{a}]", "movups {y}, [{b}]", "addss {x}, {y}", "movups [{got}], {x}",
                "movups {x}, [{a}]", "sqrtss {x}, {y}", "movups [{got} + 16], {x}",
                "xorps {x}, {x}", "divss {x}, {x}", "movups [{got} + 32], {x}",
                "movups {x}, [{tiny}]", "addss {x}, {x}", "movups [{got} + 48], {x}",
                a = in(reg) a.as_ptr(), b = in(reg) b.as_ptr(), tiny = in(reg) tiny.as_ptr(), got = in(reg) got.as_mut_ptr(),
                x = out(xmm_reg) _, y = out(xmm_reg) _, options(nostack)
            );
        }
        got
    };
    let usual = ways();
    let f = |v: f32| v.to_bits();
    assert_eq!(usual[..11], [f(1.25), f(2.0), f(3.0), f(4.0), f(0.5), f(2.0), f(3.0), f(4.0), 0xffc0_0000, 0, 0]);
    let mut lost = 0u64;
    let (mut n, mut good, mut open, mut shut, mut refused) = (0u64, 0u64, 0u64, 0usize, 0u64);
    for job in Jobs(&file).filter(|j| j.kind == BCPACK).take(most) {
        let (bc, len) = (job.a as u8, job.b as usize);
        if len + 2 * PAGE > LEN {
            continue;
        }
        let mut want = vec![0u8; len];
        let ok = bcpack::decode(bc, job.data, &mut want, tables).is_ok();
        for guarded in [false, true, false] {
            let at = below(PAGE);
            // SAFETY: `len` eigene Bytes; waehrend des Aufrufs sieht sie sonst niemand an.
            let out = unsafe { std::slice::from_raw_parts_mut(base.add(at), len) };
            out.fill(0x5a);
            OPENED.store(0, Relaxed);
            let mut pages = 0;
            if guarded {
                for page in 0..(at + len).div_ceil(PAGE) {
                    if page == 0 || below(3) == 0 {
                        let mut old = 0;
                        // SAFETY: eine eigene Seite.
                        assert_ne!(unsafe { VirtualProtect(base.add(page * PAGE).cast(), PAGE, 2, &mut old) }, 0);
                        pages += 1;
                    }
                }
                // Der Aufruf allein, ohne Rueckfall: Er muss mit einem Fehler zurueckkommen, nicht abstuerzen.
                if let Some(k) = kernels {
                    refused += u64::from(k.bc_unpack(bc, job.data, out).is_err());
                    if ways() != usual {
                        if lost == 0 {
                            println!("Rechenmodus nach dem Abbruch anders: {:x?} statt {usual:x?}", ways());
                        }
                        lost += 1;
                    }
                }
            }
            let done = winmac_kerne::kerne::bcpack_decode(bc, job.data, out, tables).is_ok();
            assert_eq!(ok, done, "Auftrag {n}");
            assert!(!ok || *out == want[..], "Auftrag {n} anders, geschuetzt: {guarded}");
            if guarded {
                shut += pages;
                assert!(!ok || OPENED.load(Relaxed) == pages, "Auftrag {n}: {} von {pages} Seiten gemeldet", OPENED.load(Relaxed));
                let mut old = 0;
                // SAFETY: die eigenen Seiten.
                assert_ne!(unsafe { VirtualProtect(base.cast(), LEN, 4, &mut old) }, 0);
            } else {
                open += 1;
                assert_eq!(OPENED.load(Relaxed), 0);
            }
            assert_eq!(mode(), before, "Rechenmodus nicht zurueckgestellt");
            lost += u64::from(lost == 0 && ways() != usual);
        }
        let (mut a, mut b) = (vec![0u8; len], vec![0u8; len]);
        let x = bcpack::decode(bc, job.data, &mut a, &others).is_ok();
        let y = winmac_kerne::kerne::bcpack_decode(bc, job.data, &mut b, &others).is_ok();
        assert!(x == y && (!x || a == b), "Auftrag {n} mit anderen Tafeln");
        apart += u64::from(x && a != want);
        good += u64::from(ok);
        n += 1;
    }
    println!(
        "{}: {n} Stroeme ({good} gut), nativ {}: {open} Aufrufe in offene Seiten, {n} mit {shut} geschuetzten Seiten, davon nativ abgelehnt {refused}; {n} mit anderen Tafeln, davon {apart} mit anderem Bild; alles gleich; MXCSR {before:x}, Rechenmodus danach {lost}-mal anders",
        args[0],
        kernels.is_some()
    );
    assert_eq!(lost, 0, "der Rechenmodus des Fadens ging verloren");
}
