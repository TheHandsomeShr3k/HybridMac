//! vergleich WEG QUELLE ERGEBNIS [QUELLE ERGEBNIS ...]: spielt Auftraege ab und schreibt je Auftrag 8 Byte Pruefsumme von
//! allem, was herauskommt; jedes Paar auf einem eigenen Faden.
//! WEG: alt = heutige Fassung, neu = schnelle Fassung in diesem Programm, kern = ueber die native Bibliothek.
//! schicht = mit den Aufrufen der Schicht (WINMAC_KERNE, WINMAC_KERNE_CHECK), die ohne Bibliothek die heutige Fassung nehmen.
//! QUELLE: eine Datei, oder opus:SAAT:ANZAHL, xma:SAAT:ANZAHL, oder verbogen:SAAT:MAL:DATEI.
//! Zwei Laeufe sind gleich, wenn ihre Ergebnisdateien gleich sind.
#[path = "gemeinsam/mod.rs"]
mod gemeinsam;
#[path = "gemeinsam/zufall.rs"]
mod zufall;
use gemeinsam::*;

/// WINMAC_FPCR: der Rechenmodus, mit dem jeder Faden anfaengt (ein Faden des Spiels hat in einem ARM64EC-Programm 6).
fn mode() {
    #[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
    if let Ok(v) = std::env::var("WINMAC_FPCR") {
        // SAFETY: nur der Rechenmodus dieses Fadens.
        unsafe { std::arch::asm!("msr fpcr, {}", in(reg) v.parse::<u64>().unwrap()) };
    }
}

fn run(way: Way, name: &str, source: &str, result: &str) {
    mode();
    let begin = std::time::Instant::now();
    let mut player = Player::new(way);
    let mut out = Vec::new();
    let (mut n, mut good, mut nans, mut tiny) = (0u64, 0u64, 0u64, 0u64);
    let mut each = |job: &Job| {
        let r = player.play(job);
        out.extend_from_slice(&r.digest.to_le_bytes());
        n += 1;
        good += u64::from(r.good);
        nans += r.nans;
        tiny += r.tiny;
    };
    let parts: Vec<&str> = source.splitn(4, ':').collect();
    let number = |i: usize| parts[i].parse::<u64>().unwrap();
    match parts[0] {
        "opus" => zufall::opus(&mut zufall::Noise(number(1)), number(2) as usize, &mut each),
        "xma" => zufall::xma(&mut zufall::Noise(number(1)), number(2) as usize, &mut each),
        "verbogen" => {
            let jobs = std::fs::read(parts[3]).unwrap();
            zufall::bent(&jobs, &mut zufall::Noise(number(1)), number(2) as usize, &mut each);
        }
        _ => Jobs(&std::fs::read(source).unwrap()).for_each(|job| each(&job)),
    }
    let mut all = 0xcbf2_9ce4_8422_2325u64;
    for word in out.as_chunks::<8>().0 {
        all = (all ^ u64::from_le_bytes(*word)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    }
    std::fs::write(result, out).unwrap();
    println!(
        "{name} {}: {n} Auftraege, {good} gelungen, {nans} Nichtzahlen, {tiny} Unterlaeufe, Summe {all:016x}, {:.1} s",
        source.rsplit('/').next().unwrap(),
        begin.elapsed().as_secs_f64()
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let way = way(&args[0]);
    std::thread::scope(|s| {
        for pair in args[1..].chunks_exact(2) {
            let name = &args[0];
            std::thread::Builder::new().stack_size(8 << 20).spawn_scoped(s, move || run(way, name, &pair[0], &pair[1])).unwrap();
        }
    });
}
