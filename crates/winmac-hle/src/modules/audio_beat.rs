//! A stand-in for the title's sound threads, to count gaps without the title
//! (`beat`, an ignored test: `--ignored --nocapture audio_beat`).
//!
//! The chain is the one measured in the title: a pacing thread that sleeps
//! two milliseconds at a time and wakes the mixer while there is room, a
//! mixer that makes blocks of 256 frames, and an output thread the endpoint
//! asks for 480 frames every 10 ms, all three time critical. The mixer calls
//! our decoders as the title does (150 Opus streams with two commands each,
//! 32 XMA voices read two blocks at a time, eleven convolutions every fourth
//! block) and spends a set share of each block on work of its own. Threads
//! at the priorities of the title's others keep every core busy meanwhile.
//!
//! A period the output finds too few frames for is a gap one would hear, and
//! so is one the endpoint's clock never asks for. The switches under test are
//! the modules' own (`WINMAC_SLEEP_DIRECT` and so on), so each set of them
//! needs a process of its own.

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use opus_pure::{Application, OpusEncoder};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, INFINITE, SetEvent, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_TIME_CRITICAL, WaitForSingleObject,
};

use super::{apu, audio, dsp, sleep_direct};

const BLOCK: i64 = 256;
const PERIOD: i64 = 480;
const BLOCK_US: f64 = 5333.3;

fn setting(name: &str, default: f64) -> f64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn set_priority(priority: i32) {
    // SAFETY: the calling thread's own priority.
    unsafe { SetThreadPriority(GetCurrentThread(), priority) };
}

/// Arithmetic that takes the same number of instructions every time.
fn work(units: u64) -> f32 {
    let mut x = [1.0f32, 1.1, 1.2, 1.3];
    for i in 0..units * 64 {
        let k = (i & 7) as f32 * 1e-6;
        for v in &mut x {
            *v = *v * 0.999_9 + k;
        }
    }
    std::hint::black_box(x.iter().sum())
}

/// Units of [`work`] in a millisecond of this thread's, at its best.
fn units_per_ms() -> f64 {
    let mut best = 0.0f64;
    for _ in 0..40 {
        let start = Instant::now();
        work(2000);
        best = best.max(2000.0 / (start.elapsed().as_secs_f64() * 1e3));
    }
    best
}

struct Random(u64);

impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below.max(1)
    }
}

/// What the threads share.
struct Beat {
    stop: AtomicBool,
    counting: AtomicBool,
    /// Frames the mixer made and the output did not take yet, and room for.
    frames: AtomicI64,
    capacity: i64,
    wake: usize,
    tick: usize,
    blocks: AtomicU64,
    /// Periods the endpoint asked for, those with too few frames, and all
    /// frames it got.
    periods: AtomicU64,
    gaps: AtomicU64,
    played: AtomicU64,
    longest_gap: AtomicU64,
    late_opus: AtomicU64,
    late_xma: AtomicU64,
    late_dsp: AtomicU64,
    mixing_us: AtomicU64,
}

impl Beat {
    fn count(&self, counter: &AtomicU64, n: u64) {
        if self.counting.load(Relaxed) {
            counter.fetch_add(n, Relaxed);
        }
    }
}

fn event() -> usize {
    // SAFETY: an unnamed auto-reset event.
    (unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) }) as usize
}

// The structures titles pass, as the modules read them.

#[repr(C)]
struct ConnectIn([u32; 6]);

#[repr(C)]
struct ConnectOut {
    memory: *mut u8,
    event: usize,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Id {
    kind: u32,
    stream: u32,
    sequence: u32,
    options: u32,
    context: u64,
}

#[repr(C, packed)]
struct Activate {
    id: Id,
    channels: u32,
    init_length: u32,
    init: *const c_void,
    start_pitch: f32,
    processing_length: u32,
    processing: *mut c_void,
}

#[repr(C, packed)]
struct Process {
    id: Id,
    pitch_ramp: f32,
    target_pitch: f32,
    first_frame: u32,
    frame_count: u32,
    input_length: u32,
    input: *const u8,
    output_length: u32,
    output: *mut u8,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Done {
    id: Id,
    rest: [u8; 0x50 - 24],
}

/// The Opus side: `streams` of them, each with up to two packets of 20 ms in
/// work or waiting to be played.
struct Opus {
    connection: *mut apu::Connection,
    memory: *mut u8,
    lengths: Vec<usize>,
    /// Decoded frames not played yet, and commands without a result.
    have: Vec<i64>,
    queued: Vec<u32>,
    sequence: u32,
}

const PACKET_ROOM: usize = 1500;
const PCM_ROOM: usize = 960 * 4;

impl Opus {
    fn new(streams: usize) -> Self {
        let packets = 25;
        let memory = packets * PACKET_ROOM + streams * 2 * PCM_ROOM + 4096;
        let input = ConnectIn([1, 256, 2, memory as u32, 0, 1]);
        let mut output = ConnectOut { memory: std::ptr::null_mut(), event: 0 };
        let mut connection = std::ptr::null_mut();
        let hr = apu::XApuConnect((&raw const input).cast(), (&raw mut output).cast(), &mut connection);
        assert_eq!(hr, 0);
        // A second of noise over a tone, in packets of 20 ms.
        let mut random = Random(77);
        let mut encoder = OpusEncoder::new(48_000, 1, Application::Audio).unwrap();
        let mut lengths = Vec::new();
        for p in 0..packets {
            let pcm: Vec<f32> = (0..960)
                .map(|i| {
                    let t = (p * 960 + i) as f32 / 48_000.0;
                    (t * 440.0 * std::f32::consts::TAU).sin() * 0.3 + random.next(1000) as f32 / 4000.0 - 0.125
                })
                .collect();
            let mut packet = [0u8; PACKET_ROOM];
            let n = encoder.encode(&pcm, 960, &mut packet).unwrap();
            // SAFETY: the connection's memory holds them all.
            unsafe { std::ptr::copy_nonoverlapping(packet.as_ptr(), output.memory.add(p * PACKET_ROOM), n) };
            lengths.push(n);
        }
        let mut opus = Self {
            connection,
            memory: output.memory,
            lengths,
            have: vec![960; streams],
            queued: vec![0; streams],
            sequence: 0,
        };
        for stream in 0..streams {
            let activate = Activate {
                id: opus.id(1, stream),
                channels: 1,
                init_length: 0,
                init: std::ptr::null(),
                start_pitch: 1.0,
                processing_length: 0,
                processing: std::ptr::null_mut(),
            };
            assert_eq!(apu::XApuEnqueueCommand(connection, (&raw const activate).cast(), std::ptr::null_mut()), 0);
            // Streams start at different times.
            opus.have[stream] = 960 + (stream as i64 * 37) % 960;
            opus.queued[stream] += 1;
        }
        opus
    }

    fn id(&mut self, kind: u32, stream: usize) -> Id {
        self.sequence += 1;
        Id { kind, stream: stream as u32, sequence: self.sequence, options: 0, context: 0 }
    }

    /// One block: takes what is decoded, plays 256 frames of each stream and
    /// asks for the packets that are missing then. Returns how many streams
    /// had too little.
    fn block(&mut self) -> u64 {
        apu::XApuGetResultCount(self.connection, std::ptr::null_mut());
        let mut done = std::mem::MaybeUninit::<Done>::uninit();
        while apu::XApuDequeueResult(self.connection, done.as_mut_ptr().cast()) == 0 {
            // SAFETY: written by the call that returned success.
            let id = unsafe { done.assume_init() }.id;
            self.queued[id.stream as usize] -= 1;
            if id.kind == 3 {
                self.have[id.stream as usize] += 960;
            }
        }
        let mut late = 0;
        for stream in 0..self.have.len() {
            self.have[stream] -= BLOCK;
            if self.have[stream] < 0 {
                self.have[stream] = 0;
                late += 1;
            }
            if self.queued[stream] < 2 && self.have[stream] + i64::from(self.queued[stream]) * 960 < 2 * 960 {
                let id = self.id(3, stream);
                let packet = self.sequence as usize % self.lengths.len();
                let half = self.sequence as usize % 2;
                let process = Process {
                    id,
                    pitch_ramp: 0.0,
                    target_pitch: 1.0,
                    first_frame: 0,
                    frame_count: 960,
                    input_length: self.lengths[packet] as u32,
                    // SAFETY: inside the connection's memory.
                    input: unsafe { self.memory.add(packet * PACKET_ROOM) },
                    output_length: PCM_ROOM as u32,
                    // SAFETY: as above.
                    output: unsafe {
                        self.memory.add(self.lengths.len() * PACKET_ROOM + (stream * 2 + half) * PCM_ROOM)
                    },
                };
                if apu::XApuEnqueueCommand(self.connection, (&raw const process).cast(), std::ptr::null_mut()) == 0 {
                    self.queued[stream] += 1;
                }
            }
        }
        late
    }
}

/// XMA voices that loop forever, each with a ring of `ring` blocks.
struct Xma {
    acp: *mut audio::Acp,
    contexts: *mut u32,
    voices: u32,
    ring: u32,
}

impl Xma {
    fn new(voices: u32, ring: u32) -> Self {
        #[repr(C, packed)]
        struct Contexts {
            counts: [u32; 6],
            arrays: [*mut c_void; 6],
            apu: [u32; 6],
        }
        let mut request = Contexts { counts: [0, 0, 0, 0, 512, 0], arrays: [std::ptr::null_mut(); 6], apu: [0; 6] };
        assert_eq!(audio::AcpHalAllocateShapeContexts((&raw mut request).cast()), 0);
        let contexts = request.arrays[4].cast::<u32>();
        let mut acp = std::ptr::null_mut();
        assert_eq!(audio::AcpHalCreate(&mut acp), 0);
        let xma = Self { acp, contexts, voices, ring };
        let connect: extern "system" fn(*mut audio::Acp, u32, u32) -> i32 = xma.method(0);
        assert_eq!(connect(acp, 0x1000, 0x1000), 0);
        // Six frames of noise over two packets, and the bit each begins at.
        const BITS: usize = 5000;
        const PAYLOAD: usize = audio::PACKET * 8 - 32;
        let begins = |frame: u32| {
            let at = frame as usize * BITS;
            (at / PAYLOAD * (PAYLOAD + 32) + 32 + at % PAYLOAD) as u32
        };
        for voice in 0..voices {
            let stream = audio::noise_stream(voice * 7 + 1, 6, BITS);
            let (mut input, mut input_apu) = (std::ptr::null_mut(), 0);
            assert_eq!(audio::ApuAlloc(&mut input, &mut input_apu, stream.len() as u32, 0x800, 1), 0);
            // SAFETY: just allocated with this length.
            unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), input.cast(), stream.len()) };
            let (mut output, mut output_apu) = (std::ptr::null_mut(), 0);
            assert_eq!(audio::ApuAlloc(&mut output, &mut output_apu, ring * 256, 0x100, 2), 0);
            for (word, value) in [
                (0, 2 | 255 << 12 | 1 << 20 | ring << 22),
                (1, 1 << 31 | 3 << 27 | 3 << 12),
                (2, begins(voice % 6)),
                (3, begins(0)),
                (4, begins(5)),
                (5, input_apu),
                (7, output_apu),
                (9, 0),
            ] {
                xma.set(voice, word, value);
            }
            xma.submit(5, &[voice]);
        }
        xma
    }

    fn method<F: Copy>(&self, number: usize) -> F {
        // SAFETY: the object starts with its method table; `F` is the
        // method's type, a function pointer.
        unsafe { (*self.acp.cast::<*const usize>()).add(number).cast::<F>().read() }
    }

    fn set(&self, voice: u32, word: usize, value: u32) {
        // SAFETY: inside the context array.
        unsafe { self.contexts.add(voice as usize * 16 + word).write_volatile(value) };
    }

    fn get(&self, voice: u32, word: usize) -> u32 {
        // SAFETY: as above.
        unsafe { self.contexts.add(voice as usize * 16 + word).read_volatile() }
    }

    fn submit(&self, command: u32, words: &[u32]) {
        type Submit = extern "system" fn(*mut audio::Acp, u32, u64, u32, *const c_void, u32) -> i32;
        let submit: Submit = self.method(2);
        assert_eq!(submit(self.acp, command, 0, u32::MAX, words.as_ptr().cast(), 0), 0);
    }

    /// One block of the mixer's: two blocks of every voice. Returns how many
    /// voices had fewer.
    fn block(&self) -> u64 {
        let mut late = 0;
        for voice in 0..self.voices {
            let (write, read) = (self.get(voice, 0) >> 27, self.get(voice, 9) & 31);
            let full = self.get(voice, 1) >> 31 == 0;
            let ready = match (write + self.ring - read) % self.ring {
                0 if full => self.ring,
                n => n,
            };
            late += u64::from(ready < 2);
            if ready > 0 {
                self.submit(18, &[voice, ready.min(2)]);
            }
        }
        late
    }
}

/// Reverbs of 0.4 seconds.
struct Dsp {
    streams: Vec<(*mut dsp::Stream, *const u32, u32)>,
    input: Vec<f32>,
    output: Vec<f32>,
    _memory: Vec<u8>,
}

impl Dsp {
    fn new(streams: usize) -> Self {
        #[repr(C, packed)]
        struct Desc {
            kind: u32,
            options: u32,
            frames: u32,
            channels: u32,
            ir_floats: u32,
            ir: *const f32,
        }
        let mut memory = vec![0u8; 0x10_0000];
        let mut connection = std::ptr::null_mut();
        let base = memory.as_mut_ptr().cast();
        assert_eq!(dsp::XDspConnectWithMaximumStreamLimit(base, 0x10_0000, 24, 0x80, 1, &mut connection), 0);
        let mut random = Random(5);
        let ir: Vec<f32> = (0..19 * 2048).map(|_| random.next(2000) as f32 / 1000.0 - 1.0).collect();
        let desc = Desc { kind: 1, options: 0, frames: 1024, channels: 1, ir_floats: ir.len() as u32, ir: ir.as_ptr() };
        let streams = (0..streams)
            .map(|_| {
                let (mut status, mut stream) = (std::ptr::null(), std::ptr::null_mut());
                assert_eq!(dsp::XDspActivate(connection, (&raw const desc).cast(), &mut status, &mut stream), 0);
                (stream, status.cast::<u32>(), 0)
            })
            .collect::<Vec<_>>();
        Self {
            input: (0..1024).map(|_| random.next(2000) as f32 / 1000.0 - 1.0).collect(),
            output: vec![0.0; streams.len() * 1024],
            streams,
            _memory: memory,
        }
    }

    /// Checks the last blocks and hands over the next. Returns how many were
    /// not done.
    fn block(&mut self) -> u64 {
        #[repr(C)]
        struct Command {
            gains: [f32; 2],
            input: *const f32,
            output: *mut f32,
            reserved: u64,
        }
        let mut late = 0;
        for (i, (stream, status, ticket)) in self.streams.iter_mut().enumerate() {
            // SAFETY: the stream's status block; its second word is the
            // ticket of the last command done.
            late += u64::from(unsafe { status.add(1).read_volatile() } != *ticket);
            let command = Command {
                gains: [1.0, 1.0],
                input: self.input.as_ptr(),
                // SAFETY: each stream's own block of the output.
                output: unsafe { self.output.as_mut_ptr().add(i * 1024) },
                reserved: 0,
            };
            assert_eq!(dsp::XDspSubmitCommand(*stream, (&raw const command).cast(), ticket), 0);
        }
        late
    }
}

fn mixer(beat: &Beat, share: f64, streams: usize, voices: u32, ring: u32, reverbs: usize) {
    set_priority(THREAD_PRIORITY_TIME_CRITICAL);
    let units = (units_per_ms() * share * BLOCK_US / 1000.0) as u64;
    let mut opus = Opus::new(streams);
    let xma = Xma::new(voices, ring);
    let mut dsp = Dsp::new(reverbs);
    let mut last: Option<Instant> = None;
    let mut number = 0u64;
    while !beat.stop.load(Relaxed) {
        // SAFETY: the beat's own event.
        unsafe { WaitForSingleObject(beat.wake as _, 100) };
        while beat.capacity - beat.frames.load(Relaxed) >= BLOCK && !beat.stop.load(Relaxed) {
            let start = Instant::now();
            if let Some(last) = last.replace(start)
                && beat.counting.load(Relaxed)
            {
                beat.longest_gap.fetch_max((start - last).as_micros() as u64, Relaxed);
            }
            beat.count(&beat.late_opus, opus.block());
            beat.count(&beat.late_xma, xma.block());
            number += 1;
            if number.is_multiple_of(4) {
                beat.count(&beat.late_dsp, dsp.block());
            }
            work(units);
            beat.count(&beat.mixing_us, start.elapsed().as_micros() as u64);
            beat.count(&beat.blocks, 1);
            beat.frames.fetch_add(BLOCK, Relaxed);
        }
    }
}

fn pacer(beat: &Beat) {
    set_priority(THREAD_PRIORITY_TIME_CRITICAL);
    while !beat.stop.load(Relaxed) {
        sleep_direct::sleep(2);
        if beat.capacity - beat.frames.load(Relaxed) >= BLOCK {
            // SAFETY: the beat's own event.
            unsafe { SetEvent(beat.wake as _) };
        }
    }
}

fn output(beat: &Beat) {
    set_priority(THREAD_PRIORITY_TIME_CRITICAL);
    while !beat.stop.load(Relaxed) {
        // SAFETY: the beat's own event.
        unsafe { WaitForSingleObject(beat.tick as _, INFINITE) };
        // Where there are too few, the rest of the period is silent, and
        // that time is gone.
        let have = beat.frames.load(Relaxed).min(PERIOD);
        beat.frames.fetch_sub(have, Relaxed);
        beat.count(&beat.periods, 1);
        beat.count(&beat.gaps, u64::from(have < PERIOD));
        beat.count(&beat.played, have as u64);
    }
}

/// Keeps a core busy for `duty` percent of the time, a few milliseconds on
/// end, at the priority of one of the title's other threads.
fn busy(beat: &Beat, priority: i32, seed: u64, duty: u64, units: f64) {
    set_priority(priority);
    let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ (seed + 1) << 20);
    while !beat.stop.load(Relaxed) {
        let us = 500 + random.next(6000);
        work((units * us as f64 / 1000.0) as u64);
        let rest = us * (100 - duty) / duty.max(1);
        if rest > 0 {
            std::thread::sleep(Duration::from_micros(rest));
        }
    }
}

#[test]
#[ignore = "takes every core for some seconds and counts the gaps in a made-up mix"]
fn beat() {
    let seconds = setting("BEAT_SECONDS", 10.0);
    let share = setting("BEAT_MIXER", 0.6);
    let duty = setting("BEAT_DUTY", 90.0) as u64;
    let (highest, above, normal) = (
        setting("BEAT_HIGHEST", 13.0) as u64,
        setting("BEAT_ABOVE", 2.0) as u64,
        setting("BEAT_NORMAL", 8.0) as u64,
    );
    let beat = Arc::new(Beat {
        stop: AtomicBool::new(false),
        counting: AtomicBool::new(false),
        frames: AtomicI64::new(0),
        capacity: setting("BEAT_BLOCKS", 3.0) as i64 * BLOCK,
        wake: event(),
        tick: event(),
        blocks: AtomicU64::new(0),
        periods: AtomicU64::new(0),
        gaps: AtomicU64::new(0),
        played: AtomicU64::new(0),
        longest_gap: AtomicU64::new(0),
        late_opus: AtomicU64::new(0),
        late_xma: AtomicU64::new(0),
        late_dsp: AtomicU64::new(0),
        mixing_us: AtomicU64::new(0),
    });
    let units = units_per_ms();
    let mut threads = Vec::new();
    let mut start = |name: String, run: Box<dyn FnOnce(&Beat) + Send>| {
        let beat = Arc::clone(&beat);
        threads.push(std::thread::Builder::new().name(name).spawn(move || run(&beat)).unwrap());
    };
    let (streams, voices, ring, reverbs) = (
        setting("BEAT_OPUS", 150.0) as usize,
        setting("BEAT_XMA", 32.0) as u32,
        setting("BEAT_RING", 4.0) as u32,
        setting("BEAT_DSP", 11.0) as usize,
    );
    start("beat mixer".into(), Box::new(move |b| mixer(b, share, streams, voices, ring, reverbs)));
    std::thread::sleep(Duration::from_millis(400));
    start("beat pacer".into(), Box::new(pacer));
    start("beat output".into(), Box::new(output));
    // Our own silent endpoint asks for the periods.
    let clock = audio::silent::ask_every_period(beat.tick);
    for (priority, count) in
        [(THREAD_PRIORITY_HIGHEST, highest), (THREAD_PRIORITY_ABOVE_NORMAL, above), (THREAD_PRIORITY_NORMAL, normal)]
    {
        for i in 0..count {
            let seed = i + (priority as u64) * 100;
            start(format!("beat busy {priority}.{i}"), Box::new(move |b| busy(b, priority, seed, duty, units)));
        }
    }
    std::thread::sleep(Duration::from_millis(1500));
    beat.counting.store(true, Relaxed);
    let began = Instant::now();
    std::thread::sleep(Duration::from_secs_f64(seconds));
    beat.counting.store(false, Relaxed);
    let took = began.elapsed().as_secs_f64();
    beat.stop.store(true, Relaxed);
    for thread in threads {
        let _ = thread.join();
    }
    drop(clock);
    let blocks = beat.blocks.load(Relaxed);
    // Milliseconds of every second that stayed silent.
    let missing = 1000.0 - beat.played.load(Relaxed) as f64 / 48.0 / took;
    let lost = took * 100.0 - beat.periods.load(Relaxed) as f64;
    println!(
        "beat {}: {took:.1} s, silent {missing:.1} ms/s (periods short {}, not asked for {lost:.0}), {:.1} blocks/s, longest pause {:.1} ms, mixing {:.2} ms a block, late opus {} xma {} dsp {}",
        std::env::var("BEAT_NAME").unwrap_or_default(),
        beat.gaps.load(Relaxed),
        blocks as f64 / took,
        beat.longest_gap.load(Relaxed) as f64 / 1e3,
        beat.mixing_us.load(Relaxed) as f64 / 1e3 / blocks.max(1) as f64,
        beat.late_opus.load(Relaxed),
        beat.late_xma.load(Relaxed),
        beat.late_dsp.load(Relaxed),
    );
}
