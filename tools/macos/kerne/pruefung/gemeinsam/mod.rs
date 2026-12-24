//! Auftragsdateien und ihr Abspielen auf den drei Wegen.
#![allow(dead_code)]
use winmac_kerne::{bcpack, xma};

pub const OPUS_NEW: u8 = 1;
pub const OPUS_DECODE: u8 = 2;
pub const OPUS_RESET: u8 = 3;
pub const XMA_NEW: u8 = 4;
pub const XMA_DECODE: u8 = 5;
pub const XMA_FLUSH: u8 = 6;
pub const XMA_RESET: u8 = 7;
pub const BCPACK: u8 = 8;
/// Beginn eines Messabschnitts, `data` ist sein Name.
pub const SECTION: u8 = 100;

/// Ein Auftrag: Art, zwei Zahlen, Daten.
pub struct Job<'a> {
    pub kind: u8,
    pub a: u32,
    pub b: u32,
    pub data: &'a [u8],
}

pub fn put(out: &mut Vec<u8>, kind: u8, a: u32, b: u32, data: &[u8]) {
    out.push(kind);
    for v in [a, b, data.len() as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(data);
}

pub struct Jobs<'a>(pub &'a [u8]);

impl<'a> Iterator for Jobs<'a> {
    type Item = Job<'a>;
    fn next(&mut self) -> Option<Job<'a>> {
        let (head, rest) = self.0.split_first_chunk::<13>()?;
        let word = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap());
        let (data, rest) = rest.split_at(word(9) as usize);
        self.0 = rest;
        Some(Job { kind: head[0], a: word(1), b: word(5), data })
    }
}

#[derive(Clone, Copy)]
pub enum Way {
    Old,
    New,
    Library(&'static winmac_kerne::kerne::Kernels),
    /// Ueber dieselben Aufrufe wie die Schicht, mit deren Rueckfall auf die heutige Fassung.
    Layer,
}

/// Nimmt die Tafeln aus WINMAC_TAFELN (geschrieben von tafeln.exe), wenn es gesetzt ist.
fn tables() {
    let Ok(path) = std::env::var("WINMAC_TAFELN") else { return };
    let file = std::fs::read(path).unwrap();
    let words: Vec<u64> = file.as_chunks::<8>().0.iter().map(|w| u64::from_le_bytes(*w)).collect();
    let (xma, opus) = words[1..].split_at(words[0] as usize);
    let opus: Vec<f32> = opus[1..].iter().map(|&v| f32::from_bits(v as u32)).collect();
    assert!(xma::adopt_tables(xma) && winmac_kerne::opus::adopt_tables(&opus), "Tafeln passen nicht");
}

pub fn way(name: &str) -> Way {
    tables();
    match name {
        "alt" => Way::Old,
        "neu" => Way::New,
        "kern" => {
            Way::Library(winmac_kerne::kerne::kernels().expect("die Bibliothek (WINMAC_KERNE=1)"))
        }
        "schicht" => Way::Layer,
        _ => panic!("alt, neu, kern oder schicht"),
    }
}

enum Opus {
    Old(opus_pure::OpusDecoder),
    New(winmac_kerne::opus::OpusDecoder),
    Library(winmac_kerne::kerne::Opus),
    /// Dazu einer, in den der Stand geschrieben wird.
    Layer(winmac_kerne::kerne::OpusDecoder, winmac_kerne::kerne::OpusDecoder),
}

enum Xma {
    Here(xma::Decoder),
    Library(winmac_kerne::kerne::Xma),
    /// Dazu einer, in den der Stand geschrieben wird.
    Layer(winmac_kerne::kerne::XmaDecoder, winmac_kerne::kerne::XmaDecoder),
}

pub struct Player {
    way: Way,
    opus: Option<Opus>,
    xma: Option<Xma>,
    xma_as: (usize, u32),
    pub pcm: Vec<f32>,
    pub samples: Vec<i16>,
    pub dst: Vec<u8>,
    channels: usize,
    /// Ob Pruefsummen gerechnet werden (nicht beim Messen).
    pub digests: bool,
    /// WINMAC_ZIEL: Abstand des BCPack-Ziels von einer 64-KiB-Grenze (die Ziele des Spiels liegen meist genau darauf);
    /// sonst dort, wo der Speicher herkommt.
    target: Option<usize>,
}

pub struct Outcome {
    pub digest: u64,
    pub good: bool,
    pub nans: u64,
    /// Zahlen unterhalb der kleinsten gewoehnlichen (Unterlauf).
    pub tiny: u64,
}

struct Digest(u64);
impl Digest {
    fn add(&mut self, v: u64) {
        self.0 = (self.0 ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    }
    fn bytes(&mut self, b: &[u8]) {
        let (words, rest) = b.as_chunks::<8>();
        words.iter().for_each(|w| self.add(u64::from_le_bytes(*w)));
        rest.iter().for_each(|&v| self.add(v.into()));
        self.add(b.len() as u64);
    }
}

impl Player {
    pub fn new(way: Way) -> Player {
        Player {
            way,
            opus: None,
            xma: None,
            xma_as: (1, 48_000),
            pcm: vec![0.0; 5760 * 2],
            samples: Vec::new(),
            dst: Vec::new(),
            channels: 1,
            digests: true,
            target: std::env::var("WINMAC_ZIEL").ok().map(|v| v.parse().unwrap()),
        }
    }

    pub fn play(&mut self, job: &Job) -> Outcome {
        let mut h = Digest(0xcbf2_9ce4_8422_2325);
        let (mut good, mut nans, mut tiny) = (true, 0, 0);
        match job.kind {
            OPUS_NEW => {
                self.channels = job.a as usize;
                self.opus = Some(match self.way {
                    Way::Old => Opus::Old(opus_pure::OpusDecoder::new(48_000, self.channels).unwrap()),
                    Way::New => Opus::New(winmac_kerne::opus::OpusDecoder::new(48_000, self.channels).unwrap()),
                    Way::Library(k) => Opus::Library(winmac_kerne::kerne::Opus::new(k, 48_000, self.channels).unwrap()),
                    Way::Layer => {
                        let new = || winmac_kerne::kerne::OpusDecoder::new(48_000, self.channels).unwrap();
                        Opus::Layer(new(), new())
                    }
                });
            }
            OPUS_DECODE => {
                let frames = job.a as usize;
                let pcm = &mut self.pcm[..frames * self.channels];
                if self.digests {
                    // Was ein Aufruf nicht anfasst, muss auf allen Wegen stehen bleiben.
                    pcm.fill(7.5);
                }
                let n = match self.opus.as_mut().unwrap() {
                    Opus::Old(d) => d.decode(job.data, frames, pcm).ok(),
                    Opus::New(d) => d.decode(job.data, frames, pcm).ok(),
                    Opus::Library(d) => d.decode(job.data, frames, pcm),
                    // Jedes Paket auf einer Abschrift, abwechselnd einer neuen und einer in den Speicher der vorletzten:
                    // so geht die Schicht mit WINMAC_APU_MEMO mit Staenden um.
                    Opus::Layer(d, other) => {
                        if job.data.len() % 2 == 0 {
                            *other = d.clone();
                        } else {
                            other.clone_from(d);
                        }
                        std::mem::swap(d, other);
                        d.decode(job.data, frames, pcm).ok()
                    }
                };
                good = n.is_some();
                if self.digests {
                    h.add(n.map_or(u64::MAX, |n| n as u64));
                    // Was ein Paket hinterlaesst, das keines ist, sieht niemand an.
                    for v in pcm.iter().filter(|_| good) {
                        if v.is_nan() {
                            nans += 1;
                            h.add(0x7fc0_0000);
                        } else {
                            tiny += u64::from(v.is_subnormal());
                            h.add(v.to_bits().into());
                        }
                    }
                }
            }
            OPUS_RESET => match self.opus.as_mut().unwrap() {
                Opus::Old(d) => d.reset_state().unwrap(),
                Opus::New(d) => d.reset_state().unwrap(),
                Opus::Library(d) => d.reset(),
                Opus::Layer(d, _) => d.reset_state().unwrap(),
            },
            XMA_NEW => {
                self.xma_as = (job.a as usize, job.b);
                self.xma = Some(match self.way {
                    Way::Old => Xma::Here(xma::Decoder::with_fast(job.a as usize, job.b, false)),
                    Way::New => Xma::Here(xma::Decoder::with_fast(job.a as usize, job.b, true)),
                    Way::Library(k) => Xma::Library(winmac_kerne::kerne::Xma::new(k, job.a as usize, job.b).unwrap()),
                    Way::Layer => {
                        let new = || winmac_kerne::kerne::XmaDecoder::new(job.a as usize, job.b);
                        Xma::Layer(new(), new())
                    }
                });
            }
            XMA_DECODE => {
                self.samples.clear();
                let bits = job.a as usize | (job.b as usize) << 32;
                let why = match self.xma.as_mut().unwrap() {
                    Xma::Here(d) => d.decode(job.data, bits, &mut self.samples).err().map(|e| e.0),
                    Xma::Library(d) => d.decode(job.data, bits, &mut self.samples).err(),
                    // Jeder Rahmen auf einer Abschrift, abwechselnd einer neuen (wie die Schicht mit WINMAC_AUDIO_LOCKS=1)
                    // und einer in den Speicher der vorletzten (mit WINMAC_XMA_REUSE=1).
                    Xma::Layer(d, other) => {
                        if job.data.len() % 2 == 0 {
                            *other = d.clone();
                        } else {
                            other.clone_from(d);
                        }
                        std::mem::swap(d, other);
                        d.decode(job.data, bits, &mut self.samples).err().map(|e| e.0)
                    }
                };
                good = why.is_none();
                if self.digests {
                    h.bytes(why.unwrap_or("").as_bytes());
                    self.samples.iter().for_each(|&v| h.add(v as u16 as u64));
                    h.add(self.samples.len() as u64);
                }
            }
            XMA_FLUSH => {
                self.samples.clear();
                match self.xma.as_mut().unwrap() {
                    Xma::Here(d) => d.flush(&mut self.samples),
                    Xma::Library(d) => d.flush(&mut self.samples),
                    Xma::Layer(d, _) => d.flush(&mut self.samples),
                }
                self.samples.iter().for_each(|&v| h.add(v as u16 as u64));
                h.add(self.samples.len() as u64);
            }
            XMA_RESET => match self.xma.as_mut().unwrap() {
                Xma::Here(d) => d.reset(),
                Xma::Library(d) => d.reset(),
                // Die Schicht setzt nie zurueck, sie nimmt einen neuen.
                Xma::Layer(d, other) => {
                    let idle = std::mem::replace(d, other.clone());
                    *d = winmac_kerne::kerne::XmaDecoder::new_in(self.xma_as.0, self.xma_as.1, Some(idle));
                }
            },
            BCPACK => {
                let len = job.b as usize;
                self.dst.resize(len + self.target.map_or(0, |k| (64 << 10) + k), 0);
                if self.digests {
                    self.dst.fill(0xa5);
                }
                let from = self.target.map_or(0, |k| self.dst.as_ptr().align_offset(64 << 10) + k);
                let dst = &mut self.dst[from..from + len];
                good = match self.way {
                    Way::Old => bcpack::decode(job.a as u8, job.data, dst, bcpack::native_tables()).is_ok(),
                    Way::New => bcpack::decode_wide(job.a as u8, job.data, dst, bcpack::native_tables()).is_ok(),
                    Way::Library(k) => k.bc_unpack(job.a as u8, job.data, dst).is_ok(),
                    Way::Layer => winmac_kerne::kerne::bcpack_decode(job.a as u8, job.data, dst, bcpack::native_tables()).is_ok(),
                };
                // Misslingt es, nimmt der Aufrufer die heutige Fassung: dann zaehlt nur, dass beide misslingen.
                if self.digests {
                    h.add(good.into());
                    if good {
                        h.bytes(dst);
                    }
                }
            }
            SECTION => {}
            k => panic!("Auftrag {k}"),
        }
        Outcome { digest: h.0, good, nans, tiny }
    }
}
