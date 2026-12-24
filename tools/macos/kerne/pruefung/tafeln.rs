//! tafeln DATEI: alle Werte der Dekoder aus cos, sin und pow, je 8 Byte, davor je Teil die Anzahl. Auf beiden Seiten laufen
//! lassen und die Dateien vergleichen; mit WINMAC_TAFELN=DATEI rechnen vergleich, messen und raender nativ mit diesen Werten.
fn main() {
    let mut out: Vec<u8> = Vec::new();
    let mut say = |name: &str, values: Vec<u64>| {
        let sum = values.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &v| {
            (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29)
        });
        println!("{name}: {} Werte ab Byte {}, Summe {sum:016x}", values.len(), out.len() + 8);
        out.extend_from_slice(&(values.len() as u64).to_le_bytes());
        values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    };
    let mut values = Vec::new();
    winmac_kerne::xma::table_values(&mut |v| values.push(v));
    say("XMA", values);
    let mut values = Vec::new();
    winmac_kerne::opus::table_values(&mut |v| values.push(v.to_bits().into()));
    say("Opus", values);
    std::fs::write(std::env::args().nth(1).unwrap(), out).unwrap();
}
