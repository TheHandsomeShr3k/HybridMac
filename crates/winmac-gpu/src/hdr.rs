//! mac (`WINMAC_HDR=1`, off unless set): HDR output on the native Metal
//! backend.
//!
//! The title asks once at its start whether the display shows HDR
//! (`XDisplayTryEnableHdrMode`, `winmac_hle::modules::display`). Without the
//! switch it hears no, as it always did. With it the bridge answers
//! ([`enable`]): it knows the screen the game's window is on and what frame
//! generation does, and names the brightest the title may draw. It also holds
//! the rest: the window's layer, the one fitting to the screen and the blending
//! of the interface in light (tools/metal/bridge/hdr.h).
//!
//! What is left here is which of the title's planes hold PQ codes ([`marks`]).
//! No title says so in a way that is documented for us, so it follows from two
//! things together: the title heard yes, and the plane has 10 bits a colour. A
//! plane of 8 bits is an SDR one, as all of them are without HDR. The first
//! planes of each kind are described in the log, with the numbers the title
//! hands over beside them.
//!
//! The rules are plain std, so their tests run everywhere.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// The title was told yes. It stays so: a later no only means that it may go
/// back to SDR, which its planes then show.
static TOLD: AtomicBool = AtomicBool::new(false);

/// Whether the switch is on.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_HDR"))
}

/// Whether the title draws HDR as far as it was told.
pub fn told() -> bool {
    TOLD.load(Ordering::Relaxed)
}

/// What the display shows, in nits, for a title that asks for HDR: the
/// darkest, the brightest, and the brightest over the whole of it. The first is
/// the usual value of the public documentation of `XDisplayHdrModeInfo`, which
/// also has the last two alike. `None`: SDR, as without the switch.
pub fn enable() -> Option<[f32; 3]> {
    if !on() {
        return None;
    }
    #[cfg(windows)]
    let peak = if crate::metal::on() {
        crate::metal::metal().and_then(|m| m.hdr_peak())
    } else {
        None
    };
    #[cfg(not(windows))]
    let peak: Option<u64> = None;
    let peak = peak? as f32;
    TOLD.store(true, Ordering::Relaxed);
    Some([0.01, peak, peak])
}

/// Which planes hold PQ codes, for the bridge: 1 the picture, 2 the interface
/// over it. `picture` and `interface` are their formats.
fn marks(told: bool, picture: Option<u32>, interface: Option<u32>) -> u64 {
    // R10G10B10A2, typeless and UNORM.
    let pq = |format: Option<u32>| told && matches!(format, Some(23 | 24));
    u64::from(pq(picture)) | u64::from(pq(interface)) << 1
}

/// The numbers of `bytes` that are not 0, each with its place.
#[cfg(any(windows, test))]
fn numbers(bytes: &[u8]) -> String {
    let words = bytes.as_chunks::<4>().0.iter().enumerate();
    let all: Vec<String> = words
        .map(|(i, w)| (i * 4, u32::from_le_bytes(*w)))
        .filter(|&(_, v)| v != 0)
        .map(|(at, v)| format!("{at:#x}={v:#x}"))
        .collect();
    all.join(" ")
}

/// [`marks`] of the two planes of a present, and a line in the log whenever
/// they change. `described` is where the title describes its planes.
#[cfg(windows)]
pub(crate) fn planes(
    frame: u64,
    count: u32,
    described: *const u8,
    picture: Option<crate::object::This>,
    interface: Option<crate::object::This>,
) -> u64 {
    use std::sync::Mutex;
    type Kind = Option<(u64, u32, u32)>;
    static LAST: Mutex<(u32, Option<[Kind; 2]>)> = Mutex::new((0, None));
    let kinds = [picture, interface].map(|p| p.and_then(crate::resource::texture_kind));
    let format = |k: Kind| k.map(|(_, _, format)| format);
    let marks = marks(told(), format(kinds[0]), format(kinds[1]));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.1 != Some(kinds) && last.0 < 24 {
        *last = (last.0 + 1, Some(kinds));
        let mut bytes = [0u8; 512];
        let read = [512, 256, 128, 64]
            .into_iter()
            .find(|&n| crate::host::read_into(described, &mut bytes[..n]))
            .unwrap_or(0);
        // Under this name every level of the starter's log has it.
        tracing::info!(
            target: "winmac_gpu::metal",
            frame,
            told = told(),
            planes = count,
            picture = ?kinds[0],
            interface = ?kinds[1],
            picture_is = if marks & 1 != 0 { "PQ" } else { "SDR" },
            interface_is = if marks & 2 != 0 { "PQ" } else { "SDR" },
            described = numbers(&bytes[..read]),
            "HDR: the title's planes as (width, height, DXGI format), and how it describes them (place=number)"
        );
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_title_that_heard_yes_and_draws_in_10_bits_has_pq_planes() {
        const TEN: Option<u32> = Some(24);
        const EIGHT: Option<u32> = Some(28);
        assert_eq!(marks(true, TEN, EIGHT), 1);
        assert_eq!(marks(true, TEN, TEN), 3);
        assert_eq!(marks(true, Some(23), None), 1);
        // The title stays with SDR, or shows a film or a menu in it.
        for picture in [EIGHT, Some(87), Some(10), None] {
            assert_eq!(marks(true, picture, EIGHT), 0);
        }
        // Without a yes nothing the title shows changes anything.
        for picture in [TEN, EIGHT, None] {
            assert_eq!(marks(false, picture, TEN), 0);
        }
    }

    #[test]
    fn off_unless_asked_for() {
        assert_eq!(enable(), None);
        assert!(!told());
    }

    #[test]
    fn a_description_is_told_by_its_numbers() {
        let mut bytes = [0u8; 18];
        bytes[4] = 12;
        bytes[13] = 1;
        bytes[16] = 9;
        assert_eq!(numbers(&bytes), "0x4=0xc 0xc=0x100");
        assert_eq!(numbers(&[]), "");
    }
}
