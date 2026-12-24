//! The fork against opus-pure: every packet to both, every sample compared as
//! bits, and so are the lengths, the errors and the final range. The packets
//! are made here: encoded from made-up sound, or random bytes, which a range
//! decoder takes for a frame as readily as an encoder's.
use opus_pure::{Application, Bandwidth, OpusEncoder, RateControl};

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 20) % n as u64) as usize
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next() >> 30) as u8).collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Sound {
    Speech,
    Music,
    Clicks,
    Hiss,
}

/// `seconds` of made-up sound at 48 kHz, interleaved.
fn sound(kind: Sound, channels: usize, seconds: usize) -> Vec<f32> {
    let mut noise = Noise(0x2545_f491_4f6c_dd1d);
    let mut out = Vec::with_capacity(48_000 * seconds * channels);
    let mut click = [0f32; 2];
    for n in 0..48_000 * seconds {
        let t = n as f32 / 48_000.0;
        let (base, beat, voices) = match kind {
            Sound::Speech => (110.0 + 30.0 * (t * 2.3).sin(), t * 4.0 % 1.0, 20),
            _ => (220.0, t * 2.0 % 1.0, 12),
        };
        let mut v = 0.0f32;
        if matches!(kind, Sound::Speech | Sound::Music) {
            for k in 1..=voices {
                v += (std::f32::consts::TAU * base * k as f32 * t).sin() / k as f32;
            }
        }
        for c in 0..channels {
            let side = 1.0 + c as f32 * 0.3;
            let x = match kind {
                Sound::Speech | Sound::Music => {
                    0.18 * v * (-3.0 * beat).exp() * side + 0.02 * noise.unit() * side
                }
                Sound::Clicks => {
                    if noise.below(2400) == 0 {
                        click[c] = 0.9 * noise.unit().signum();
                    }
                    click[c] *= 0.97;
                    click[c]
                }
                Sound::Hiss => 0.3 * noise.unit() * side * if beat < 0.5 { 1.0 } else { 0.01 },
            };
            out.push(x.clamp(-1.0, 1.0));
        }
    }
    out
}

struct Setting {
    kind: Sound,
    channels: usize,
    application: Application,
    bitrate: i32,
    frame: usize,
    bandwidth: Option<Bandwidth>,
    rate: RateControl,
    fec: bool,
}

fn encode(s: &Setting, seconds: usize) -> Vec<Vec<u8>> {
    let mut encoder = OpusEncoder::new(48_000, s.channels, s.application).unwrap();
    encoder.bitrate_bps = s.bitrate;
    encoder.complexity = 5;
    encoder.rate_control = s.rate;
    encoder.force_bandwidth = s.bandwidth;
    encoder.use_inband_fec = s.fec;
    encoder.packet_loss_perc = if s.fec { 20 } else { 0 };
    let mut packets = Vec::new();
    for block in sound(s.kind, s.channels, seconds).chunks_exact(s.frame * s.channels) {
        let mut out = vec![0u8; 4000];
        let n = encoder.encode(block, s.frame, &mut out).unwrap();
        out.truncate(n);
        packets.push(out);
    }
    packets
}

/// What the encoded material covers: every layer, bandwidth and frame length
/// the encoder can be asked for, at rates from starved to generous.
fn material(seconds: usize) -> Vec<(String, usize, Vec<Vec<u8>>)> {
    let mut out = Vec::new();
    let widths = [
        None,
        Some(Bandwidth::Narrowband),
        Some(Bandwidth::Mediumband),
        Some(Bandwidth::Wideband),
        Some(Bandwidth::Superwideband),
        Some(Bandwidth::Fullband),
    ];
    let mut n = 0usize;
    for (kind, name) in [
        (Sound::Speech, "speech"),
        (Sound::Music, "music"),
        (Sound::Clicks, "clicks"),
        (Sound::Hiss, "hiss"),
    ] {
        for channels in [1, 2] {
            for (application, bitrates) in [
                (Application::Voip, [7_000, 14_000, 26_000, 40_000]),
                (Application::Audio, [12_000, 32_000, 64_000, 128_000]),
                (
                    Application::RestrictedLowDelay,
                    [16_000, 48_000, 96_000, 320_000],
                ),
            ] {
                for bitrate in bitrates {
                    n += 1;
                    let frame = [960, 480, 960, 240, 1920, 120, 2880, 960][n % 8];
                    let setting = Setting {
                        kind,
                        channels,
                        application,
                        bitrate: bitrate * channels as i32,
                        frame,
                        bandwidth: widths[n / 2 % widths.len()],
                        rate: if n % 3 == 0 {
                            RateControl::Cbr
                        } else {
                            RateControl::Vbr
                        },
                        fec: n % 5 == 0,
                    };
                    let packets = encode(&setting, seconds);
                    out.push((
                        format!("{name} {application:?} {bitrate} x{channels} frame {frame}"),
                        channels,
                        packets,
                    ));
                }
            }
        }
    }
    out
}

struct Pair {
    old: opus_pure::OpusDecoder,
    new: super::OpusDecoder,
    a: Vec<f32>,
    b: Vec<f32>,
    decoded: usize,
    refused: usize,
    loud: usize,
    unlike: usize,
}

impl Pair {
    fn new(channels: usize) -> Self {
        Self {
            old: opus_pure::OpusDecoder::new(48_000, channels).unwrap(),
            new: super::OpusDecoder::new(48_000, channels).unwrap(),
            a: vec![0.0; 5760 * channels],
            b: vec![0.0; 5760 * channels],
            decoded: 0,
            refused: 0,
            loud: 0,
            unlike: 0,
        }
    }

    /// One packet to both, and everything they say compared.
    fn feed(&mut self, packet: &[u8], frame: usize, what: &str) {
        let channels = self.new.channels();
        // What a call leaves alone has to be left alone by both.
        self.a.fill(7.5);
        self.b.fill(7.5);
        let old = self
            .old
            .decode(packet, frame, &mut self.a[..frame * channels]);
        let new = self
            .new
            .decode(packet, frame, &mut self.b[..frame * channels]);
        match (&old, &new) {
            (Ok(x), Ok(y)) => {
                assert_eq!(x, y, "{what}: length");
                self.decoded += 1;
            }
            (Err(x), Err(y)) => {
                assert_eq!(x.to_string(), y.to_string(), "{what}: error");
                self.refused += 1;
            }
            _ => panic!("{what}: {old:?} became {new:?}"),
        }
        assert_eq!(
            self.old.final_range(),
            self.new.final_range(),
            "{what}: final range"
        );
        let mut peak = 0f32;
        for (i, (x, y)) in self.a.iter().zip(&self.b).enumerate() {
            if x.to_bits() != y.to_bits() {
                assert!(
                    x.is_nan() && y.is_nan(),
                    "{what}: sample {i} was {x:e}, is {y:e}"
                );
                self.unlike += 1;
            }
            if x.abs() > peak && *x != 7.5 {
                peak = x.abs();
            }
        }
        self.loud += usize::from(peak > 0.001);
    }

    fn reset(&mut self) {
        self.old.reset_state().unwrap();
        self.new.reset_state().unwrap();
    }
}

#[test]
fn encoded_sound_decodes_the_same() {
    let (mut decoded, mut loud) = (0, 0);
    for (name, channels, packets) in material(1) {
        // To its own channel count and to the other one.
        for out in [channels, 3 - channels] {
            let mut pair = Pair::new(out);
            for (i, packet) in packets.iter().enumerate() {
                pair.feed(packet, 5760, &format!("{name} to {out}, packet {i}"));
            }
            assert_eq!((pair.refused, pair.unlike), (0, 0), "{name}");
            decoded += pair.decoded;
            loud += pair.loud;
        }
    }
    println!("{decoded} packets, {loud} of them loud");
    assert!(loud * 2 > decoded);
}

#[test]
fn losses_and_resets_change_nothing() {
    let mut noise = Noise(0x9e37_79b9_7f4a_7c15);
    let (mut decoded, mut refused) = (0, 0);
    for (name, channels, packets) in material(1) {
        let mut pair = Pair::new(channels);
        for (i, packet) in packets.iter().enumerate() {
            let what = format!("{name}, packet {i}");
            match noise.below(12) {
                0 => pair.feed(
                    &[],
                    [120, 240, 480, 960, 1920, 2880][noise.below(6)],
                    &format!("{what} lost"),
                ),
                1 => pair.reset(),
                2 => pair.feed(
                    &packet[..noise.below(packet.len() + 1)],
                    5760,
                    &format!("{what} cut"),
                ),
                3 => {
                    let mut bent = packet.clone();
                    for _ in 0..3 {
                        let at = noise.below(bent.len());
                        bent[at] ^= 1 << noise.below(8);
                    }
                    pair.feed(&bent, 5760, &format!("{what} bent"));
                }
                _ => {}
            }
            pair.feed(packet, 5760, &what);
        }
        decoded += pair.decoded;
        refused += pair.refused;
    }
    println!("{decoded} packets decoded, {refused} refused");
}

/// One decoder for everything in turns: what a stream leaves behind meets the
/// next one's layer, bandwidth and channel count.
#[test]
fn streams_in_turns_change_nothing() {
    let streams = material(1);
    let mut noise = Noise(0x1234_5678_9abc_def1);
    for out in [1, 2] {
        let mut pair = Pair::new(out);
        for i in 0..4000 {
            let (name, _, packets) = &streams[noise.below(streams.len())];
            let from = noise.below(packets.len());
            for packet in packets.iter().skip(from).take(1 + noise.below(4)) {
                pair.feed(packet, 5760, &format!("turn {i}: {name} to {out}"));
            }
        }
        println!(
            "to {out}: {} packets, {} loud, {} unlike",
            pair.decoded, pair.loud, pair.unlike
        );
        assert_eq!(pair.refused, 0);
    }
}

/// Random bytes behind every table of contents: one frame, two, or several,
/// short and long, which reaches what an encoder never writes.
#[test]
fn random_packets_decode_the_same() {
    let mut noise = Noise(0x0123_4567_89ab_cdef);
    for out in [1, 2] {
        for run in 0..6 {
            let mut pair = Pair::new(out);
            // A run stays with one configuration for a while, or never does.
            let mut toc = 0u8;
            let hold = [1, 1, 4, 20, 50, 200][run];
            for i in 0..4000 {
                if i % hold == 0 {
                    toc = noise.next() as u8;
                }
                let len = match noise.below(4) {
                    0 => noise.below(12),
                    1 => 10 + noise.below(60),
                    2 => 60 + noise.below(200),
                    _ => 200 + noise.below(1000),
                };
                let mut packet = vec![toc & !3 | [0, 0, 0, 0, 1, 1, 2, 3][noise.below(8)]];
                packet.extend(noise.bytes(len));
                pair.feed(
                    &packet,
                    5760,
                    &format!("run {run} to {out}, packet {i}, toc {toc:02x}, {len} bytes"),
                );
                if noise.below(200) == 0 {
                    pair.reset();
                }
            }
            println!(
                "to {out}, run {run}: {} decoded, {} refused, {} loud, {} unlike",
                pair.decoded, pair.refused, pair.loud, pair.unlike
            );
        }
    }
}

/// What it is for. `cost_of_packets --ignored --nocapture` under the title's
/// translation gives the numbers that count.
#[test]
#[ignore]
fn cost_of_packets() {
    use std::time::{Duration, Instant};
    let cases = [
        (
            "SILK, narrow, mono",
            Sound::Speech,
            1,
            Application::Voip,
            10_000,
            Some(Bandwidth::Narrowband),
        ),
        (
            "SILK, wide, mono",
            Sound::Speech,
            1,
            Application::Voip,
            20_000,
            Some(Bandwidth::Wideband),
        ),
        (
            "SILK, wide, stereo",
            Sound::Speech,
            2,
            Application::Voip,
            32_000,
            Some(Bandwidth::Wideband),
        ),
        (
            "hybrid, full, mono",
            Sound::Speech,
            1,
            Application::Voip,
            32_000,
            Some(Bandwidth::Fullband),
        ),
        (
            "CELT, mono 32",
            Sound::Music,
            1,
            Application::RestrictedLowDelay,
            32_000,
            None,
        ),
        (
            "CELT, mono 64",
            Sound::Music,
            1,
            Application::RestrictedLowDelay,
            64_000,
            None,
        ),
        (
            "CELT, mono 96",
            Sound::Music,
            1,
            Application::RestrictedLowDelay,
            96_000,
            None,
        ),
        (
            "CELT, stereo 96",
            Sound::Music,
            2,
            Application::RestrictedLowDelay,
            96_000,
            None,
        ),
        (
            "CELT, stereo 160",
            Sound::Music,
            2,
            Application::RestrictedLowDelay,
            160_000,
            None,
        ),
        (
            "CELT, clicks 64",
            Sound::Clicks,
            1,
            Application::RestrictedLowDelay,
            64_000,
            None,
        ),
    ];
    for (name, kind, channels, application, bitrate, bandwidth) in cases {
        let setting = Setting {
            kind,
            channels,
            application,
            bitrate,
            frame: 960,
            bandwidth,
            rate: RateControl::Vbr,
            fec: false,
        };
        let packets = encode(&setting, 3);
        let bytes: usize = packets.iter().map(Vec::len).sum();
        let mut pcm = vec![0f32; 5760 * channels];
        let mut low = [f64::MAX; 2];
        let mut old = opus_pure::OpusDecoder::new(48_000, channels).unwrap();
        let mut new = super::OpusDecoder::new(48_000, channels).unwrap();
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_millis(1200) {
            let t = Instant::now();
            for packet in &packets {
                std::hint::black_box(old.decode(packet, 5760, &mut pcm).unwrap());
            }
            low[0] = low[0].min(t.elapsed().as_secs_f64());
            let t = Instant::now();
            for packet in &packets {
                std::hint::black_box(new.decode(packet, 5760, &mut pcm).unwrap());
            }
            low[1] = low[1].min(t.elapsed().as_secs_f64());
        }
        let [old, new] = low.map(|s| s * 1e6 / packets.len() as f64);
        println!(
            "{name:20} {:4} bytes, toc {:02x}: {old:6.2} -> {new:6.2} us per packet ({:.2} times as fast)",
            bytes / packets.len(),
            packets[packets.len() / 2][0],
            old / new
        );
    }
}
