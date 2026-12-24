//! libm DATEI FUNKTION [VON BIS]: Pruefsummen von exp2, pow2 (2 hoch x als powf), cos oder sin ueber alle Eingaben der
//! Bloecke VON..BIS (je 2^24 Bitmuster, 256 Bloecke sind alle), auf 6 Faeden. Derselbe Lauf unter Windows (x86) und nativ,
//! danach beide Dateien vergleichen. eigen2 und eigenp sind unsere eigenen Fassungen (crate::opus).
//! libm DATEI einzeln FUNKTION BLOCK: alle Ergebnisse eines Blocks (64 MiB) zum Suchen der Stellen.
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

const F: [(&str, fn(f32) -> f32); 6] = [
    ("exp2", |x| x.exp2()),
    ("pow2", |x| black_box(2.0f32).powf(x)),
    ("cos", |x| x.cos()),
    ("sin", |x| x.sin()),
    ("eigen2", winmac_kerne::opus::exp2),
    ("eigenp", winmac_kerne::opus::exp2_db),
];

/// Alle Nichtzahlen gelten als gleich.
fn bits(v: f32) -> u32 {
    if v.is_nan() { 0x7fc0_0000 } else { v.to_bits() }
}

fn function(name: &str) -> fn(f32) -> f32 {
    F.iter().find(|f| f.0 == name).expect("exp2, pow2, cos, sin, eigen2 oder eigenp").1
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[1] == "einzeln" {
        let f = function(&args[2]);
        let block: u32 = args[3].parse().unwrap();
        let out: Vec<u8> =
            (0..1u32 << 24).flat_map(|i| bits(f(black_box(f32::from_bits(block << 24 | i)))).to_le_bytes()).collect();
        std::fs::write(&args[0], out).unwrap();
        return;
    }
    let f = function(&args[1]);
    let from: usize = args.get(2).map_or(0, |a| a.parse().unwrap());
    let to: usize = args.get(3).map_or(256, |a| a.parse().unwrap());
    let next = AtomicUsize::new(from);
    let sums: Vec<_> = (0..256).map(|_| std::sync::Mutex::new(0u64)).collect();
    let begin = std::time::Instant::now();
    std::thread::scope(|s| {
        for _ in 0..std::env::var("FAEDEN").map_or(6, |n| n.parse().unwrap()) {
            s.spawn(|| loop {
                let block = next.fetch_add(1, Ordering::Relaxed);
                if block >= to {
                    break;
                }
                let h = (0..1u32 << 24).fold(0xcbf2_9ce4_8422_2325u64, |h, i| {
                    let v = bits(f(black_box(f32::from_bits((block as u32) << 24 | i))));
                    (h ^ u64::from(v)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29)
                });
                *sums[block].lock().unwrap() = h;
            });
        }
    });
    let text: String = (from..to).map(|b| format!("{b:3} {:016x}\n", *sums[b].lock().unwrap())).collect();
    std::fs::write(&args[0], text).unwrap();
    println!("{} Bloecke {from} bis {to}: {:.1} s", args[1], begin.elapsed().as_secs_f64());
}
