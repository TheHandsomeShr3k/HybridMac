//! Auftraege aus ganzen Zahlen: auf jedem Rechner und in jeder Uebersetzung dieselben.
use super::*;
use winmac_kerne::xma::{self, FRAME_SAMPLES};

pub struct Noise(pub u64);

impl Noise {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 20) % n as u64) as usize
    }
    /// Rauschen, ueberwiegend Nullen (1) oder ueberwiegend Einsen (2).
    pub fn bytes(&mut self, len: usize, density: usize) -> Vec<u8> {
        (0..len)
            .map(|_| {
                let r = self.next() >> 20;
                let (a, b, c) = (r as u8, (r >> 8) as u8, (r >> 16) as u8);
                match density {
                    0 => a,
                    1 => a & b & c,
                    _ => a | b | c,
                }
            })
            .collect()
    }
}

/// Zufaellige Bytes hinter jedem Kopfbyte, das es gibt, in Laeufen gleicher Einstellung.
pub fn opus(noise: &mut Noise, count: usize, each: &mut dyn FnMut(&Job)) {
    let (mut toc, mut hold) = (0u8, 0);
    for i in 0..count {
        if i % 4000 == 0 {
            each(&Job { kind: OPUS_NEW, a: 1 + (i / 4000 % 2) as u32, b: 0, data: &[] });
        }
        if hold == 0 {
            toc = noise.next() as u8;
            hold = [1, 1, 4, 20, 50, 200][noise.below(6)];
        }
        hold -= 1;
        let len = match noise.below(4) {
            0 => noise.below(12),
            1 => 10 + noise.below(60),
            2 => 60 + noise.below(200),
            _ => 200 + noise.below(1000),
        };
        let mut packet = vec![toc & !3 | [0, 0, 0, 0, 1, 1, 2, 3][noise.below(8)]];
        let density = [0, 0, 0, 0, 1, 2][noise.below(6)];
        packet.extend(noise.bytes(len, density));
        if noise.below(150) == 0 {
            // Verlust: der Dekoder denkt sich etwas aus.
            let frames = [120, 240, 480, 960, 1920, 2880][noise.below(6)];
            each(&Job { kind: OPUS_DECODE, a: frames, b: 0, data: &[] });
        }
        each(&Job { kind: OPUS_DECODE, a: 5760, b: 0, data: &packet });
        if noise.below(200) == 0 {
            each(&Job { kind: OPUS_RESET, a: 0, b: 0, data: &[] });
        }
    }
}

const PACKET_BYTES: usize = 2048;
const PACKET_BITS: usize = PACKET_BYTES * 8;
const HEADER_BITS: usize = 32;
const LENGTH_BITS: usize = 15;

fn set_bits(data: &mut [u8], pos: usize, n: usize, value: u32) {
    for i in 0..n {
        let (p, bit) = (pos + i, (value >> (n - 1 - i)) & 1);
        data[p / 8] = (data[p / 8] & !(0x80 >> (p % 8))) | ((bit as u8) << (7 - p % 8));
    }
}

/// Pakete eines Stroms aus Rahmen von Rauschen, wie in den Tests von xma.rs.
pub fn xma_stream(noise: &mut Noise, packets: usize, density: usize) -> Vec<u8> {
    const PAYLOAD: usize = PACKET_BITS - HEADER_BITS;
    let mut data = noise.bytes(packets * PACKET_BYTES, density);
    let at = |q: usize| q / PAYLOAD * PACKET_BITS + HEADER_BITS + q % PAYLOAD;
    let mut headers = vec![(0u32, 0u32); packets];
    let mut q = 0;
    loop {
        let len = 300 + noise.below(4000);
        if q + len > packets * PAYLOAD {
            break;
        }
        let header = &mut headers[q / PAYLOAD];
        if header.0 == 0 {
            header.1 = (q % PAYLOAD) as u32;
        }
        header.0 += 1;
        for i in 0..LENGTH_BITS {
            set_bits(&mut data, at(q + i), 1, (len >> (LENGTH_BITS - 1 - i)) as u32 & 1);
        }
        q += len;
    }
    for padding in q..packets * PAYLOAD {
        set_bits(&mut data, at(padding), 1, 1);
    }
    for (p, &(count, first)) in headers.iter().enumerate() {
        set_bits(&mut data, p * PACKET_BITS, 32, count << 26 | first << 11);
    }
    data
}

fn decode_job(data: &[u8], bits: usize) -> Job<'_> {
    Job { kind: XMA_DECODE, a: bits as u32, b: (bits as u64 >> 32) as u32, data }
}

pub fn xma(noise: &mut Noise, count: usize, each: &mut dyn FnMut(&Job)) {
    let mut n = 0;
    while n < count {
        let packets = 1 + noise.below(6);
        let density = [0, 0, 0, 1, 2][noise.below(5)];
        let mut data = xma_stream(noise, packets, density);
        if noise.below(4) == 0 {
            for _ in 0..1 + noise.below(24) {
                let bit = noise.below(data.len() * 8);
                data[bit / 8] ^= 0x80 >> (bit % 8);
            }
        }
        let rate = [24_000, 32_000, 44_100, 48_000][noise.below(4)];
        each(&Job { kind: XMA_NEW, a: 1 + noise.below(2) as u32, b: rate, data: &[] });
        let mut at = xma::packet(&data, 0).map(|p| HEADER_BITS + p.first_frame_bit as usize);
        while let Some(frame) = at.and_then(|bit| xma::read_frame(&data, bit)) {
            let bits = match noise.below(24) {
                0 => frame.bits + noise.below(4000),
                1 => noise.below(frame.bits + 1),
                2 => usize::MAX,
                _ => frame.bits,
            };
            each(&decode_job(&frame.data, bits));
            n += 1;
            at = frame.next;
            match noise.below(60) {
                0 => each(&Job { kind: XMA_FLUSH, a: 0, b: 0, data: &[] }),
                1 => each(&Job { kind: XMA_RESET, a: 0, b: 0, data: &[] }),
                2 => {
                    let len = noise.below(4096);
                    let data = noise.bytes(len, density);
                    each(&decode_job(&data, data.len() * 8));
                    n += 1;
                }
                _ => {}
            }
        }
        each(&Job { kind: XMA_FLUSH, a: 0, b: 0, data: &[] });
    }
    let _ = FRAME_SAMPLES;
}

/// Jeden Auftrag der Datei `each_times`-mal verbogen: gekuerzt, mit falschen Bits, mit falscher Blockzahl.
pub fn bent(jobs: &[u8], noise: &mut Noise, times: usize, each: &mut dyn FnMut(&Job)) {
    for job in Jobs(jobs) {
        if !matches!(job.kind, OPUS_DECODE | XMA_DECODE | BCPACK) || job.data.is_empty() {
            each(&job);
            continue;
        }
        for _ in 0..times {
            let mut data = job.data.to_vec();
            let (mut a, mut b) = (job.a, job.b);
            match noise.below(5) {
                0 => data.truncate(noise.below(data.len() + 1)),
                1 => {
                    let bit = noise.below(data.len() * 8);
                    data[bit / 8] ^= 1 << (bit % 8);
                }
                2 => {
                    for _ in 0..1 + noise.below(20) {
                        let at = noise.below(data.len());
                        data[at] = noise.next() as u8;
                    }
                }
                n if job.kind == BCPACK => {
                    b = if n == 3 {
                        b / 2 / 16 * 16 + 16
                    } else {
                        (b + 16 * noise.below(5) as u32).max(16) + noise.below(2) as u32 * 4
                    }
                }
                // Alles andere: mitten im Paket faengt ein anderes an.
                _ => {
                    let at = noise.below(data.len());
                    data.rotate_left(at);
                }
            }
            match job.kind {
                BCPACK if noise.below(20) == 0 => a = noise.below(9) as u32,
                // So viele Bits, wie da sind, sonst hat der Aufrufer einen Fehler.
                XMA_DECODE => (a, b) = (a.min(data.len() as u32 * 8), 0),
                _ => {}
            }
            each(&Job { kind: job.kind, a, b, data: &data });
        }
    }
}
