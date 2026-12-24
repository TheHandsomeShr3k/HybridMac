//! messen WEG DATEI SEKUNDEN [NAMENSTEIL]: spielt jeden Abschnitt einer Messdatei so lange immer wieder ab und sagt mit
//! "BEGIN NAME" und "END NAME ANZAHL" an, wann gerechnet wird (werkzeug/energie.c misst dazwischen). ANZAHL zaehlt
//! Auftraege, bei BCPack KiB Ausgabe.
#[path = "gemeinsam/mod.rs"]
mod gemeinsam;
use gemeinsam::*;
use std::io::Write;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = std::fs::read(&args[1]).unwrap();
    let seconds: f64 = args[2].parse().unwrap();
    let mut player = Player::new(way(&args[0]));
    player.digests = false;
    let mut sections: Vec<(String, Vec<Job>)> = Vec::new();
    for job in Jobs(&file) {
        if job.kind == SECTION {
            sections.push((String::from_utf8(job.data.to_vec()).unwrap(), Vec::new()));
        } else {
            sections.last_mut().unwrap().1.push(job);
        }
    }
    let say = |line: String| {
        let mut out = std::io::stdout();
        writeln!(out, "{line}").unwrap();
        out.flush().unwrap();
        std::thread::sleep(Duration::from_millis(30));
    };
    // Was ein Aufruf ohne Arbeit kostet.
    if args[0] == "kern" && args.get(3).is_none() {
        let kernels = winmac_kerne::kerne::kernels().unwrap();
        for _ in 0..100_000 {
            kernels.nop();
        }
        say("BEGIN leerer Aufruf, kern".into());
        let (begin, mut n) = (Instant::now(), 0u64);
        while begin.elapsed().as_secs_f64() < seconds {
            (0..10_000).for_each(|_| kernels.nop());
            n += 10_000;
        }
        say(format!("END leerer Aufruf, kern {n}"));
    }
    for (name, jobs) in &sections {
        if args.get(3).is_some_and(|part| !name.contains(part.as_str())) {
            continue;
        }
        let round = |player: &mut Player| -> f64 {
            jobs.iter()
                .map(|job| {
                    std::hint::black_box(player.play(job).digest);
                    match job.kind {
                        BCPACK => f64::from(job.b) / 1024.0,
                        OPUS_DECODE | XMA_DECODE => 1.0,
                        _ => 0.0,
                    }
                })
                .sum()
        };
        // Zum Warmwerden: Tabellen, Uebersetzung, Speicher.
        let warm = Instant::now();
        while warm.elapsed() < Duration::from_millis(150) {
            round(&mut player);
        }
        std::thread::sleep(Duration::from_millis(30));
        say(format!("BEGIN {name}, {}", args[0]));
        let (begin, mut n) = (Instant::now(), 0.0);
        while begin.elapsed().as_secs_f64() < seconds {
            n += round(&mut player);
        }
        let took = begin.elapsed().as_secs_f64();
        std::thread::sleep(Duration::from_millis(30));
        say(format!("END {name}, {} {n}", args[0]));
        say(format!("#   {name}, {}: {:.1} ns je Stueck nach der Uhr", args[0], took / n * 1e9));
    }
}
