//! mac: the priority, the cores and the kernel work group of each kind of
//! this layer's threads (`WINMAC_THREAD_CLASS`, `WINMAC_THREAD_BIND`,
//! `WINMAC_THREAD_GROUPS`; all off by default: every thread as it was).
//!
//! # Priorities
//!
//! macOS gives the cores of a busy machine out by priority, and it lowers a
//! thread that computes a lot below the others of its class. Measured on 23
//! December 2026 (run S27-01, a drive after three minutes, the CPU held at
//! 1.98 and 2.64 GHz by the machine's heat): the title's thirteen job
//! threads run at Wine's +2 (macOS 40), `winmac metal submit` started at 31
//! and had been lowered to 21. It computed 21.9 ms a frame and stood ready
//! without a core for another 13.5 ms. Raised to 47 inside a run (S29-01) it
//! computed 16.5 ms and waited for nothing.
//!
//! Wine does hand priorities on (`server/thread.c`, `apply_thread_priority`):
//! NT's 1 to 15 become macOS's 0, 4, 9, 13, 18, 22, 27, 31 (the normal one),
//! 36, 40, 45, 49, 54, 58 and 63. From 38 up a thread is in macOS's
//! foreground class, which is served before all of the classes below; 63 is
//! a fixed priority that use does not lower and that macOS puts on the fast
//! cores first. `SetThreadPriority` reaches only some of these;
//! `NtSetInformationThread` with `ThreadPriority` takes each. A pthread QoS
//! class does not take at all: Wine's own call has made the thread one with a
//! plain Mach policy, and `pthread_set_qos_class_self_np` answers `EPERM` from
//! then on (`WINMAC_M4_SUBMIT_QOS`).
//!
//! `WINMAC_THREAD_CLASS=1` takes [`BUILT_IN`]; a list such as
//! `submit=49,job=31` sets the kinds it names, by macOS's numbers, and
//! leaves the others.
//!
//! # Cores
//!
//! macOS fills the five fastest cores first with whatever is ready, and an
//! instruction there costs a fifth to a half more energy than on the ten
//! others, at the same speed once the machine is hot. A thread can be kept
//! off them for good (`pthread_prefer_alternate_cluster_self`): it stays on
//! the first five of the others. That is room for the sound and the loading,
//! or for the recorders as well, not for the job threads, and what shares
//! these cores needs a priority above theirs. With the synthetic load
//! (2,600 million instructions a frame, thirty frames a second, cool):
//! recorders at 45 and decoders at 49, bound, and the submit thread at 49
//! took 836 mJ a frame in place of 912 and 931.
//!
//! `WINMAC_THREAD_BIND=1` takes [`BUILT_IN_BIND`]; else it is a list such as
//! `recorder,apu`.
//!
//! # Work groups
//!
//! macOS picks the clock and the kind of core for a group of threads, not
//! for each, and a process is one group: the recorders, busy a quarter of
//! the time, run at the clock the job threads and the mixer need. A thread
//! can be put into a work group of its own (`work_interval_create`, joinable,
//! private), and then that group's load alone decides. Measured with a
//! synthetic load: eight recorders in a group of their own ran at 2.9 to
//! 3.1 GHz in place of 4.27 and took a tenth to a quarter less energy for the
//! same work, and the frame took no longer.
//!
//! `WINMAC_THREAD_GROUPS=1` takes [`BUILT_IN_GROUPS`]; a list such as
//! `recorder,apu+xma,job/1` makes one group for each entry, and with `/1` one
//! for each of the entry's threads. The bridge can call a
//! group's threads out of it and back in while the title runs ([`follow`]),
//! so that a measurement can compare both ways inside one scene.
//!
//! The kinds are [`Group`]'s. A thread is set when it first comes by. The
//! title's own threads are told by what they call and the priority they run
//! at: a `recorder` by the normal one, a `queue` thread by one below the job
//! threads', a `job` thread, met on its way into a wait (`winmac-hle`'s
//! `job_waits`), by theirs, 40, and the `mixer` by the highest, 63. The title's
//! threads do not keep it (B7-02: set at 31 on their first wait, the job
//! threads were back at 40 within 40 s; a call for the thread does that, and
//! so does one for the whole process, for all threads made until then). So
//! they are set again right after the title's `SetThreadPriority`
//! ([`titles_call`]), and looked at every so often for every other way.
//!
//! # The least a thread of the title's gets
//!
//! macOS starves a thread at 22 (`THREAD_PRIORITY_LOWEST`) for as long as
//! others have work for every core. Measured with a load of its own on an M5
//! Pro, 3 s each, a thread that wants a core every 9 ms: at 22 it had one
//! once, at 27, 31 and 0 more than 300 times; with a load that sleeps in
//! between, one at 0 waited up to 0.9 s and one at 27 36 ms at most. Windows
//! lifts a thread that has waited for some seconds, and the console has a
//! core for it. The title has two to four threads at 22 and five or six at
//! 0. They need little (0.03 to 0.11 cores together), but what they do the player
//! waits for: the picture goes on, and what is to come next does not. So
//! none of them gets less than 27 ([`at_least`], `WINMAC_THREAD_FLOOR`).

#![cfg_attr(not(windows), allow(dead_code))]

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// The kinds of threads the switches can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Group {
    /// `winmac metal submit`: encodes and commits every command buffer.
    Submit,
    /// `winmac metal completion`: tells the title what the GPU has finished.
    Completion,
    /// `winmac-metal-reaper`: gives finished frames' memory back; and `winmac-metal-views`, which looks for buffer views
    /// nobody needs.
    Reaper,
    /// The title's thread that hands command lists to a queue.
    Queue,
    /// A title thread that records command lists.
    Recorder,
    /// The threads that share a heap sync or a detile with their caller,
    /// which sleeps until they are done.
    Helper,
    /// `winmac APU worker`: the title's speech and effects.
    Apu,
    /// `winmac XMA decoder`.
    Xma,
    /// `dstorage`: reads and unpacks what the title streams.
    Storage,
    /// The title's job threads.
    Job,
    /// The title's thread that mixes the sound, which calls our decoders and
    /// convolvers.
    Mixer,
}

const NAMES: [(&str, Group); 11] = [
    ("submit", Group::Submit),
    ("completion", Group::Completion),
    ("reaper", Group::Reaper),
    ("queue", Group::Queue),
    ("recorder", Group::Recorder),
    ("helper", Group::Helper),
    ("apu", Group::Apu),
    ("xma", Group::Xma),
    ("storage", Group::Storage),
    ("job", Group::Job),
    ("mixer", Group::Mixer),
];

/// What `WINMAC_THREAD_CLASS=1` sets: what the GPU and the title's queue
/// thread wait for goes before the job threads, and these level with the rest
/// of the title. Measured inside four runs (S28-01 to S29-02, a setting every
/// 16 frames): the job threads at 31 save 1.5 to 5 % of a frame's CPU energy
/// in all scenes but one, the submit thread above them 0.2 to 0.8 ms in the
/// slow one, where two of three runs are inside the noise.
/// The decoders go before the job threads for `WINMAC_THREAD_BIND`, where
/// they share five cores.
const BUILT_IN: &str = "submit=49,completion=49,helper=45,apu=49,xma=49,job=31";

/// What `WINMAC_THREAD_BIND=1` keeps off the fastest cores: the sound and the
/// loading, which no frame waits for. The mixer alone keeps 0.6 to 0.95 of a
/// fastest core busy.
const BUILT_IN_BIND: &str = "mixer,apu,xma,storage";

/// What `WINMAC_THREAD_GROUPS=1` groups: work that has time.
const BUILT_IN_GROUPS: &str = "recorder,apu+xma,storage+reaper";

/// The least the title's threads get unless `WINMAC_THREAD_FLOOR` says otherwise, as macOS counts: `THREAD_PRIORITY_BELOW_NORMAL`.
const FLOOR: u8 = 27;

/// The NT priorities of the title's threads that record, of its job threads
/// and of its mixer (macOS 31, 40 and 63).
const NORMAL: u8 = 8;
const JOBS: u8 = 10;
const CRITICAL: u8 = 15;

/// What the switches ask of a kind of thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Step {
    /// An NT priority, 1 to 15.
    priority: Option<u8>,
    /// A work group.
    team: Option<Team>,
    /// Not on the fastest cores.
    bound: bool,
}

/// An entry of `WINMAC_THREAD_GROUPS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Team {
    /// Its number, 0 to 15, and its bit in the bridge's word.
    number: u8,
    /// Each thread in a group of its own, not all of them in one.
    alone: bool,
}

type Plan = [Step; NAMES.len()];

/// The macOS priority Wine makes of NT priority `nt` (1 to 15), as
/// `get_mach_importance` has it.
const fn mac(nt: u8) -> u8 {
    ((nt as u32 - 1) * 63 / 14) as u8
}

fn named(name: &str) -> Option<Group> {
    NAMES.iter().find(|(n, _)| *n == name.trim()).map(|&(_, group)| group)
}

/// A switch's entries: none for unset or `0`, `built_in`'s for `1`.
fn entries<'a>(text: &'a str, built_in: &'a str) -> impl Iterator<Item = &'a str> {
    let text = match text.trim() {
        "0" => "",
        "1" => built_in,
        list => list,
    };
    text.split(',').map(str::trim).filter(|e| !e.is_empty())
}

/// The three switches' texts as what each kind of thread gets. An entry that
/// does not read is left out, with a word to `complain`. `None` where
/// nothing is asked for.
fn parse(class: &str, bind: &str, groups: &str, mut complain: impl FnMut(&str)) -> Option<Plan> {
    let mut plan = Plan::default();
    for entry in entries(class, BUILT_IN) {
        let set = entry.split_once('=').and_then(|(name, value)| {
            let value = value.trim().parse::<u8>().ok()?;
            Some((named(name)?, (1..=15).find(|&nt| mac(nt) == value)?))
        });
        match set {
            Some((group, nt)) => plan[group as usize].priority = Some(nt),
            None => complain(entry),
        }
    }
    for entry in entries(bind, BUILT_IN_BIND) {
        match named(entry) {
            Some(group) => plan[group as usize].bound = true,
            None => complain(entry),
        }
    }
    let mut number = 0;
    for entry in entries(groups, BUILT_IN_GROUPS) {
        let (list, alone) = entry.strip_suffix("/1").map_or((entry, false), |list| (list, true));
        let members: Option<Vec<Group>> = list.split('+').map(named).collect();
        match members {
            Some(members) if number < 16 => {
                for group in members {
                    plan[group as usize].team = Some(Team { number, alone });
                }
                number += 1;
            }
            _ => complain(entry),
        }
    }
    (plan != Plan::default()).then_some(plan)
}

fn plan() -> Option<&'static Plan> {
    static PLAN: OnceLock<Option<Plan>> = OnceLock::new();
    PLAN.get_or_init(|| {
        let text = |name| std::env::var(name).unwrap_or_default();
        let (class, bind, groups) = (text("WINMAC_THREAD_CLASS"), text("WINMAC_THREAD_BIND"), text("WINMAC_THREAD_GROUPS"));
        let plan = parse(&class, &bind, &groups, |entry| {
            tracing::warn!(
                "WINMAC_THREAD_*: {entry:?} is left out: the kinds are {:?}, the priorities {:?}",
                NAMES.map(|(name, _)| name),
                (1..=15).map(mac).collect::<Vec<_>>()
            );
        });
        if let Some(plan) = &plan {
            let set: Vec<String> = NAMES
                .iter()
                .map(|&(name, group)| (name, plan[group as usize]))
                .filter(|(_, step)| *step != Step::default())
                .map(|(name, step)| {
                    format!("{name} priority {:?} group {:?} bound {}", step.priority.map(mac), step.team, step.bound)
                })
                .collect();
            tracing::info!("WINMAC_THREAD_*: {}", set.join("; "));
        }
        plan
    })
    .as_ref()
}

/// `WINMAC_THREAD_FLOOR` as an NT priority: one of macOS's 22, 27 and 31, [`FLOOR`] where it is unset or something else, and
/// `None` for `0`: the title's threads get what it asks for.
fn floor_of(text: &str) -> Option<u8> {
    let text = text.trim();
    let of = |least: u8| (6..=NORMAL).find(|&nt| mac(nt) == least);
    (text != "0").then(|| text.parse().ok().and_then(of).or_else(|| of(FLOOR))).flatten()
}

fn floor() -> Option<u8> {
    static FLOORED: OnceLock<Option<u8>> = OnceLock::new();
    *FLOORED.get_or_init(|| floor_of(&std::env::var("WINMAC_THREAD_FLOOR").unwrap_or_default()))
}

/// `priority` as `SetThreadPriority` counts it, or the least one where it is lower (`least` is an NT priority).
fn lifted(priority: i32, least: Option<u8>) -> i32 {
    least.map_or(priority, |least| priority.max(i32::from(least) - i32::from(NORMAL)))
}

/// What the title's thread `thread` gets where the title asks for `priority` (`SetThreadPriority`, bound in `winmac-hle`'s
/// `job_waits`): never less than the floor.
pub fn at_least(thread: *mut core::ffi::c_void, priority: i32) -> i32 {
    let gets = lifted(priority, floor());
    if gets != priority {
        static TIMES: AtomicU32 = AtomicU32::new(0);
        let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
        if times <= 32 || times.is_power_of_two() {
            #[cfg(windows)]
            let tid = nt::id(thread);
            #[cfg(not(windows))]
            let (tid, _) = (0, thread);
            tracing::info!(tid, asked = priority, gets, times, "WINMAC_THREAD_FLOOR: a thread of the title's does not go that low: macOS would starve it");
        }
    }
    gets
}

/// To be called by a thread of the title's that hands over what is to be loaded. The first time it comes by the log says who
/// it is, and one below the floor, however it got there, is lifted.
#[inline]
pub fn loads() {
    thread_local! {
        static SEEN: Cell<bool> = const { Cell::new(false) };
    }
    if !SEEN.replace(true) {
        first_load();
    }
}

#[cold]
fn first_load() {
    #[cfg(windows)]
    if let Some(now) = nt::current() {
        let lifted = floor().filter(|&least| now < least).map(|least| nt::set_current(least) >= 0);
        tracing::info!(tid = nt::id(nt::this()), priority = mac(now), ?lifted, "dstorage: a thread of the title's that asks for what is to be loaded");
    }
}

/// Whether a thread at NT priority `now` that comes by as `group` is one: the
/// title's threads are told by it.
fn is_one(group: Group, now: u8) -> bool {
    match group {
        Group::Recorder => now == NORMAL,
        Group::Queue => now < JOBS,
        Group::Job => now == JOBS,
        Group::Mixer => now == CRITICAL,
        _ => true,
    }
}

/// Puts the calling thread where the switches want `group`'s, the first time
/// it comes by as one. Nothing without the switches: one load.
#[inline]
pub fn enter(group: Group) {
    if let Some(plan) = plan() {
        set(group, plan[group as usize]);
        follow();
    }
}

/// Whether the switches ask anything of `group`.
pub fn names(group: Group) -> bool {
    plan().is_some_and(|plan| plan[group as usize] != Step::default())
}

/// The bridge's word of the groups that are to be left for now; 0 until a
/// thread has joined one.
static AWAY: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// The work group this thread was put into, and whether it is in it.
    static TEAM: Cell<Option<(Team, bool)>> = const { Cell::new(None) };
}

/// Leaves this thread's work group, or joins it again, as the bridge's word
/// says. Two loads while nothing changes.
#[inline]
fn follow() {
    let away = AWAY.load(Ordering::Relaxed);
    if away == 0 {
        return;
    }
    if let Some((team, inside)) = TEAM.get() {
        // SAFETY: a static of the bridge's, which is never unloaded, in the one address space.
        let wanted = unsafe { &*(away as *const AtomicU32) }.load(Ordering::Relaxed) >> team.number & 1 == 0;
        if wanted != inside {
            let _ = turn(team, wanted);
        }
    }
}

/// Puts the calling thread into work group `team` or takes it out.
#[cold]
fn turn(team: Team, inside: bool) -> Result<usize, i64> {
    #[cfg(windows)]
    let done = {
        use crate::metal::bridge::{Place, place_current_thread};
        place_current_thread(match (inside, team.alone) {
            (false, _) => Place::NoGroup,
            (true, false) => Place::Group(team.number),
            (true, true) => Place::OwnGroup,
        })
    };
    #[cfg(not(windows))]
    let done = Err(-1);
    // A thread the kernel would not take is not asked again.
    TEAM.set(done.is_ok().then_some((team, inside)));
    done
}

thread_local! {
    /// The kinds this thread is settled for, a bit each: a title thread may
    /// both record and submit.
    static DONE: Cell<u16> = const { Cell::new(0) };
    /// How often a thread of the title's came by, for each kind.
    static VISITS: [Cell<u32>; NAMES.len()] = const { [const { Cell::new(0) }; NAMES.len()] };
    /// The kinds it was set as, a bit each.
    static SET: Cell<u16> = const { Cell::new(0) };
    /// The priority the title had given it when it was set; 0 before that.
    static TITLES: Cell<u8> = const { Cell::new(0) };
}

/// Whether the title makes these threads. It gives them their priority too,
/// at any time and more than once.
const fn the_titles(group: Group) -> bool {
    matches!(group, Group::Recorder | Group::Queue | Group::Job | Group::Mixer)
}

/// Whether a thread of the title's is looked at on its `visit`: on the 1st,
/// 2nd, 4th, 8th and so on, and then on every 1,024th. A look asks Wine's
/// server.
const fn looked_at(visit: u32) -> bool {
    visit.is_power_of_two() || visit % 1024 == 0
}

/// Sets the thread as one of `group`: this layer's own when they come by
/// first, the title's when a look finds them to be of the kind, up to their
/// 65,536th visit, and again when a look finds them back at the title's
/// priority.
#[inline]
fn set(group: Group, step: Step) {
    let bit = 1u16 << (group as usize);
    let done = DONE.get() & bit != 0;
    if step == Step::default() || done && !(the_titles(group) && SET.get() & bit != 0) {
        return;
    }
    let mut visit = 1;
    if the_titles(group) {
        visit = VISITS.with(|v| {
            let n = v[group as usize].get().wrapping_add(1);
            v[group as usize].set(n);
            n
        });
        if !looked_at(visit) {
            return;
        }
    }
    if done {
        again(group, step, visit);
    } else if first(group, step, visit) || visit >= 1 << 16 {
        DONE.set(DONE.get() | bit);
    }
}

/// Sets the thread's priority once more if the title has put back the one it
/// had before. Any other that the title gives it stays.
#[cold]
fn again(group: Group, step: Step, visit: u32) {
    #[cfg(windows)]
    if let Some(wanted) = step.priority
        && nt::put_back(nt::this(), TITLES.get(), wanted)
    {
        static TIMES: AtomicU32 = AtomicU32::new(0);
        let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
        if times <= 64 || times.is_power_of_two() {
            tracing::info!(?group, tid = nt::id(nt::this()), visit, times, "WINMAC_THREAD_CLASS: found back at the title's priority, set again");
        }
    }
    #[cfg(not(windows))]
    let _ = (group, step, visit);
}

/// The title's threads that were given another priority: thread id, the
/// title's priority and the one it has now.
static MOVED: Mutex<Vec<(u32, u8, u8)>> = Mutex::new(Vec::new());

/// To be called when the title has set the priority of `thread`
/// (`SetThreadPriority`, bound in `winmac-hle`'s `job_waits`): one of those
/// that were moved, back at what it was, is moved again.
#[cfg(windows)]
pub fn titles_call(thread: *mut core::ffi::c_void) {
    static TIMES: AtomicU32 = AtomicU32::new(0);
    let tid = nt::id(thread);
    let moved = MOVED.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|m| m.0 == tid).copied();
    if let Some((_, titles, wanted)) = moved
        && nt::put_back(thread, titles, wanted)
    {
        let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
        if times <= 64 || times.is_power_of_two() {
            tracing::info!(tid, times, "WINMAC_THREAD_CLASS: the title set its priority, set again");
        }
    }
}

/// Whether the thread is settled: set as one of `group`, or never to be.
#[cold]
fn first(group: Group, step: Step, visit: u32) -> bool {
    // Once a thread is set its priority no longer tells what it is: a job
    // thread stays one, and what was set as another kind is none.
    let job = 1u16 << (Group::Job as usize);
    if SET.get() & (if group == Group::Job { u16::MAX } else { job }) != 0 {
        return true;
    }
    #[cfg(windows)]
    {
        // SAFETY: a plain call.
        let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        let Some(now) = nt::current().filter(|&now| is_one(group, now)) else {
            // Every thread of the title's waits, and comes by as a job thread.
            if group != Group::Job && visit == 1 {
                tracing::info!(?group, tid, now = ?nt::current().map(mac), "WINMAC_THREAD_CLASS: not one of these");
            }
            return false;
        };
        SET.set(SET.get() | 1 << (group as usize));
        if TITLES.get() == 0 {
            TITLES.set(now);
        }
        let status = step.priority.map(nt::set_current);
        if let Some(wanted) = step.priority.filter(|_| the_titles(group)) {
            MOVED.lock().unwrap_or_else(|e| e.into_inner()).push((tid, now, wanted));
        }
        let bound = step.bound.then(|| {
            crate::metal::bridge::place_current_thread(crate::metal::bridge::Place::OtherCores).map(|_| ())
        });
        let joined = step.team.map(|team| turn(team, true));
        if let Some(Ok(away)) = joined {
            AWAY.store(away, Ordering::Relaxed);
        }
        tracing::info!(
            ?group,
            tid,
            before = mac(now),
            after = ?nt::current().map(mac),
            ?status,
            ?bound,
            work_group = ?step.team,
            ?joined,
            "WINMAC_THREAD_CLASS: thread set"
        );
    }
    #[cfg(not(windows))]
    let _ = (step, visit);
    true
}

/// How a thread of this layer runs that has time, but now and then holds a lock the title's threads wait for. At the normal
/// priority the kernel may take its core away with the lock in its hands, for as long as others are ready: then the picture
/// waits for it all the same. So it runs above the title's threads, level with the submit thread, and goes back to its own
/// priority for long work that holds no lock ([`Above::aside`]). Whatever the switches say.
pub(crate) struct Above {
    /// Its own priority; `None`: it was not to be had, and the thread stays as it is.
    own: Option<u8>,
}

impl Above {
    /// NT's 12, macOS's 49 ([`BUILT_IN`] has the submit thread there).
    const PRIORITY: u8 = 12;

    /// The calling thread runs above the title's from here on. It is a thread of this layer, and stays one of these.
    pub(crate) fn enter() -> Above {
        #[cfg(windows)]
        let own = nt::current().filter(|_| nt::set_current(Self::PRIORITY) >= 0);
        #[cfg(not(windows))]
        let own = None;
        Above { own }
    }

    /// `work` at the thread's own priority. It holds no lock that others wait for.
    pub(crate) fn aside<R>(&self, work: impl FnOnce() -> R) -> R {
        let turn = |priority: Option<u8>| {
            #[cfg(windows)]
            priority.map(nt::set_current);
            #[cfg(not(windows))]
            let _ = priority;
        };
        turn(self.own);
        let done = work();
        turn(self.own.map(|_| Self::PRIORITY));
        done
    }
}

/// The two calls, on the calling thread.
#[cfg(windows)]
mod nt {
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationThread, NtSetInformationThread, ThreadBasicInformation, ThreadPriority,
    };
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadId};

    /// `THREAD_BASIC_INFORMATION`.
    #[repr(C)]
    #[derive(Default)]
    struct Basic {
        exit_status: i32,
        teb: usize,
        process: usize,
        thread: usize,
        affinity: usize,
        priority: i32,
        base_priority: i32,
    }

    /// The calling thread's own handle.
    pub fn this() -> HANDLE {
        // SAFETY: a plain call.
        unsafe { GetCurrentThread() }
    }

    /// The thread's id, 0 if the handle does not tell.
    pub fn id(thread: HANDLE) -> u32 {
        // SAFETY: a plain call; a bad handle is an answer of 0.
        unsafe { GetThreadId(thread) }
    }

    /// The priority the calling thread runs at, 1 to 15 in a process that is
    /// not of the realtime class.
    pub fn current() -> Option<u8> {
        of(this())
    }

    /// The same of any thread.
    fn of(thread: HANDLE) -> Option<u8> {
        let mut basic = Basic::default();
        // SAFETY: `basic` has the class's layout and its own size.
        let status = unsafe {
            NtQueryInformationThread(
                thread,
                ThreadBasicInformation,
                (&raw mut basic).cast(),
                size_of::<Basic>() as u32,
                std::ptr::null_mut(),
            )
        };
        (status >= 0).then_some(basic.priority).and_then(|p| u8::try_from(p).ok()).filter(|p| (1..=15).contains(p))
    }

    pub fn set_current(priority: u8) -> i32 {
        set(this(), priority)
    }

    /// Gives `thread` the priority `wanted` if it is at `titles`. Whether it
    /// was and has taken it.
    pub fn put_back(thread: HANDLE, titles: u8, wanted: u8) -> bool {
        wanted != titles && of(thread) == Some(titles) && set(thread, wanted) >= 0
    }

    fn set(thread: HANDLE, priority: u8) -> i32 {
        let priority = i32::from(priority);
        // SAFETY: the class takes one KPRIORITY.
        unsafe {
            NtSetInformationThread(
                thread,
                ThreadPriority,
                (&raw const priority).cast(),
                size_of::<i32>() as u32,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_of(class: &str, bind: &str, groups: &str) -> (Option<Plan>, Vec<String>) {
        let mut bad = Vec::new();
        let plan = parse(class, bind, groups, |e| bad.push(e.to_string()));
        (plan, bad)
    }

    fn priority(nt: u8) -> Step {
        Step { priority: Some(nt), ..Step::default() }
    }

    fn team(number: u8, alone: bool) -> Option<Team> {
        Some(Team { number, alone })
    }

    #[test]
    fn unset_and_off_leave_every_thread() {
        for class in ["", " ", "0"] {
            for bind in ["", " ", "0"] {
                for groups in ["", " ", "0"] {
                    assert_eq!(plan_of(class, bind, groups), (None, vec![]), "{class:?} {bind:?} {groups:?}");
                }
            }
        }
    }

    #[test]
    fn no_thread_of_the_titles_goes_below_the_floor() {
        for (text, least) in [("", Some(7)), (" ", Some(7)), ("27", Some(7)), (" 31 ", Some(8)), ("22", Some(6)), ("0", None), ("28", Some(7)), ("49", Some(7)), ("x", Some(7)), ("-1", Some(7))] {
            assert_eq!(floor_of(text), least, "{text:?}");
        }
        // As `SetThreadPriority` counts: idle, lowest, below normal, normal, above normal, highest, time critical
        let asked = [-15, -2, -1, 0, 1, 2, 15];
        assert_eq!(asked.map(|p| lifted(p, floor_of(""))), [-1, -1, -1, 0, 1, 2, 15]);
        assert_eq!(asked.map(|p| lifted(p, floor_of("31"))), [0, 0, 0, 0, 1, 2, 15]);
        assert_eq!(asked.map(|p| lifted(p, floor_of("22"))), [-2, -2, -1, 0, 1, 2, 15]);
        assert_eq!(asked.map(|p| lifted(p, floor_of("0"))), asked);
        assert_eq!(asked.map(|p| at_least(std::ptr::null_mut(), p)), asked.map(|p| p.max(-1)), "unset, it is 27");
    }

    #[test]
    fn wines_fifteen_priorities() {
        let all: Vec<u8> = (1..=15).map(mac).collect();
        assert_eq!(all, [0, 4, 9, 13, 18, 22, 27, 31, 36, 40, 45, 49, 54, 58, 63]);
        assert_eq!((mac(NORMAL), mac(JOBS)), (31, 40));
    }

    #[test]
    fn lists_set_the_kinds_they_name() {
        let (plan, bad) = plan_of(" submit=63, recorder = 45 ,storage=27,", "xma, storage ", "recorder, apu + xma/1");
        let plan = plan.unwrap();
        assert!(bad.is_empty(), "{bad:?}");
        for (name, group) in NAMES {
            let wanted = match name {
                "submit" => priority(15),
                "recorder" => Step { priority: Some(11), team: team(0, false), bound: false },
                "storage" => Step { priority: Some(7), team: None, bound: true },
                "apu" => Step { priority: None, team: team(1, true), bound: false },
                "xma" => Step { priority: None, team: team(1, true), bound: true },
                _ => Step::default(),
            };
            assert_eq!(plan[group as usize], wanted, "{name}");
        }
    }

    #[test]
    fn what_does_not_read_is_left_out() {
        let (plan, bad) =
            plan_of("submit=47,recorder,nobody=40,apu=x,xma=-1,helper=36", "queue=1,Submit", "nobody,apu+nobody,xma,/1,job/2");
        assert_eq!(
            bad,
            [
                "submit=47", "recorder", "nobody=40", "apu=x", "xma=-1", "queue=1", "Submit", "nobody", "apu+nobody", "/1",
                "job/2"
            ]
        );
        let plan = plan.unwrap();
        assert_eq!(plan[Group::Helper as usize], priority(9));
        assert_eq!(plan[Group::Xma as usize].team, team(0, false));
        assert_eq!(plan.iter().filter(|step| **step != Step::default()).count(), 2);
        assert_eq!(plan_of("submit=99", "all", "nobody").0, None);
    }

    #[test]
    fn the_built_in_sets_read() {
        let (plan, bad) = plan_of("1", "1", "1");
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(plan, plan_of(BUILT_IN, BUILT_IN_BIND, BUILT_IN_GROUPS).0);
        let plan = plan.unwrap();
        assert_eq!(plan[Group::Submit as usize], priority(12));
        assert_eq!(plan[Group::Job as usize], priority(NORMAL));
        assert_eq!(plan[Group::Mixer as usize], Step { bound: true, ..Step::default() });
        assert!(!plan[Group::Submit as usize].bound);
        assert_eq!(plan[Group::Apu as usize].team, plan[Group::Xma as usize].team);
        assert_ne!(plan[Group::Apu as usize].team, plan[Group::Recorder as usize].team);
    }

    #[test]
    fn names_stand_at_their_groups_places() {
        for (at, (_, group)) in NAMES.iter().enumerate() {
            assert_eq!(at, *group as usize);
        }
    }

    #[test]
    fn the_titles_threads_are_told_by_their_priority() {
        let who = |group| -> Vec<u8> { (1..=15).filter(|&nt| is_one(group, nt)).collect() };
        assert_eq!(who(Group::Recorder), [8]);
        assert_eq!(who(Group::Queue), (1..10).collect::<Vec<u8>>());
        assert_eq!(who(Group::Job), [10]);
        assert_eq!(who(Group::Mixer), [15]);
        assert_eq!(who(Group::Submit).len(), 15);
    }

    /// Under Wine: the calls take, once for a thread and a kind, and the
    /// title's `GetThreadPriority` answers as before.
    #[cfg(windows)]
    #[test]
    fn a_thread_is_set_once_for_a_kind() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, SetThreadPriority};
        std::thread::spawn(|| {
            assert_eq!(nt::current(), Some(8));
            set(Group::Submit, Step::default());
            assert_eq!((nt::current(), DONE.get()), (Some(8), 0), "nothing asked");
            set(Group::Submit, priority(15));
            assert_eq!(nt::current(), Some(15));
            // SAFETY: plain calls on the calling thread.
            unsafe {
                assert_eq!(GetThreadPriority(GetCurrentThread()), 0);
                assert_ne!(SetThreadPriority(GetCurrentThread(), 0), 0);
            }
            assert_eq!(nt::current(), Some(8));
            set(Group::Submit, priority(15));
            assert_eq!(nt::current(), Some(8), "not set again");
            for (group, nt) in [(Group::Recorder, 9), (Group::Helper, 12), (Group::Apu, 13), (Group::Xma, 14)] {
                set(group, priority(nt));
                assert_eq!(nt::current(), Some(nt), "{group:?}");
            }
            set(Group::Queue, priority(9));
            assert_eq!(nt::current(), Some(14), "not the title's queue thread");
            set(Group::Storage, priority(5));
            assert_eq!(nt::current(), Some(5));
        })
        .join()
        .unwrap();
    }

    /// Under Wine: above the title's threads, whatever the switches say, and at its own priority for long work.
    #[cfg(windows)]
    #[test]
    fn a_thread_that_holds_locks_runs_above_but_for_its_long_work() {
        std::thread::spawn(|| {
            assert_eq!(nt::current(), Some(NORMAL));
            let above = Above::enter();
            assert_eq!(nt::current(), Some(12));
            assert!(mac(12) > mac(JOBS) && mac(12) < mac(CRITICAL));
            assert_eq!(above.aside(nt::current), Some(NORMAL));
            assert_eq!(nt::current(), Some(12));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_thread_is_looked_at_often_at_first() {
        let looks: Vec<u32> = (1..=5000).filter(|&n| looked_at(n)).collect();
        assert_eq!(looks, [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 3072, 4096]);
    }

    /// Under Wine: the title gives a job thread its priority again (B7-02);
    /// the thread's next look takes it back, whatever `GetThreadPriority`
    /// answers. Another priority than the first is left.
    #[cfg(windows)]
    #[test]
    fn a_job_thread_is_set_again() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, SetThreadPriority};
        std::thread::spawn(|| {
            // SAFETY: plain calls on the calling thread.
            let title = |priority: i32| unsafe { assert_ne!(SetThreadPriority(GetCurrentThread(), priority), 0) };
            let wait = |times: u32| (0..times).for_each(|_| set(Group::Job, priority(NORMAL)));
            title(2);
            assert_eq!(nt::current(), Some(JOBS));
            wait(1);
            assert_eq!(nt::current(), Some(NORMAL));
            title(2);
            assert_eq!(nt::current(), Some(JOBS), "the title's again");
            wait(1);
            assert_eq!(nt::current(), Some(NORMAL), "its 2nd wait");
            // SAFETY: a plain call.
            assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, 2, "what the title set");
            title(2);
            wait(1);
            assert_eq!(nt::current(), Some(JOBS), "its 3rd wait is not looked at");
            wait(1);
            assert_eq!(nt::current(), Some(NORMAL), "its 4th is");
            wait(1500);
            title(2);
            wait(2047 - 1504);
            assert_eq!(nt::current(), Some(JOBS));
            wait(1);
            assert_eq!(nt::current(), Some(NORMAL), "its 2,048th");
            title(1);
            wait(4096);
            assert_eq!(nt::current(), Some(9), "another priority of the title's stays");
            title(2);
            wait(1024);
            assert_eq!(nt::current(), Some(NORMAL));
        })
        .join()
        .unwrap();
    }

    /// Under Wine: the title's own call, from another thread, does not move a
    /// job thread; one that was not moved gets what the title asks for.
    #[cfg(windows)]
    #[test]
    fn a_job_thread_stays_through_the_titles_call() {
        use std::os::windows::io::AsRawHandle;
        use std::sync::mpsc::channel;
        use windows_sys::Win32::System::Threading::{GetThreadPriority, SetThreadPriority};
        for job in [true, false] {
            let (tell, told) = channel::<()>();
            let (say, said) = channel::<Option<u8>>();
            let thread = std::thread::spawn(move || {
                assert!(nt::set_current(JOBS) >= 0);
                if job {
                    set(Group::Job, priority(NORMAL));
                }
                say.send(nt::current()).unwrap();
                while told.recv().is_ok() {
                    say.send(nt::current()).unwrap();
                }
            });
            let handle = thread.as_raw_handle().cast();
            let ask = || {
                tell.send(()).unwrap();
                said.recv().unwrap()
            };
            let moved = if job { NORMAL } else { JOBS };
            assert_eq!(said.recv().unwrap(), Some(moved));
            for (asked, runs_at) in [(2, moved), (2, moved), (1, 9), (2, moved), (0, 8)] {
                // SAFETY: plain calls on a thread that lives.
                unsafe { assert_ne!(SetThreadPriority(handle, asked), 0) };
                titles_call(handle);
                assert_eq!(ask(), Some(runs_at), "asked for {asked}, a job thread: {job}");
                // SAFETY: a plain call.
                assert_eq!(unsafe { GetThreadPriority(handle) }, asked);
            }
            drop(tell);
            thread.join().unwrap();
        }
        titles_call(std::ptr::null_mut());
    }

    /// Under Wine: a thread that waits often is still met as a recorder on
    /// its first list, and set again as one.
    #[cfg(windows)]
    #[test]
    fn the_kinds_are_counted_apart() {
        std::thread::spawn(|| {
            let wait = |times: u32| (0..times).for_each(|_| set(Group::Job, priority(NORMAL)));
            wait(5);
            set(Group::Recorder, priority(11));
            assert_eq!(nt::current(), Some(11), "its first list");
            wait(5);
            assert!(nt::set_current(NORMAL) >= 0);
            set(Group::Recorder, priority(11));
            assert_eq!(nt::current(), Some(11), "its second");
            assert_eq!(VISITS.with(|v| v[Group::Recorder as usize].get()), 2);
        })
        .join()
        .unwrap();
    }

    /// Under Wine: a job thread is told by its priority, also when that is
    /// set only after its first wait; any other thread is left.
    #[cfg(windows)]
    #[test]
    fn a_job_thread_is_met_at_a_wait() {
        let settled = |group: Group| DONE.get() >> (group as usize) & 1 == 1;
        std::thread::spawn(move || {
            set(Group::Job, priority(9));
            assert_eq!(nt::current(), Some(8), "not a job thread yet");
            assert!(nt::set_current(JOBS) >= 0);
            set(Group::Job, priority(9));
            assert_eq!(nt::current(), Some(9), "its second wait");
            assert!(settled(Group::Job));
            assert!(nt::set_current(NORMAL) >= 0);
            for _ in 0..2 {
                set(Group::Recorder, priority(11));
            }
            assert_eq!(nt::current(), Some(NORMAL), "a job thread stays one");
        })
        .join()
        .unwrap();
        std::thread::spawn(move || {
            for n in 1..=1u32 << 16 {
                assert!(!settled(Group::Job), "wait {n}");
                if n == 3 {
                    assert!(nt::set_current(JOBS) >= 0);
                    set(Group::Job, priority(9));
                    assert_eq!(nt::current(), Some(JOBS), "not looked at");
                    assert!(nt::set_current(12) >= 0);
                } else {
                    set(Group::Job, priority(9));
                }
            }
            assert!(settled(Group::Job), "given up");
            assert_eq!(nt::current(), Some(12));
        })
        .join()
        .unwrap();
        std::thread::spawn(move || {
            set(Group::Recorder, priority(JOBS));
            for _ in 0..3 {
                set(Group::Job, priority(9));
            }
            assert!(settled(Group::Job));
            assert_eq!(nt::current(), Some(JOBS), "a recorder stays one");
        })
        .join()
        .unwrap();
    }

    /// Under Wine: with a bridge that has the call, a thread joins its group,
    /// follows the bridge's word out of it and back in, and one without the
    /// call leaves the thread as it is.
    #[cfg(windows)]
    #[test]
    fn a_thread_follows_its_group() {
        for alone in [false, true] {
            std::thread::spawn(move || follows(Team { number: 3, alone })).join().unwrap();
        }
    }

    #[cfg(windows)]
    fn follows(team: Team) {
        set(Group::Recorder, Step { priority: Some(11), team: Some(team), bound: true });
        assert_eq!(nt::current(), Some(11));
        let Some(joined) = TEAM.get() else {
            println!("this bridge has no work groups");
            assert_eq!(AWAY.load(Ordering::Relaxed), 0);
            return;
        };
        assert_eq!(joined, (team, true));
        // SAFETY: the bridge's static.
        let away = unsafe { &*(AWAY.load(Ordering::Relaxed) as *const AtomicU32) };
        assert_eq!(away.load(Ordering::Relaxed), 0);
        follow();
        assert_eq!(TEAM.get(), Some((team, true)));
        for (word, inside) in [(1 << 3, false), (1 << 3, false), (1 << 2, true), (0xffff, false), (0, true)] {
            away.store(word, Ordering::Relaxed);
            follow();
            assert_eq!(TEAM.get(), Some((team, inside)), "{word:#x}");
        }
        assert_eq!(nt::current(), Some(11));
        let start = std::time::Instant::now();
        for _ in 0..1000 {
            turn(team, false).unwrap();
            turn(team, true).unwrap();
        }
        println!("out and in: {:?} each", start.elapsed() / 1000);
    }

    /// Not a check: holds one busy thread at each of Wine's priorities for as
    /// long as `WINMAC_THREAD_CLASS_HOLD` says (seconds), for a look from
    /// outside at what macOS makes of them. The even ones also get a work
    /// group each, and every third is bound to the other cores.
    #[cfg(windows)]
    #[test]
    #[ignore = "a load to look at from outside"]
    fn hold_a_thread_at_each_priority() {
        let seconds: u64 = std::env::var("WINMAC_THREAD_CLASS_HOLD").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
        let threads: Vec<_> = (5..=15u8)
            .map(|nt| {
                std::thread::Builder::new()
                    .name(format!("nt{nt} mac{}", mac(nt)))
                    .spawn(move || {
                        assert!(nt::set_current(nt) >= 0);
                        use crate::metal::bridge::{Place, place_current_thread};
                        let joined = (nt % 2 == 0).then(|| turn(Team { number: nt, alone: true }, true).map(|away| away != 0));
                        let bound = (nt % 3 == 0).then(|| place_current_thread(Place::OtherCores).map(|_| ()));
                        let mut x = u64::from(nt);
                        while std::time::Instant::now() < until {
                            for _ in 0..20_000 {
                                x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1));
                            }
                            std::thread::sleep(std::time::Duration::from_micros(200));
                        }
                        (nt::current(), joined, bound)
                    })
                    .unwrap()
            })
            .collect();
        for (nt, thread) in (5..=15u8).zip(threads) {
            let (now, joined, bound) = thread.join().unwrap();
            println!("nt{nt} mac{}: joined {joined:?} bound {bound:?}", mac(nt));
            assert_eq!(now, Some(nt));
        }
    }
}
