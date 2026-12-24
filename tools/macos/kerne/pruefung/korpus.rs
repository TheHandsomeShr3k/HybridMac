//! korpus ORDNER: die Messdatei fuer XMA (die fuer Opus und BCPack schreiben Tests ihrer Kisten).
#[path = "gemeinsam/mod.rs"]
mod gemeinsam;
#[path = "gemeinsam/zufall.rs"]
mod zufall;
use gemeinsam::*;
use winmac_kerne::xma;

fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let mut noise = zufall::Noise(0x5851_f42d_4c95_7f2d);
    let mut out = Vec::new();
    for channels in [1u32, 2] {
        put(&mut out, SECTION, 0, 0, format!("XMA {channels}K").as_bytes());
        put(&mut out, XMA_NEW, channels, 48_000, &[]);
        let mut probe = xma::Decoder::new(channels as usize, 48_000);
        let (mut pcm, mut n) = (Vec::new(), 0);
        while n < 400 {
            let data = zufall::xma_stream(&mut noise, 6, 0);
            let mut at = xma::packet(&data, 0).map(|p| 32 + p.first_frame_bit as usize);
            while let Some(frame) = at.and_then(|bit| xma::read_frame(&data, bit)) {
                pcm.clear();
                if probe.decode(&frame.data, frame.bits, &mut pcm).is_ok() {
                    put(&mut out, XMA_DECODE, frame.bits as u32, 0, &frame.data);
                    n += 1;
                }
                at = frame.next;
            }
        }
    }
    std::fs::write(format!("{dir}/messen-xma.auf"), &out).unwrap();
}
