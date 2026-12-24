//! raender DATEI [HOECHSTENS]: spielt die Auftraege einer Datei ueber die native Bibliothek noch einmal so ab, dass jeder
//! Puffer an einer Seite ohne Zugriff endet oder beginnt, an krummen Adressen liegt, die Quelle schreibgeschuetzt ist und
//! der Faden einen fremden Rechenmodus hat. Alles muss herauskommen wie ohne das, und neben dem Ziel bleibt jedes Byte stehen.
#[path = "gemeinsam/mod.rs"]
mod gemeinsam;
use gemeinsam::*;
use std::ffi::{c_int, c_void};

unsafe extern "C" {
    fn mmap(at: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn mprotect(at: *mut c_void, len: usize, prot: c_int) -> c_int;
}
const PAGE: usize = 16_384;

/// Seiten zwischen zwei Seiten ohne Zugriff.
struct Fence {
    at: *mut u8,
    len: usize,
}

impl Fence {
    fn new(pages: usize) -> Fence {
        let len = pages * PAGE;
        // SAFETY: neuer eigener Speicher, MAP_PRIVATE | MAP_ANON.
        unsafe {
            let all = mmap(std::ptr::null_mut(), len + 2 * PAGE, 0, 0x1002, -1, 0).cast::<u8>();
            assert!(all as isize != -1);
            let at = all.add(PAGE);
            assert_eq!(mprotect(at.cast(), len, 3), 0);
            Fence { at, len }
        }
    }
    fn protect(&self, write: bool) {
        // SAFETY: die eigenen Seiten.
        assert_eq!(unsafe { mprotect(self.at.cast(), self.len, if write { 3 } else { 1 }) }, 0);
    }
    fn all(&mut self) -> &mut [u8] {
        // SAFETY: die eigenen Seiten, beschreibbar.
        unsafe { std::slice::from_raw_parts_mut(self.at, self.len) }
    }
    /// Beginn eines Puffers von `len` Bytes: bis ans Ende, vom Anfang an, oder `odd` Bytes daneben.
    fn place(&self, len: usize, where_: usize, odd: usize) -> usize {
        match where_ {
            0 => self.len - len,
            1 => 0,
            2 => odd,
            _ => self.len - len - odd,
        }
    }
}

fn mode(bits: u64) {
    // SAFETY: nur der Rechenmodus dieses Fadens.
    unsafe { std::arch::asm!("msr fpcr, {}", in(reg) bits) };
}
fn mode_now() -> u64 {
    let v;
    // SAFETY: liest nur.
    unsafe { std::arch::asm!("mrs {}, fpcr", out(reg) v) };
    v
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = std::fs::read(&args[0]).unwrap();
    let most = args.get(1).map_or(usize::MAX, |n| n.parse().unwrap());
    let k = winmac_kerne::kerne::kernels().expect("die Bibliothek (WINMAC_KERNE=1)");
    let (mut src, mut dst) = (Fence::new(400), Fence::new(400));
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as usize % n
    };
    // Runden nach unten, oben, zur Null; FZ; DN; AH, FIZ und NEP (x86-Art, FEAT_AFP); alles zusammen.
    let modes = [0, 1 << 22, 2 << 22, 3 << 22, 1 << 24, 1 << 25, 0b111, 1 << 25 | 1 << 24 | 0b111 | 3 << 22];
    let (mut n, mut good, mut both) = (0u64, 0u64, 0u64);
    let (mut opus, mut xma) = (None, None);
    let (mut plain_opus, mut plain_xma) = (None, None);
    for job in Jobs(&file).take(most) {
        if job.data.len() + 64 > src.len || job.kind == BCPACK && job.b as usize + 64 > dst.len {
            continue;
        }
        for (from, to) in [(0, 0), (1, 1), (2, 3), (3, 2)] {
            if from != 0 && matches!(job.kind, OPUS_NEW | OPUS_DECODE | OPUS_RESET | XMA_NEW | XMA_DECODE | XMA_FLUSH | XMA_RESET) {
                continue; // Dekoder mit Gedaechtnis: jeder Auftrag nur einmal, der Ort wechselt unten
            }
            let (from, to) = if from == 0 && job.kind != BCPACK { (below(4), below(4)) } else { (from, to) };
            let at = src.place(job.data.len(), from, 1 + below(63));
            src.all()[at..at + job.data.len()].copy_from_slice(job.data);
            src.protect(false);
            // SAFETY: eigene lesbare Seiten.
            let data = unsafe { std::slice::from_raw_parts(src.at.add(at), job.data.len()) };
            let m = modes[below(modes.len())];
            let mut check = |bytes: usize, align: usize, reference: &mut dyn FnMut(&mut [u8]) -> Option<usize>, native: &mut dyn FnMut(&[u8], &mut [u8]) -> Option<usize>| {
                let to_at = dst.place(bytes, to, (1 + below(63)) / align * align);
                let mut want = vec![0x5a; bytes];
                let a = reference(&mut want);
                // Bewacht wird das Ziel und 64 KiB davor und danach, soweit da Speicher ist.
                let (low, high) = (to_at.saturating_sub(1 << 16), (to_at + bytes + (1 << 16)).min(dst.len));
                let all = dst.all();
                all[low..high].fill(0x5a);
                mode(m);
                let b = native(data, &mut all[to_at..to_at + bytes]);
                let after = mode_now();
                mode(0);
                assert_eq!(after, m, "Rechenmodus nicht zurueckgestellt");
                assert_eq!(a, b, "Auftrag {n} Art {}", job.kind);
                assert!(all[low..to_at].iter().chain(&all[to_at + bytes..high]).all(|&v| v == 0x5a), "daneben geschrieben, Auftrag {n}");
                if a.is_some() {
                    good += 1;
                    assert!(all[to_at..to_at + bytes] == want[..], "Auftrag {n} Art {} anders", job.kind);
                }
                both += 1;
            };
            match job.kind {
                BCPACK => check(
                    job.b as usize,
                    1,
                    &mut |out| k.bc_unpack(job.a as u8, job.data, out).ok().map(|()| 0),
                    &mut |data, out| k.bc_unpack(job.a as u8, data, out).ok().map(|()| 0),
                ),
                OPUS_NEW => {
                    opus = winmac_kerne::kerne::Opus::new(k, 48_000, job.a as usize);
                    plain_opus = winmac_kerne::kerne::Opus::new(k, 48_000, job.a as usize);
                }
                OPUS_RESET => {
                    opus.as_mut().unwrap().reset();
                    plain_opus.as_mut().unwrap().reset();
                }
                OPUS_DECODE => {
                    let (a, b) = (plain_opus.as_mut().unwrap(), opus.as_mut().unwrap());
                    let frames = job.a as usize;
                    check(
                        frames * b.channels() * 4,
                        4,
                        &mut |out| a.decode(job.data, frames, floats(out)),
                        &mut |data, out| b.decode_there(data, frames, floats(out)),
                    );
                }
                XMA_NEW => {
                    xma = winmac_kerne::kerne::Xma::new(k, job.a as usize, job.b);
                    plain_xma = winmac_kerne::kerne::Xma::new(k, job.a as usize, job.b);
                }
                XMA_RESET => {
                    xma.as_mut().unwrap().reset();
                    plain_xma.as_mut().unwrap().reset();
                }
                XMA_DECODE | XMA_FLUSH => {
                    let (a, b) = (plain_xma.as_mut().unwrap(), xma.as_mut().unwrap());
                    let bits = job.a as usize | (job.b as usize) << 32;
                    let decode = |d: &mut winmac_kerne::kerne::Xma, data: &[u8], out: &mut [u8]| {
                        let (n, ok) = if job.kind == XMA_FLUSH { d.flush_into(shorts(out)) } else { d.decode_into(data, bits, shorts(out)) };
                        Some(n * 2 + usize::from(ok))
                    };
                    let bytes = 2 * b.channels() * winmac_kerne::xma::FRAME_SAMPLES;
                    check(bytes, 2, &mut |out| decode(a, job.data, out), &mut |data, out| decode(b, data, out));
                }
                _ => {}
            }
            src.protect(true);
        }
        n += 1;
    }
    println!("{}: {n} Auftraege, {both} Aufrufe an Seitengrenzen, {good} gelungen, alles gleich", args[0]);
}

fn floats(b: &mut [u8]) -> &mut [f32] {
    // SAFETY: jedes Bitmuster ist ein f32; die Ausrichtung prueft align_to.
    let (a, b, c) = unsafe { b.align_to_mut::<f32>() };
    assert!(a.is_empty() && c.is_empty());
    b
}
fn shorts(b: &mut [u8]) -> &mut [i16] {
    // SAFETY: wie oben.
    let (a, b, c) = unsafe { b.align_to_mut::<i16>() };
    assert!(a.is_empty() && c.is_empty());
    b
}
