//! macOS port, diagnostics (`WINMAC_SILENT_WAV=<folder>`; off unless set):
//! what the title plays through the silent endpoint, in a file to listen to
//! afterwards (`ton-<seconds since 1970>-<stream>.wav`, 16-bit stereo). With
//! `WINMAC_SILENT_WAV=1` it goes where the frame shots go
//! (`WINMAC_METAL_FRAME_SHOTS`).
//!
//! The file is what a device would have played, not only what the title
//! wrote: a device goes on when the next period is not there yet, so a period
//! that comes later than the buffered sound lasts leaves a silence as long as
//! it was late. The title's output thread hands each period over and never
//! waits for the disk.

#![cfg_attr(not(windows), allow(dead_code))]

use std::fs::File;
use std::io::{BufWriter, Result, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const RATE: u32 = 48_000;
const PERIOD: Duration = Duration::from_millis(10);
/// Sound a device has in store when it starts, and what it waits for beyond
/// the period it lacked once it ran dry.
const STORE: Duration = Duration::from_millis(20);
const REFILL: Duration = Duration::from_millis(5);
/// Half an hour, 345 MB: a recording nobody stops ends.
const LONGEST: u32 = RATE * 1800;
const HEADER: usize = 44;

pub(super) struct Recorder {
    /// Frames of silence, then a period's samples, left and right in turn.
    periods: mpsc::Sender<(u32, Vec<i16>)>,
    due: Option<Instant>,
}

impl Recorder {
    /// Starts a recording where the switch asks for one.
    pub(super) fn start() -> Option<Self> {
        let folder = folder(
            &std::env::var("WINMAC_SILENT_WAV").ok()?,
            std::env::var("WINMAC_METAL_FRAME_SHOTS").ok(),
        )?;
        // A title may have more than one stream.
        static STREAMS: AtomicU32 = AtomicU32::new(0);
        let since = std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
        let path = folder.join(format!("ton-{since}-{}.wav", STREAMS.fetch_add(1, Ordering::Relaxed)));
        let file = match std::fs::create_dir_all(&folder).and_then(|()| File::create(&path)) {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!(path = %path.display(), %e, "the silent endpoint's sound is not recorded");
                return None;
            }
        };
        tracing::info!(path = %path.display(), "the silent endpoint's sound is recorded");
        let (periods, received) = mpsc::channel();
        std::thread::Builder::new()
            .name("winmac silent wav".into())
            .spawn(move || {
                if let Err(e) = write(file, received) {
                    tracing::warn!(%e, "the recording of the silent endpoint's sound ended");
                }
            })
            .ok()?;
        Some(Self { periods, due: None })
    }

    /// The title delivered a period at `now`.
    pub(super) fn period(&mut self, now: Instant, samples: Vec<i16>) {
        let (silence, due) = play(self.due, now);
        self.due = Some(due);
        let _ = self.periods.send((silence, samples));
    }
}

/// `/tmp/x` is the host's path; under Wine it is on drive Z.
fn folder(value: &str, shots: Option<String>) -> Option<PathBuf> {
    match value.trim() {
        "" | "0" => None,
        "1" => folder(&shots.filter(|s| s.trim() != "1")?, None),
        v if cfg!(windows) && v.starts_with('/') => Some(PathBuf::from(format!("Z:{v}"))),
        v => Some(PathBuf::from(v)),
    }
}

/// How many silent frames a device plays before a period that comes at `now`,
/// when the sound it has lasts until `due`, and until when it lasts then.
fn play(due: Option<Instant>, now: Instant) -> (u32, Instant) {
    match due {
        None => (0, now + STORE),
        Some(due) if due < now => {
            let silence = now - due + REFILL;
            ((silence.as_secs_f64() * f64::from(RATE)) as u32, now + PERIOD + REFILL)
        }
        Some(due) => (0, due + PERIOD),
    }
}

/// Adds an object's samples to a stereo period with a gain for each side.
pub(super) fn mix(period: &mut [f32], samples: impl Iterator<Item = f32>, (left, right): (f32, f32)) {
    for (frame, x) in period.as_chunks_mut::<2>().0.iter_mut().zip(samples) {
        frame[0] += x * left;
        frame[1] += x * right;
    }
}

pub(super) fn to_pcm(period: &[f32]) -> Vec<i16> {
    period.iter().map(|x| (x.clamp(-1.0, 1.0) * 32_767.0) as i16).collect()
}

fn header(frames: u32) -> [u8; HEADER] {
    let mut h = [0u8; HEADER];
    let data = frames * 4;
    let mut put = |at: usize, bytes: &[u8]| h[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"RIFF");
    put(4, &(data + 36).to_le_bytes());
    put(8, b"WAVEfmt ");
    put(16, &16u32.to_le_bytes());
    put(20, &1u16.to_le_bytes()); // PCM
    put(22, &2u16.to_le_bytes()); // channels
    put(24, &RATE.to_le_bytes());
    put(28, &(RATE * 4).to_le_bytes());
    put(32, &4u16.to_le_bytes()); // bytes a frame
    put(34, &16u16.to_le_bytes()); // bits a sample
    put(36, b"data");
    put(40, &data.to_le_bytes());
    h
}

/// Writes periods until nobody sends more. The header is right about once a
/// second, so that a title that is ended leaves a file that plays.
fn write<F: Write + Seek>(file: F, periods: mpsc::Receiver<(u32, Vec<i16>)>) -> Result<()> {
    let mut out = BufWriter::with_capacity(1 << 16, file);
    out.write_all(&header(0))?;
    let (mut frames, mut said) = (0u32, 0u32);
    let mut bytes = Vec::new();
    for (silence, samples) in periods {
        // A pause of the title's own (a stopped stream) is not that long.
        let silence = silence.min(RATE);
        bytes.clear();
        bytes.resize(silence as usize * 4, 0);
        bytes.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        out.write_all(&bytes)?;
        frames += silence + samples.len() as u32 / 2;
        if frames - said >= RATE {
            said = frames;
            say(&mut out, frames)?;
        }
        if frames > LONGEST {
            break;
        }
    }
    say(&mut out, frames)
}

fn say<F: Write + Seek>(out: &mut BufWriter<F>, frames: u32) -> Result<()> {
    out.seek(SeekFrom::Start(0))?;
    out.write_all(&header(frames))?;
    out.seek(SeekFrom::End(0))?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_period_leaves_a_gap_and_an_early_one_none() {
        let start = Instant::now();
        let ms = |n: f64| Duration::from_secs_f64(n / 1000.0);
        let (silence, mut due) = play(None, start);
        assert_eq!((silence, due), (0, start + STORE));
        // Ten milliseconds apart, some late by less than what is in store.
        for i in 1..50u32 {
            let late = f64::from(i % 5) * 2.0;
            let (silence, next) = play(Some(due), start + PERIOD * i + ms(late));
            assert_eq!(silence, 0, "period {i}");
            due = next;
        }
        assert_eq!(due, start + STORE + PERIOD * 49);
        // One that comes 15 ms after the sound ran out.
        let (silence, next) = play(Some(due), due + ms(15.0));
        assert!(silence.abs_diff(20 * 48) <= 1, "{silence}");
        assert_eq!(next, due + ms(15.0) + PERIOD + REFILL);
        // The next one, on time, follows without a gap.
        assert_eq!(play(Some(next), due + ms(25.0)).0, 0);
    }

    #[test]
    fn the_file_holds_what_was_played() {
        let (send, receive) = mpsc::channel();
        send.send((0, vec![1, -1, 2, -2])).unwrap();
        send.send((3, vec![300, -300])).unwrap();
        drop(send);
        let mut file = std::io::Cursor::new(Vec::new());
        write(&mut file, receive).unwrap();
        let bytes = file.into_inner();
        assert_eq!(bytes.len(), HEADER + 6 * 4);
        assert_eq!(bytes[..HEADER], header(6));
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize, bytes.len() - 8);
        let pcm: Vec<i16> = bytes[HEADER..].as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect();
        assert_eq!(pcm, [1, -1, 2, -2, 0, 0, 0, 0, 0, 0, 300, -300]);
    }

    #[test]
    fn objects_are_mixed_with_a_gain_for_each_side() {
        let mut period = [0.0f32; 4];
        mix(&mut period, [0.5, 1.0].into_iter(), (1.0, 0.0));
        mix(&mut period, [0.5, 1.0].into_iter(), (0.5, 0.5));
        assert_eq!(period, [0.75, 0.25, 1.5, 0.5]);
        assert_eq!(to_pcm(&period), [24_575, 8_191, 32_767, 16_383]);
    }

    #[test]
    fn a_host_path_is_on_drive_z() {
        let want = Some(PathBuf::from(if cfg!(windows) { "Z:/tmp/x" } else { "/tmp/x" }));
        let shots = Some("/tmp/x".to_owned());
        assert_eq!(folder(" 0 ", shots.clone()), None);
        assert_eq!(folder("", shots.clone()), None);
        assert_eq!(folder("/tmp/x", None), want);
        assert_eq!(folder("1", shots), want);
        assert_eq!(folder("1", None), None);
    }
}
