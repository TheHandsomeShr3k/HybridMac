// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac: `WINMAC_VIEWED_ROLL=1` (off unless set): the textures heaps view are looked through by their trackers' bits, and
//! only a part of them whole in one frame.
//!
//! [`refresh_viewed`] keeps the bit of each viewed texture's tracker beside it and passes over the texture while the write
//! watch calls the bit clean. A bit may name another tracker once its own was taken off, so a tracker taken off
//! anywhere made the next pass read every viewed texture again, under the list's write lock. While the title streams
//! that is nearly every frame, on the thread that submits, and each texture has cache lines of its own.
//!
//! Here whoever takes a tracker off says which bit went ([`gone`]), and a pass reads only the textures that kept one of
//! those. So is told when the last slot stops showing a texture ([`unshown`]): its tracker goes in the pass in which it
//! goes without the switch. What only a whole look finds (a texture the GPU wrote, levels still owed) is found in turns:
//! every pass looks at one stretch of the list whole, and all of it in a round of [`ROUND`] passes, as the sweep of every
//! eighth frame does without the switch. A texture of memory the watch cannot track is known by its entry too ([`TURN`])
//! and read when its turn for the checksum comes.
//!
//! `WINMAC_VIEWED_ROLL`: `1` as above, `2` to `64` with a round of that many passes, `check` as `1` and beside every pass
//! the whole look it saves (what it missed is counted and told), `count` nothing but the times and counts of the passes
//! as they are without the switch. `swap`, for measuring, goes as `count` and as `1` in turns of ten seconds, off, on,
//! on, off (`swap-on`: on first), and tells every change with the host's clock, as `WINMAC_FENCE_SLEEP_WECHSEL` does: one
//! run compares both. Each writes a line every 30 seconds.

use super::*;

/// Passes in which every viewed texture is looked at whole once.
const ROUND: usize = 8;
/// [`ViewedEntry::bit`] of a texture that was uploaded and whose memory the watch cannot track.
const TURN: u32 = u32::MAX - 1;
/// [`ViewedEntry::bit`] of a texture to be read in every pass.
const READ: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    Count,
    On { round: usize, check: bool },
    Swap { first: bool },
}

fn asked(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        None | Some("" | "0") => Mode::Off,
        Some("count") => Mode::Count,
        Some("check") => Mode::On { round: ROUND, check: true },
        Some("swap") => Mode::Swap { first: false },
        Some("swap-on") => Mode::Swap { first: true },
        Some(n) => match n.parse::<usize>() {
            Ok(n @ 2..=64) => Mode::On { round: n, check: false },
            _ => Mode::On { round: ROUND, check: false },
        },
    }
}

#[cfg(test)]
static TEST_MODE: AtomicU8 = AtomicU8::new(0);
#[cfg(test)]
static TEST_NOW: AtomicU64 = AtomicU64::new(0);

fn mode() -> Mode {
    #[cfg(test)]
    match TEST_MODE.load(Ordering::Relaxed) {
        1 => return Mode::Off,
        2 => return Mode::On { round: ROUND, check: false },
        3 => return Mode::Swap { first: false },
        _ => {}
    }
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = asked(std::env::var("WINMAC_VIEWED_ROLL").ok().as_deref());
        if mode != Mode::Off {
            tracing::info!(?mode, "WINMAC_VIEWED_ROLL: the viewed textures are looked through by their trackers' bits, a part of them whole");
        }
        mode
    })
}

/// Whether passes go in rounds.
pub(super) fn on() -> bool {
    match mode() {
        Mode::On { .. } => true,
        Mode::Swap { .. } => IN_ROUNDS.load(Ordering::Acquire),
        _ => false,
    }
}

/// `swap`: when its turns began (0: not yet). Held throughout a pass, so that none is under way when the way changes.
static TURNS: Mutex<u64> = Mutex::new(0);
/// `swap`: whether it is the turn of the rounds. Changes under [`TURNS`].
static IN_ROUNDS: AtomicBool = AtomicBool::new(false);

/// Whether the rounds have their turn `ns` after the start: off, on, on, off, ... ten seconds each.
fn turn(ns: u64, first: bool) -> bool {
    (((ns / 10_000_000_000 + 1) >> 1) & 1 == 1) != first
}

/// `swap`: the way of the pass that begins at `now`.
fn take_turn(first: bool, now: u64) -> std::sync::MutexGuard<'static, u64> {
    let mut since = TURNS.lock().unwrap_or_else(|e| e.into_inner());
    let begins = *since == 0;
    if begins {
        *since = now;
    }
    let rounds = turn(now.saturating_sub(*since), first);
    if begins || rounds != IN_ROUNDS.load(Ordering::Relaxed) {
        IN_ROUNDS.store(rounds, Ordering::Release);
        // The first pass out of the rounds reads every texture and writes every entry again, as after a tracker went: it
        // does not know [`TURN`].
        TRACKERS_TAKEN.fetch_add(1, Ordering::Release);
        println!("winmac viewed roll: pid {} wechsel an={} uptime {now} ns", std::process::id(), u32::from(rounds));
    }
    since
}

/// The bits of trackers taken off textures since the last pass. Told before a tracker is dropped, so before its bit can
/// be another's.
static GONE: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// The tracker `t` was taken off a texture. (Told out of the rounds' turn too: the first pass of a turn asks for all.)
pub(super) fn gone(t: &crate::watch::Tracked) {
    if matches!(mode(), Mode::On { .. } | Mode::Swap { .. }) && let Some(bit) = t.bit() {
        GONE.lock().unwrap_or_else(|e| e.into_inner()).push(bit);
    }
}

/// By trackers' bits as the watch's own (128 KiB): whose texture no slot shows any more. A mark only makes a pass read the
/// texture once: one on a bit handed on does no harm, and if one is late or lost with a bit that is handed on while a
/// pass goes through the list, the texture is found in its stretch.
static UNSHOWN: [AtomicU64; 1 << 14] = [const { AtomicU64::new(0) }; 1 << 14];

/// The last slot stopped showing `t`.
pub(super) fn unshown(t: &MetalTexture) {
    if matches!(mode(), Mode::On { .. } | Mode::Swap { .. }) {
        mark_unshown(&UNSHOWN, t);
    }
}

fn mark_unshown(marks: &[AtomicU64], t: &MetalTexture) {
    let bit = t.tracked_bit.load(Ordering::Relaxed);
    if t.tracked_state.load(Ordering::Relaxed) == 1 && let Some(word) = marks.get(bit as usize / 64) {
        // After the count of its slots: who takes the mark sees that.
        word.fetch_or(1 << (bit % 64), Ordering::Release);
    }
}

/// Whether the texture with the clean bit `bit` was marked; it is not any more.
fn take_unshown(marks: &[AtomicU64], bit: u32) -> bool {
    let Some(word) = marks.get(bit as usize / 64) else { return false };
    let mask = 1 << (bit % 64);
    word.load(Ordering::Relaxed) & mask != 0 && word.fetch_and(!mask, Ordering::AcqRel) & mask != 0
}

/// What passes keep from one to the next; a pass holds it throughout.
struct Roll {
    /// The bits gone, as the watch keeps its own: a bit each. All clear between passes.
    marks: Vec<u64>,
    /// The list below this is still to be looked at whole in this round, in stretches of `step`.
    left: usize,
    step: usize,
    /// The entries with [`TURN`].
    turns: Vec<u32>,
}

static ROLL: Mutex<Roll> = Mutex::new(Roll::new());

impl Roll {
    const fn new() -> Self {
        Self { marks: Vec::new(), left: 0, step: 0, turns: Vec::new() }
    }

    /// The stretch `[first, end)` of a list of `n` this pass looks at whole. From the end of the list down: an entry
    /// taken out has the last one put in its place, which had its turn, and new ones come at the end, read until they
    /// keep a bit. So none of the entries is passed over.
    fn stretch(&mut self, n: usize, round: usize) -> (usize, usize) {
        if self.left == 0 {
            (self.left, self.step) = (n, n.div_ceil(round).max(1));
        }
        let end = self.left.min(n);
        self.left = end.saturating_sub(self.step);
        (self.left, end)
    }
}

/// What a texture is to a pass.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Look {
    /// As it was uploaded.
    Clean,
    /// To be taken: never uploaded, never tracked, or written since.
    Take,
    /// Uploaded, and its memory cannot be tracked: its checksum has its turn.
    Turn,
    /// No slot shows it, or the GPU wrote it.
    Dead,
}

/// Reads the texture itself: what it is, and what its entry is to keep of it.
fn whole(t: &MetalTexture) -> (Look, u32) {
    if t.live_slots.load(Ordering::Relaxed) == 0 || t.gpu_written.load(Ordering::Relaxed) {
        return (Look::Dead, READ);
    }
    let tried = t.tried.load(Ordering::Relaxed) && !t.needs_mip_upload.load(Ordering::Acquire);
    match t.tracked_state.load(Ordering::Relaxed) {
        0 => (Look::Take, READ),
        1 => {
            let bit = t.tracked_bit.load(Ordering::Relaxed);
            let clean = bit != READ && crate::watch::clean_bit(Some(bit));
            (if tried && clean { Look::Clean } else { Look::Take }, if tried { bit } else { READ })
        }
        FINAL => (if tried && !t.final_stale() { Look::Clean } else { Look::Take }, READ),
        _ if tried => (Look::Turn, TURN),
        _ => (Look::Take, READ),
    }
}

/// The textures to take and those whose trackers go, from the list [`refresh_viewed`] goes through; `queued` first.
/// `sweep`: without the switch this pass would read every texture, and those no slot shows would go.
pub(super) fn pass(queued: Vec<Arc<MetalTexture>>, sweep: bool) -> (Vec<Arc<MetalTexture>>, Vec<Arc<MetalTexture>>) {
    let (round, check) = match mode() {
        Mode::On { round, check } => (round, check),
        _ => (ROUND, false),
    };
    let before = check.then(|| (would_take(&VIEWED), if sweep { would_go(&VIEWED) } else { Vec::new() }));
    let made = pass_over(&VIEWED, &ROLL, &GONE, &UNSHOWN, round, sweep, queued);
    if let Some((take, go)) = before {
        compare(&VIEWED, &take, &go, &made.0);
    }
    made
}

fn pass_over(
    list: &RwLock<Vec<ViewedEntry>>,
    roll: &Mutex<Roll>,
    gone: &Mutex<Vec<u32>>,
    unshown: &[AtomicU64],
    round: usize,
    sweep: bool,
    queued: Vec<Arc<MetalTexture>>,
) -> (Vec<Arc<MetalTexture>>, Vec<Arc<MetalTexture>>) {
    let mut roll = roll.lock().unwrap_or_else(|e| e.into_inner());
    // Before the list is read: a tracker taken off from here on is the next pass's, which finds its bit then.
    let gone = std::mem::take(&mut *gone.lock().unwrap_or_else(|e| e.into_inner()));
    let mut out = queued;
    let mut dead: Vec<usize> = Vec::new();
    let mut read = 0u64;
    let n;
    {
        let viewed = list.read().unwrap_or_else(|e| e.into_inner());
        n = viewed.len();
        let (first, end) = roll.stretch(n, round);
        let Roll { marks, turns, .. } = &mut *roll;
        turns.clear();
        for &bit in &gone {
            let word = bit as usize / 64;
            if marks.len() <= word {
                marks.resize(word + 1, 0);
            }
            marks[word] |= 1 << (bit % 64);
        }
        let marked = |bit: u32| marks.get(bit as usize / 64).is_some_and(|w| w >> (bit % 64) & 1 != 0);
        let any = !gone.is_empty();
        for part in [0..first, end..n] {
            for (i, e) in viewed[part.clone()].iter().enumerate() {
                let kept = e.bit.load(Ordering::Relaxed);
                if kept < TURN && crate::watch::clean_bit(Some(kept)) && !(any && marked(kept)) && !(sweep && take_unshown(unshown, kept)) {
                    continue;
                }
                if kept == TURN {
                    turns.push((part.start + i) as u32);
                    continue;
                }
                read += 1;
                let (look, keep) = whole(&e.tex);
                e.bit.store(keep, Ordering::Relaxed);
                match look {
                    Look::Clean => {}
                    Look::Take => out.push(e.tex.clone()),
                    Look::Turn => turns.push((part.start + i) as u32),
                    // It goes when it would without the switch, and is read in every pass until then: a slot may show
                    // it again, and the bit it had may be another's by now.
                    Look::Dead if sweep => dead.push(part.start + i),
                    Look::Dead => {}
                }
            }
        }
        let below = turns.partition_point(|&i| (i as usize) < first);
        let above = turns.len() - below;
        for (i, e) in viewed.iter().enumerate().take(end).skip(first) {
            let (look, keep) = whole(&e.tex);
            e.bit.store(keep, Ordering::Relaxed);
            match look {
                Look::Clean => {}
                Look::Take => out.push(e.tex.clone()),
                Look::Turn => turns.push(i as u32),
                Look::Dead => dead.push(i),
            }
        }
        // In the list's order, as without the switch: the turns go on by a fixed count from pass to pass, and the stretch
        // moves too. With the stretch's textures last some would hardly ever have their turn.
        turns[below..].rotate_left(above);
        read += (end - first) as u64;
        if !turns.is_empty() {
            let start = NEXT_CHECK.fetch_add(CHECKS_PER_FRAME as u64, Ordering::Relaxed) as usize;
            for k in 0..CHECKS_PER_FRAME.min(turns.len()) {
                let t = &viewed[turns[(start + k) % turns.len()] as usize].tex;
                if t.live_slots.load(Ordering::Relaxed) != 0 && !t.gpu_written.load(Ordering::Relaxed) {
                    out.push(t.clone());
                }
            }
        }
        for &bit in &gone {
            marks[bit as usize / 64] = 0;
        }
    }
    let mut detach = Vec::new();
    if !dead.is_empty() {
        // Entries come at the end of the list and go here alone, so each index still names the entry it did. From the
        // last down: what takes a freed place is the list's last entry, which had its turn in this round or stays below
        // what had.
        dead.sort_unstable();
        let mut viewed = list.write().unwrap_or_else(|e| e.into_inner());
        for &i in dead.iter().rev() {
            // A slot may show it again by now: it stays then, and is read in the next pass ([`READ`]).
            if viewed.get(i).is_none_or(|e| whole(&e.tex).0 != Look::Dead) {
                continue;
            }
            let t = viewed.swap_remove(i).tex;
            // Again, in case `add_slot` came before `listed` was cleared. (An exchange: what it stores is seen before the
            // count is read.)
            t.listed.swap(false, Ordering::SeqCst);
            if t.live_slots.load(Ordering::SeqCst) > 0 && !t.gpu_written.load(Ordering::Relaxed) {
                if !t.listed.swap(true, Ordering::AcqRel) {
                    viewed.push(ViewedEntry::new(t));
                }
            } else if t.tracked_state.load(Ordering::Relaxed) == 1 {
                detach.push(t);
            }
        }
    }
    for (count, more) in COUNTS[1].iter().zip([1, 0, n as u64, read, gone.len() as u64, out.len() as u64, dead.len() as u64]) {
        count.fetch_add(more, Ordering::Relaxed);
    }
    (out, detach)
}

/// `check`: the textures a look at every one would take now. (Not those with only levels owed: they are queued apart, and
/// without the switch found in the next sweep.)
fn would_take(list: &RwLock<Vec<ViewedEntry>>) -> Vec<usize> {
    let viewed = list.read().unwrap_or_else(|e| e.into_inner());
    let owed = |t: &MetalTexture| t.tried.load(Ordering::Relaxed) && t.needs_mip_upload.load(Ordering::Acquire);
    viewed.iter().filter(|e| !owed(&e.tex) && whole(&e.tex).0 == Look::Take).map(|e| Arc::as_ptr(&e.tex) as usize).collect()
}

/// `check`: the tracked textures no slot shows, which leave the list in a pass that reads all.
fn would_go(list: &RwLock<Vec<ViewedEntry>>) -> Vec<usize> {
    let viewed = list.read().unwrap_or_else(|e| e.into_inner());
    viewed.iter().filter(|e| goes(&e.tex)).map(|e| Arc::as_ptr(&e.tex) as usize).collect()
}

fn goes(t: &MetalTexture) -> bool {
    t.live_slots.load(Ordering::Relaxed) == 0 && t.tracked_state.load(Ordering::Relaxed) == 1
}

/// `check`: counts those of `before` that `taken` misses, those of `go` still listed, and entries that keep a bit their
/// texture no longer has.
fn compare(list: &RwLock<Vec<ViewedEntry>>, before: &[usize], go: &[usize], taken: &[Arc<MetalTexture>]) {
    let taken: std::collections::HashSet<usize> = taken.iter().map(|t| Arc::as_ptr(t) as usize).collect();
    let missed: Vec<usize> = before.iter().copied().filter(|t| !taken.contains(t)).collect();
    let viewed = list.read().unwrap_or_else(|e| e.into_inner());
    // Missed is what is still to be taken: another thread may have taken it meanwhile (a copy that reads it).
    let missed = viewed.iter().filter(|e| missed.contains(&(Arc::as_ptr(&e.tex) as usize)) && whole(&e.tex).0 == Look::Take).count();
    let stale = viewed
        .iter()
        .filter(|e| {
            let (kept, now) = (e.bit.load(Ordering::Relaxed), e.tex.tracked_bit.load(Ordering::Relaxed));
            kept < TURN && kept != now
        })
        .count();
    let stay = if go.is_empty() { 0 } else { viewed.iter().filter(|e| goes(&e.tex) && go.contains(&(Arc::as_ptr(&e.tex) as usize))).count() };
    for (count, more) in CHECKED.iter().zip([before.len(), 0, 0, go.len(), stay]) {
        count.fetch_add(more as u64, Ordering::Relaxed);
    }
    if missed + stale != 0 {
        let told = CHECKED[1].fetch_add(missed as u64, Ordering::Relaxed) + CHECKED[2].fetch_add(stale as u64, Ordering::Relaxed);
        if told < 16 {
            tracing::warn!(missed, stale, "viewed textures (WINMAC_VIEWED_ROLL=check): a pass missed what a whole look finds");
        }
    }
}

/// Of the passes as they are without the switch and of those in rounds: passes, those that read every texture (without the
/// switch), textures listed, read, bits gone, textures to take and gone from the list, sums since the last line.
static COUNTS: [[AtomicU64; 7]; 2] = [const { [const { AtomicU64::new(0) }; 7] }; 2];
/// `check`, since the start: textures a whole look would take, those missed, entries with a wrong bit; textures no slot shows
/// that would leave the list, those that stayed.
static CHECKED: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// Of both ways, as [`COUNTS`]: ns looking through the list, taking the pages of what is to take, and reading and cutting it.
static NS: [[AtomicU64; 3]; 2] = [const { [const { AtomicU64::new(0) }; 3] }; 2];

/// The times of one [`refresh_viewed`], and which way it goes; nothing without the switch.
pub(super) struct Clock {
    since: Option<std::time::Instant>,
    rounds: bool,
    _turn: Option<std::sync::MutexGuard<'static, u64>>,
}

impl Clock {
    /// A pass begins. Before anything asks [`on`].
    pub(super) fn start() -> Self {
        let mode = mode();
        if mode == Mode::Off {
            return Self { since: None, rounds: false, _turn: None };
        }
        let turn = if let Mode::Swap { first } = mode {
            let now = crate::metal::submit_trace::now();
            #[cfg(test)]
            let now = match TEST_NOW.load(Ordering::Relaxed) {
                0 => now,
                set => set,
            };
            Some(take_turn(first, now))
        } else {
            None
        };
        Self { since: Some(std::time::Instant::now()), rounds: on(), _turn: turn }
    }

    /// Step `step` of [`NS`] is done.
    pub(super) fn step(&mut self, step: usize) {
        if let Some(since) = &mut self.since {
            let now = std::time::Instant::now();
            NS[usize::from(self.rounds)][step].fetch_add((now - *since).as_nanos() as u64, Ordering::Relaxed);
            *since = now;
        }
    }

    /// The pass went as it does without the switch.
    pub(super) fn plain(&self, sweep: bool, taken: usize, dead: usize) {
        if self.since.is_some() && !self.rounds {
            let listed = VIEWED.read().unwrap_or_else(|e| e.into_inner()).len() + dead;
            let read = if sweep { listed } else { 0 };
            for (count, more) in COUNTS[0].iter().zip([1, u64::from(sweep), listed as u64, read as u64, 0, taken as u64, dead as u64]) {
                count.fetch_add(more, Ordering::Relaxed);
            }
        }
    }
}

/// The line of the last 30 seconds (`swap`: 40, each way's two turns), when it is due.
pub(in crate::metal) fn line(now: std::time::Instant) -> Option<String> {
    static TOLD: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mode = mode();
    if mode == Mode::Off {
        return None;
    }
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let s = now.saturating_duration_since(*told.get_or_insert(now)).as_secs();
    if s < if matches!(mode, Mode::Swap { .. }) { 40 } else { 30 } {
        return None;
    }
    *told = Some(now);
    let ways = [0usize, 1].map(|way| {
        let [passes, sweeps, listed, read, bits, taken, dead] = COUNTS[way].each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64);
        let [look, take, make] = NS[way].each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / 1e6);
        let p = passes.max(1.0);
        let how = match (way, mode) {
            (0, _) => format!("as without the switch ({:.0} % of the passes read every one)", 100.0 * sweeps / p),
            (_, Mode::On { round, .. }) => format!("in rounds of {round} ({:.1} trackers' bits gone a pass)", bits / p),
            _ => format!("in rounds of {ROUND} ({:.1} trackers' bits gone a pass)", bits / p),
        };
        format!(
            "{how}: {passes:.0} passes, {:.0} listed; a pass: {:.0} read, {:.1} to take, {:.2} left the list; ms a pass: {:.4} to look \
             through, {:.4} to take their pages, {:.4} to read and cut them",
            listed / p,
            read / p,
            taken / p,
            dead / p,
            look / p,
            take / p,
            make / p,
        )
    });
    let told = match mode {
        Mode::Swap { .. } => ways.join(" | "),
        Mode::On { .. } => ways[1].clone(),
        _ => ways[0].clone(),
    };
    let check = match mode {
        Mode::On { check: true, .. } => {
            let [asked, missed, stale, go, stay] = CHECKED.each_ref().map(|c| c.load(Ordering::Relaxed));
            format!(
                "; check since the start: {asked} to take by a whole look, {missed} missed, {stale} kept a wrong bit; {go} no slot shows, \
                 {stay} of them stayed"
            )
        }
        _ => String::new(),
    };
    Some(format!("viewed textures (WINMAC_VIEWED_ROLL), {s} s: {told}{check}"))
}

#[cfg(test)]
mod tests;
