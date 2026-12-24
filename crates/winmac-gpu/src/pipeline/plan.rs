//! mac: what a stage's root arguments are made of, worked out once a pipeline (`WINMAC_BIND_PLAN=1`, off unless set).
//!
//! `Recording::arguments_into` goes through the pipeline's root parameters for every stage of every draw: which of them
//! the stage sees, which of the shader's root views one is, whether that view is one of our own tables or a replaced
//! program's, then through every user-data word by its kind, and at the end through all resources the shader names for
//! those in tables. None of that changes from draw to draw. A [`StagePlan`] is what is left: the bytes that are always
//! the same, the places of the others in the order they were always filled, and the tables' slots by root parameter.
//!
//! A stage with anything out of the ordinary (a replaced program's tables and structures, a word written twice) has no
//! plan and is gone through as before.

use winmac_shader::emit::root::{ParamKind, Visibility};
use winmac_shader::emit::{ROOT_SRV_VIEW, ROOT_UAV_VIEW, ROOT_VIEW_OFFSET, USER_DISPATCH_THREADS, USER_FRAME_SECONDS, VIEW_STRIDES};
use winmac_shader::native::RootType;

use super::Translated;
use super::layout::Layout;
use crate::shader_replace;

/// Whether stages are gone through by their plans, and whether both ways are taken and compared (`check`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    On,
    Check,
}

/// `WINMAC_BIND_PLAN=0|1|check`.
pub(crate) fn mode() -> Mode {
    #[cfg(any(test, feature = "slotprobe"))]
    if let Some(mode) = FORCED.get() {
        return mode;
    }
    static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = match std::env::var("WINMAC_BIND_PLAN").ok().as_deref().map(str::trim) {
            None | Some("" | "0") => Mode::Off,
            Some("check") => Mode::Check,
            Some(_) => Mode::On,
        };
        if mode != Mode::Off && std::env::var_os("WINMAC_METAL_VIEW_BYTES").is_some() {
            tracing::warn!("WINMAC_BIND_PLAN ignored: WINMAC_METAL_VIEW_BYTES counts a program's binds as they were always made");
            return Mode::Off;
        }
        match mode {
            Mode::Off => {}
            Mode::On => tracing::info!("WINMAC_BIND_PLAN=1: stages' root arguments are made by plans kept with their pipelines"),
            Mode::Check => tracing::info!("WINMAC_BIND_PLAN=check: stages' root arguments are made both ways and compared"),
        }
        mode
    })
}

#[cfg(any(test, feature = "slotprobe"))]
thread_local! {
    pub(crate) static FORCED: std::cell::Cell<Option<Mode>> = const { std::cell::Cell::new(None) };
}

/// One of our own addresses a stage reads by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ours {
    /// The view heap twin's view-stride table, page table, view addresses and view marks.
    Strides,
    Pages,
    Addresses,
    Marks,
    /// The written-pages bitmap and the views' writes.
    Bitmap,
    Writes,
}

/// What a user-data word is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    /// `count` dwords of a root parameter's constants from dword `dword` on.
    Constants { dword: u32, count: u32 },
    /// A table's place in its heap.
    Table,
    /// Half a root view's address.
    Low,
    High,
    /// Its place in its wrap, and its wrap's view by index in the heap.
    Offset,
    Srv,
    Uav,
    /// Of the dispatch's thread counts.
    Threads { dword: u32 },
    /// The frame's time.
    Seconds,
}

/// One thing to fill in, at byte `at` of the arguments; `slot`: the title's root parameter it comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fill {
    /// The user-data words start: root views looked up before (an earlier stage's) do not count.
    Begin,
    Word { at: u32, slot: u8, word: Word },
    /// A root view's GPU address.
    View { at: u32, slot: u8, kind: ParamKind },
    Ours { at: u32, what: Ours },
}

/// The slots a shader names in the table of root parameter `slot`: `offsets[from..to]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Table {
    pub(crate) slot: u8,
    pub(crate) from: u32,
    pub(crate) to: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StagePlan {
    /// The arguments with zeros where something is filled in.
    pub(crate) bytes: Box<[u8]>,
    pub(crate) fills: Box<[Fill]>,
    /// In the order the shader names them.
    pub(crate) tables: Box<[Table]>,
    /// Bytes from the table's handle.
    pub(crate) offsets: Box<[u32]>,
}

impl StagePlan {
    /// The plan of stage `stage` (its shader's translation `t`) in `layout`; `samplers`: its static samplers' table.
    /// `None` where it is gone through as before.
    pub(crate) fn of(t: &Translated, layout: &Layout, stage: usize, visibility: Visibility, samplers: u64) -> Option<StagePlan> {
        let (host, binding) = (&t.host, layout.stages.get(stage)?);
        let seen = |v: Visibility| v == visibility || v == Visibility::All;
        let mut bytes: Vec<u8> = Vec::new();
        let mut fills = Vec::new();
        for (index, param) in layout.root.params.iter().enumerate() {
            if !seen(param.visibility) {
                continue;
            }
            let index = index as u32;
            if let ParamKind::Constants { dwords } = param.kind {
                let base = bytes.len();
                bytes.resize(base + dwords as usize * 4, 0);
                if binding.user_data.is_some_and(|(at, _)| at == index) {
                    fills.push(Fill::Begin);
                    words(host, base as u32, dwords, &mut fills)?;
                }
                continue;
            }
            let slot = [&binding.root_cbvs, &binding.root_srvs, &binding.root_uavs]
                .into_iter()
                .flatten()
                .find(|(_, at)| *at == index)
                .map(|(slot, _)| *slot);
            let what = match slot {
                Some(VIEW_STRIDES) if param.kind == ParamKind::Srv => Some(Ours::Strides),
                Some(slot) => {
                    let replaced = match param.kind {
                        ParamKind::Srv => {
                            matches!(slot, shader_replace::SLOT_TABLES | shader_replace::SLOT_SHIFTS)
                                || shader_replace::structure_view(host, slot).is_some()
                        }
                        ParamKind::Uav => shader_replace::positions_view(host, slot).is_some(),
                        _ => false,
                    };
                    if replaced {
                        return None;
                    }
                    None
                }
                None if binding.memory == Some(index) => Some(Ours::Pages),
                None if binding.memory_dirty == Some(index) => Some(Ours::Bitmap),
                None if binding.view_addresses == Some(index) => Some(Ours::Addresses),
                None if layout.marks.is_some_and(|(marks, _)| marks == index) => Some(Ours::Marks),
                None if layout.marks.is_some_and(|(_, writes)| writes == index) => Some(Ours::Writes),
                None => None,
            };
            // 8-byte entries at 8-byte offsets, as the converter lays them out after an odd count of constants.
            bytes.resize(bytes.len().next_multiple_of(8), 0);
            let at = bytes.len() as u32;
            match (what, slot) {
                (Some(what), _) => fills.push(Fill::Ours { at, what }),
                (None, Some(slot)) => fills.push(Fill::View { at, slot, kind: param.kind }),
                (None, None) => {}
            }
            bytes.extend([0; 8]);
        }
        if layout.root.samplers.iter().any(|s| seen(s.visibility)) {
            bytes.resize(bytes.len().next_multiple_of(8), 0);
            bytes.extend(samplers.to_le_bytes());
        }
        let mut tables: Vec<Table> = Vec::new();
        let mut offsets = Vec::new();
        for u in t.used.iter().filter(|u| u.root == RootType::Table) {
            let at = offsets.len() as u32;
            offsets.push(u.table_offset_dwords.checked_mul(4)?);
            match tables.last_mut() {
                Some(last) if last.slot == u.slot => last.to = at + 1,
                _ => tables.push(Table { slot: u.slot, from: at, to: at + 1 }),
            }
        }
        Some(StagePlan { bytes: bytes.into(), fills: fills.into(), tables: tables.into(), offsets: offsets.into() })
    }
}

/// The user-data words of `host` in a block of `dwords` at byte `base`, in their order.
fn words(host: &winmac_shader::emit::HostShader, base: u32, dwords: u32, fills: &mut Vec<Fill>) -> Option<()> {
    let mut taken = vec![false; dwords as usize];
    let first = fills.len();
    for u in &host.user_data {
        // A word past the block, or one written twice: as before.
        if std::mem::replace(taken.get_mut(u.index as usize)?, true) {
            return None;
        }
        let word = match u.root {
            RootType::Other(USER_DISPATCH_THREADS) => Word::Threads { dword: u.dword },
            RootType::Other(USER_FRAME_SECONDS) => Word::Seconds,
            // A replaced program's word.
            RootType::Other(kind) if shader_replace::host_word(kind).is_some() => return None,
            RootType::Descriptor => match u.dword {
                0 => Word::Low,
                1 => Word::High,
                ROOT_VIEW_OFFSET => Word::Offset,
                ROOT_SRV_VIEW => Word::Srv,
                ROOT_UAV_VIEW => Word::Uav,
                _ => continue,
            },
            RootType::Table => Word::Table,
            RootType::Constants => Word::Constants { dword: u.dword, count: 1 },
            // It reads 0.
            _ => continue,
        };
        let at = base + u.index * 4;
        if let Word::Constants { dword, .. } = word
            && fills.len() > first
            && let Some(Fill::Word { at: from, slot, word: Word::Constants { dword: first, count } }) = fills.last_mut()
            && *slot == u.slot
            && *first + *count == dword
            && *from + *count * 4 == at
        {
            *count += 1;
            continue;
        }
        fills.push(Fill::Word { at, slot: u.slot, word });
    }
    Some(())
}
