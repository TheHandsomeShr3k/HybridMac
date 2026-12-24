//! Pure-Rust LLVM 3.7 DXIL bitcode parser and M5 compute re-optimizer
//! (`WINMAC_M5_CODEX_REOPT=1`).
//!
//! Reads a DXBC container of our own making (no `STAT` chunk — DXC-compiled
//! HLSL replacements are left untouched), parses its LLVM 3.7 bitstream (both
//! unabbreviated and abbreviated records with `BLOCKINFO`) back into a
//! [`Module`], runs WinMac's bit-exact M5 compute passes, synchronises
//! `dx.entryPoints` `ShaderFlags` and `SFI0` feature flags with [`Module::uses`],
//! and re-emits a freshly signed DXBC container via [`container::build`].
//!
//! Any unsupported container layout or malformed bitcode returns `Err(...)` so
//! the caller falls back cleanly to the original replacement bytes.

use std::collections::HashMap;

use super::super::container;
use super::super::shader::{MEMORY_SPACE, ROOT_CBV_SPACE, VIEW_STRIDES, flags};
use super::{
    Attr, Bin, Block, Cast, Const, Func, Global, Inst, Md, MdDef, Module, Op, Rmw, Term, Ty,
    TypeDef, V, opt,
};

// Block IDs (LLVM 3.7 `LLVMBitCodes.h`).
const BLOCKINFO_BLOCK: u64 = 0;
const MODULE_BLOCK: u64 = 8;
const PARAMATTR_BLOCK: u64 = 9;
const PARAMATTR_GROUP_BLOCK: u64 = 10;
const CONSTANTS_BLOCK: u64 = 11;
const FUNCTION_BLOCK: u64 = 12;
const VALUE_SYMTAB_BLOCK: u64 = 14;
const METADATA_BLOCK: u64 = 15;
const TYPE_BLOCK: u64 = 17;

/// Re-optimises a compute DXBC container without `STAT` (`bytes`) using WinMac's
/// bit-exact M5 compute pass stack. Returns `Err(...)` for DXC HLSL containers
/// (`STAT` chunk present), non-compute stages, or any unsupported record.
pub fn reopt_compute_dxil(bytes: &[u8], bounds_off: bool) -> Result<Vec<u8>, &'static str> {
    reopt_compute_dxil_with_tgsm(bytes, bounds_off, 48, 2)
}

/// Re-optimises a compute DXBC container without `STAT` (`bytes`) using WinMac's
/// bit-exact M5 compute pass stack with explicit `tgsm_slots` (`0` disables TGSM
/// staging, honoring `--no-tgsm-spill`) and `tgsm_color` mode (`2` = 32-thread
/// `>= 6k`; `3` = unlocks 64-thread `<= 8 KiB` and compact `>= 2.5k` shaders).
pub fn reopt_compute_dxil_with_tgsm(
    bytes: &[u8],
    bounds_off: bool,
    tgsm_slots: u8,
    tgsm_color: u8,
) -> Result<Vec<u8>, &'static str> {
    reopt_compute_dxil_with_opts(bytes, bounds_off, tgsm_slots, tgsm_color, false, 0)
}

/// Re-optimises a compute DXBC container without `STAT` (`bytes`) using WinMac's
/// bit-exact M5 compute pass stack, optionally enabling `lazy_mat_sink`
/// (`WINMAC_M5_LAZY_MAT_SINK=1`) and `gather_opt` (`WINMAC_M5_GATHER_OPT=1|2|3`).
pub fn reopt_compute_dxil_with_opts(
    bytes: &[u8],
    bounds_off: bool,
    tgsm_slots: u8,
    tgsm_color: u8,
    lazy_mat_sink: bool,
    gather_opt: u8,
) -> Result<Vec<u8>, &'static str> {
    reopt_compute_dxil_v8(
        bytes,
        bounds_off,
        tgsm_slots,
        tgsm_color,
        lazy_mat_sink,
        gather_opt,
        5,
    )
}

/// Re-optimises a compute DXBC container without `STAT` (`bytes`) using WinMac's
/// bit-exact M5 compute pass stack including Wave-4 v8 options (`float_clean` up to
/// mode `6`, `tgsm_color` up to mode `4`, `gather_opt` up to mode `3`/`4`).
pub fn reopt_compute_dxil_v8(
    bytes: &[u8],
    bounds_off: bool,
    tgsm_slots: u8,
    tgsm_color: u8,
    lazy_mat_sink: bool,
    gather_opt: u8,
    float_clean: u8,
) -> Result<Vec<u8>, &'static str> {
    reopt_compute_dxil_v9(
        bytes,
        bounds_off,
        tgsm_slots,
        tgsm_color,
        lazy_mat_sink,
        false,
        gather_opt,
        float_clean,
        false,
        3,
        0,
    )
}

/// Re-optimises a compute DXBC container without `STAT` (`bytes`) using WinMac's
/// bit-exact Wave-5 M5 compute pass stack (`WINMAC_M5_CODEX_REOPT_V2=1` +
/// `WINMAC_M5_RAW_OR=1|2` + `WINMAC_M5_FLOAT_CLEAN=7` + `WINMAC_M5_GATHER_OPT=5`):
/// adds `stride_licm_and_fuse_diamonds`, `lazy_mat_sink_v2`, `remat_ro(remat_ro, false)`,
/// and terminal `low_or_opt(raw_or)` after `tgsm_spill`.
#[allow(clippy::too_many_arguments)]
pub fn reopt_compute_dxil_v9(
    bytes: &[u8],
    bounds_off: bool,
    tgsm_slots: u8,
    tgsm_color: u8,
    lazy_mat_sink: bool,
    lazy_mat_sink_v2: bool,
    gather_opt: u8,
    float_clean: u8,
    stride_licm: bool,
    remat_ro: u8,
    raw_or: u8,
) -> Result<Vec<u8>, &'static str> {
    reopt_compute_dxil_v10(
        bytes,
        bounds_off,
        tgsm_slots,
        tgsm_color,
        lazy_mat_sink,
        lazy_mat_sink_v2,
        gather_opt,
        float_clean,
        stride_licm,
        remat_ro,
        raw_or,
        false,
    )
}

/// Re-optimises a compute DXBC container without `STAT` (`bytes`) using WinMac's
/// bit-exact Wave-5 M5 compute pass stack including `WINMAC_M5_WATERFALL_V2=1`
/// (`waterfall_opt_v2`: Form-A/B/2D compute waterfall dissolution + `EQ`/`NE`
/// `u32_bounds_with_threads` folding + seed-identity `v_movrels` mux pruning).
#[allow(clippy::too_many_arguments)]
pub fn reopt_compute_dxil_v10(
    bytes: &[u8],
    bounds_off: bool,
    tgsm_slots: u8,
    tgsm_color: u8,
    lazy_mat_sink: bool,
    lazy_mat_sink_v2: bool,
    gather_opt: u8,
    float_clean: u8,
    stride_licm: bool,
    remat_ro: u8,
    raw_or: u8,
    waterfall_v2: bool,
) -> Result<Vec<u8>, &'static str> {
    reopt_compute_dxil_v11(
        bytes,
        bounds_off,
        tgsm_slots,
        tgsm_color,
        lazy_mat_sink,
        lazy_mat_sink_v2,
        gather_opt,
        float_clean,
        stride_licm,
        remat_ro,
        raw_or,
        waterfall_v2,
        false,
    )
}

/// Re-optimises a compute DXBC container without `STAT` (`bytes`) using WinMac's
/// bit-exact Wave-6 M5 compute pass stack including `WINMAC_M5_REMAT_CHEAP=1`
/// (`remat_cheap`), `WINMAC_M5_TGSM_COLOR=5`, and `WINMAC_M5_FLOAT_CLEAN=8`.
#[allow(clippy::too_many_arguments)]
pub fn reopt_compute_dxil_v11(
    bytes: &[u8],
    bounds_off: bool,
    tgsm_slots: u8,
    tgsm_color: u8,
    lazy_mat_sink: bool,
    lazy_mat_sink_v2: bool,
    gather_opt: u8,
    float_clean: u8,
    stride_licm: bool,
    remat_ro: u8,
    raw_or: u8,
    waterfall_v2: bool,
    remat_cheap: bool,
) -> Result<Vec<u8>, &'static str> {
    reopt_compute_dxil_v12(
        bytes,
        bounds_off,
        tgsm_slots,
        tgsm_color,
        lazy_mat_sink,
        lazy_mat_sink_v2,
        gather_opt,
        float_clean,
        stride_licm,
        remat_ro,
        raw_or,
        waterfall_v2,
        remat_cheap,
        false,
    )
}

/// Re-optimises a compute DXBC container without `STAT` (`bytes`) using WinMac's
/// bit-exact Wave-7 M5 compute pass stack including `WINMAC_M5_LOCKSTEP_BAR_FUSE=1`
/// (`lockstep_bar_fuse`: same-BB `waveActiveBallot` + duplicate exchange CSE,
/// CFG-proven WAR barrier elision, and same-BB independent exchange barrier batching).
#[allow(clippy::too_many_arguments)]
pub fn reopt_compute_dxil_v12(
    bytes: &[u8],
    bounds_off: bool,
    tgsm_slots: u8,
    tgsm_color: u8,
    lazy_mat_sink: bool,
    lazy_mat_sink_v2: bool,
    gather_opt: u8,
    float_clean: u8,
    stride_licm: bool,
    remat_ro: u8,
    raw_or: u8,
    waterfall_v2: bool,
    remat_cheap: bool,
    lockstep_bar_fuse: bool,
) -> Result<Vec<u8>, &'static str> {
    let chunks = parse_dxbc_chunks(bytes)?;
    // Skip DXC-compiled HLSL replacements (e.g. RT shaders that already ship `.m5opt.dxil`).
    if chunks.iter().any(|(tag, _)| tag == b"STAT") {
        return Err("DXC STAT chunk present");
    }
    let dxil_chunk = chunks
        .iter()
        .find(|(tag, _)| tag == b"DXIL")
        .map(|(_, data)| *data)
        .ok_or("missing DXIL chunk")?;
    if dxil_chunk.len() < 24 || &dxil_chunk[8..12] != b"DXIL" {
        return Err("invalid DXIL header");
    }
    let prog_ver = u32::from_le_bytes(dxil_chunk[0..4].try_into().unwrap());
    let stage_kind = prog_ver >> 16;
    if stage_kind != 5 {
        return Err("not a compute shader");
    }
    let dxil_ver = u32::from_le_bytes(dxil_chunk[12..16].try_into().unwrap());
    let bc_off = u32::from_le_bytes(dxil_chunk[16..20].try_into().unwrap()) as usize;
    let bc_size = u32::from_le_bytes(dxil_chunk[20..24].try_into().unwrap()) as usize;
    let bc_start = 8usize.checked_add(bc_off).ok_or("bitcode offset overflow")?;
    let bc_end = bc_start.checked_add(bc_size).ok_or("bitcode size overflow")?;
    if bc_end > dxil_chunk.len() {
        return Err("truncated DXIL bitcode");
    }
    let bc = &dxil_chunk[bc_start..bc_end];

    let mut module = parse_bitcode(bc)?;
    let threads = extract_compute_threads(&module);
    let has_lds = module.globals.iter().any(|g| g.space == 3);
    populate_host_tables(&mut module);

    // Bit-exact M5 compute optimisation stack (matches `Shader::finish` compute pipeline).
    module.optimise(opt::DEAD | opt::FOLD | opt::REUSE | opt::HOST_TABLES);
    if waterfall_v2 {
        module.waterfall_opt_v2(false, threads);
        module.optimise(opt::DEAD | opt::FOLD | opt::REUSE | opt::HOST_TABLES);
    }
    if stride_licm {
        module.stride_licm_and_fuse_diamonds();
    }
    module.lds_bounds_opt(threads);
    module.skin_unorm8();
    module.float_clean(float_clean.max(5));
    module.legacy_coil(false, false);
    module.narrow16_opt(4, false);
    module.light_descalar(2);
    module.lockstep_pingpong(threads);
    if lockstep_bar_fuse {
        module.lockstep_bar_fuse(threads);
    }
    if lazy_mat_sink_v2 {
        module.lazy_mat_sink_v2(threads);
    } else if lazy_mat_sink {
        module.lazy_mat_sink();
    }
    if gather_opt != 0 {
        let eff_gather = if bounds_off {
            gather_opt
        } else if gather_opt >= 5 {
            6
        } else if gather_opt >= 3 {
            4
        } else {
            gather_opt.min(1)
        };
        module.gather_opt(eff_gather, threads);
    }
    if bounds_off {
        module.wide_window_v2(8, threads);
    }
    module.remat_ro(remat_ro, false);
    if remat_cheap {
        module.remat_cheap(false);
    }
    if tgsm_slots != 0
        && let Some(wg) = threads
            .map(|t| t[0].saturating_mul(t[1]).saturating_mul(t[2]))
            .filter(|&n| n == 32 || (tgsm_color >= 3 && n == 64))
        && (!has_lds || tgsm_color == 6 || (tgsm_color == 7 && wg == 32))
    {
        module.tgsm_spill(tgsm_slots, tgsm_color.max(2), wg, false);
    }
    if raw_or != 0 {
        module.low_or_opt(raw_or);
    }
    module.optimise(opt::DEAD);

    let uses = module.uses();
    sync_entrypoint_shader_flags(&mut module, uses);

    let new_bc = module.write();
    let mut new_dxil = Vec::with_capacity(24 + new_bc.len());
    new_dxil.extend(prog_ver.to_le_bytes());
    new_dxil.extend((((24 + new_bc.len()) / 4) as u32).to_le_bytes());
    new_dxil.extend(b"DXIL");
    new_dxil.extend(dxil_ver.to_le_bytes());
    new_dxil.extend(16u32.to_le_bytes());
    new_dxil.extend((new_bc.len() as u32).to_le_bytes());
    new_dxil.extend(&new_bc);

    let new_hash = container::shader_hash(&new_dxil);
    let old_sfi0 = chunks
        .iter()
        .find(|(tag, _)| tag == b"SFI0")
        .and_then(|(_, d)| d.get(0..8))
        .map(|s| u64::from_le_bytes(s.try_into().unwrap()))
        .unwrap_or(0);
    let new_sfi0 = sync_sfi0_bits(old_sfi0, uses).to_le_bytes();

    let mut out_parts: Vec<(&[u8; 4], &[u8])> = Vec::with_capacity(chunks.len());
    for (tag, data) in &chunks {
        match tag {
            b"SFI0" => out_parts.push((b"SFI0", &new_sfi0)),
            b"HASH" => out_parts.push((b"HASH", &new_hash)),
            b"DXIL" => out_parts.push((b"DXIL", &new_dxil)),
            _ => out_parts.push((tag, data)),
        }
    }
    Ok(container::build(&out_parts))
}

fn parse_dxbc_chunks(bytes: &[u8]) -> Result<Vec<([u8; 4], &[u8])>, &'static str> {
    if bytes.len() < 32 || &bytes[0..4] != b"DXBC" {
        return Err("not a DXBC container");
    }
    let count = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
    let table_end = 32usize
        .checked_add(count.checked_mul(4).ok_or("chunk count overflow")?)
        .ok_or("chunk table overflow")?;
    if table_end > bytes.len() {
        return Err("truncated DXBC chunk table");
    }
    let mut chunks = Vec::with_capacity(count);
    for i in 0..count {
        let off = u32::from_le_bytes(bytes[32 + 4 * i..36 + 4 * i].try_into().unwrap()) as usize;
        if off + 8 > bytes.len() {
            return Err("truncated DXBC chunk header");
        }
        let tag: [u8; 4] = bytes[off..off + 4].try_into().unwrap();
        let size = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap()) as usize;
        let data_end = (off + 8).checked_add(size).ok_or("chunk size overflow")?;
        if data_end > bytes.len() {
            return Err("truncated DXBC chunk payload");
        }
        chunks.push((tag, &bytes[off + 8..data_end]));
    }
    Ok(chunks)
}

fn sync_sfi0_bits(mut features: u64, uses: super::Uses) -> u64 {
    for (bit, used) in [
        (0x4000u64, uses.wave),
        (0x8000, uses.int64),
        (0x4_0000, uses.native_half),
        (0x200_0000, uses.heap),
        (0x400_0000, uses.sampler_heap),
    ] {
        features = if used { features | bit } else { features & !bit };
    }
    features
}

fn md_as_u32(m: &Module, md: Md) -> Option<u32> {
    match m.mds.get(md.0 as usize)? {
        MdDef::Value(_, v) => m.int_value(*v).and_then(|x| u32::try_from(x).ok()),
        _ => None,
    }
}

fn md_as_u64(m: &Module, md: Md) -> Option<u64> {
    match m.mds.get(md.0 as usize)? {
        MdDef::Value(_, v) => m.int_value(*v).map(|x| x as u64),
        _ => None,
    }
}

fn extract_compute_threads(m: &Module) -> Option<[u32; 3]> {
    let (_, nodes) = m.named.iter().find(|(n, _)| n == "dx.entryPoints")?;
    let entry_md = *nodes.first()?;
    let MdDef::Node(entry_ops) = m.mds.get(entry_md.0 as usize)? else {
        return None;
    };
    let props_md = (*entry_ops.get(4)?)?;
    let MdDef::Node(props) = m.mds.get(props_md.0 as usize)? else {
        return None;
    };
    let mut k = 0;
    while k + 1 < props.len() {
        let tag = props[k].and_then(|md| md_as_u32(m, md));
        if tag == Some(4)
            && let Some(t_md) = props[k + 1]
            && let Some(MdDef::Node(dims)) = m.mds.get(t_md.0 as usize)
            && dims.len() == 3
        {
            let x = dims[0].and_then(|md| md_as_u32(m, md))?;
            let y = dims[1].and_then(|md| md_as_u32(m, md))?;
            let z = dims[2].and_then(|md| md_as_u32(m, md))?;
            return Some([x, y, z]);
        }
        k += 2;
    }
    None
}

fn sync_entrypoint_shader_flags(m: &mut Module, uses: super::Uses) {
    let Some(entry_md) = m
        .named
        .iter()
        .find(|(n, _)| n == "dx.entryPoints")
        .and_then(|(_, nodes)| nodes.first().copied())
    else {
        return;
    };
    let Some(props_md) = (match m.mds.get(entry_md.0 as usize) {
        Some(MdDef::Node(ops)) => ops.get(4).copied().flatten(),
        _ => None,
    }) else {
        return;
    };
    let mut tag0_val_slot: Option<(usize, u64)> = None;
    if let Some(MdDef::Node(props)) = m.mds.get(props_md.0 as usize) {
        let mut k = 0;
        while k + 1 < props.len() {
            if props[k].and_then(|md| md_as_u32(m, md)) == Some(0) {
                let old = props[k + 1]
                    .and_then(|md| md_as_u64(m, md))
                    .unwrap_or(0);
                tag0_val_slot = Some((k + 1, old));
                break;
            }
            k += 2;
        }
    }
    let mut new_flags = tag0_val_slot.map_or(0, |(_, f)| f);
    for (flag, used) in [
        (flags::RESOURCE_HEAP, uses.heap),
        (flags::SAMPLER_HEAP, uses.sampler_heap),
        (flags::WAVE_OPS, uses.wave),
        (flags::INT64, uses.int64),
        (flags::HALF_MATH, uses.native_half),
    ] {
        new_flags = if used {
            new_flags | flag
        } else {
            new_flags & !flag
        };
    }
    if let Some((slot, old)) = tag0_val_slot {
        if old == new_flags {
            return;
        }
        let i64t = m.int(64);
        let c = m.int_const(i64t, new_flags as i64);
        let md_v = m.md_value(c);
        if let Some(MdDef::Node(props)) = m.mds.get_mut(props_md.0 as usize) {
            props[slot] = Some(md_v);
        }
    } else if new_flags != 0 {
        let i32t = m.int(32);
        let tag0 = m.int_const(i32t, 0);
        let md_tag0 = m.md_value(tag0);
        let i64t = m.int(64);
        let c = m.int_const(i64t, new_flags as i64);
        let md_v = m.md_value(c);
        if let Some(MdDef::Node(props)) = m.mds.get_mut(props_md.0 as usize) {
            props.insert(0, Some(md_v));
            props.insert(0, Some(md_tag0));
        }
    }
}

/// Identifies immutable host-table SRV handles (`VIEW_STRIDES`, `MEMORY_SPACE`
/// read-only tables, and replacement `t252`/`t253` tables) for `HOST_TABLES` CSE.
fn populate_host_tables(m: &mut Module) {
    let mut raw_host = Vec::new();
    for (idx, inst) in m.insts.iter().enumerate() {
        let Op::Call(f, args) = &inst.op else { continue };
        let name = m.funcs[*f as usize].name.as_str();
        if name.starts_with("dx.op.createHandleFromBinding")
            && let Some([low, _, space, class]) = args.get(1).and_then(|&b| m.binding(b))
            && class == 0
        {
            let is_host = (space == u64::from(ROOT_CBV_SPACE)
                && matches!(low as u8, VIEW_STRIDES | 252 | 253))
                || (space == u64::from(MEMORY_SPACE) && low <= 2);
            if is_host {
                raw_host.push(V::Inst(idx as u32));
            }
        }
    }
    let mut all = raw_host.clone();
    for (idx, inst) in m.insts.iter().enumerate() {
        let Op::Call(f, args) = &inst.op else { continue };
        if m.funcs[*f as usize].name.starts_with("dx.op.annotateHandle")
            && args.get(1).is_some_and(|h| raw_host.contains(h))
        {
            all.push(V::Inst(idx as u32));
        }
    }
    m.host_tables = all;
}

// ---------------------------------------------------------------------------
// LLVM 3.7 Bitstream Reader
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn total_bits(&self) -> usize {
        self.data.len() * 8
    }

    fn read(&mut self, width: u32) -> Result<u64, &'static str> {
        if width == 0 {
            return Ok(0);
        }
        if width > 64 || self.bit_pos + width as usize > self.total_bits() {
            return Err("unexpected EOF in bitcode");
        }
        let mut out = 0u64;
        let mut done = 0u32;
        while done < width {
            let byte_idx = self.bit_pos >> 3;
            let bit_off = (self.bit_pos & 7) as u32;
            let take = (width - done).min(8 - bit_off);
            let mask = (1u64 << take) - 1;
            let chunk = (u64::from(self.data[byte_idx]) >> bit_off) & mask;
            out |= chunk << done;
            self.bit_pos += take as usize;
            done += take;
        }
        Ok(out)
    }

    fn vbr(&mut self, width: u32) -> Result<u64, &'static str> {
        if width < 2 || width > 32 {
            return Err("invalid VBR width");
        }
        let mut out = 0u64;
        let mut shift = 0u32;
        let hi = 1u64 << (width - 1);
        let lo_mask = hi - 1;
        loop {
            let chunk = self.read(width)?;
            if shift < 64 {
                out |= (chunk & lo_mask).wrapping_shl(shift);
            }
            if chunk & hi == 0 {
                return Ok(out);
            }
            shift = shift.saturating_add(width - 1);
            if shift > 70 {
                return Err("VBR overflow");
            }
        }
    }

    fn align32(&mut self) -> Result<(), &'static str> {
        let rem = self.bit_pos & 31;
        if rem != 0 {
            let next = self.bit_pos + (32 - rem);
            if next > self.total_bits() {
                return Err("unexpected EOF aligning bitcode");
            }
            self.bit_pos = next;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum AbbrevOp {
    Lit(u64),
    Fixed(u32),
    Vbr(u32),
    Array,
    Char6,
    Blob,
}

fn read_abbrev_def(r: &mut BitReader<'_>) -> Result<Vec<AbbrevOp>, &'static str> {
    let n = r.vbr(5)? as usize;
    let mut ops = Vec::with_capacity(n);
    for _ in 0..n {
        if r.read(1)? == 1 {
            ops.push(AbbrevOp::Lit(r.vbr(8)?));
        } else {
            match r.read(3)? {
                1 => ops.push(AbbrevOp::Fixed(r.vbr(5)? as u32)),
                2 => ops.push(AbbrevOp::Vbr(r.vbr(5)? as u32)),
                3 => ops.push(AbbrevOp::Array),
                4 => ops.push(AbbrevOp::Char6),
                5 => ops.push(AbbrevOp::Blob),
                _ => return Err("unsupported abbreviation encoding"),
            }
        }
    }
    Ok(ops)
}

fn decode_char6(c: u64) -> Result<u64, &'static str> {
    match c {
        0..=25 => Ok(u64::from(b'a') + c),
        26..=51 => Ok(u64::from(b'A') + (c - 26)),
        52..=61 => Ok(u64::from(b'0') + (c - 52)),
        62 => Ok(u64::from(b'.')),
        63 => Ok(u64::from(b'_')),
        _ => Err("invalid char6"),
    }
}

fn read_abbrev_scalar(r: &mut BitReader<'_>, op: AbbrevOp) -> Result<u64, &'static str> {
    match op {
        AbbrevOp::Lit(v) => Ok(v),
        AbbrevOp::Fixed(w) => r.read(w),
        AbbrevOp::Vbr(w) => r.vbr(w),
        AbbrevOp::Char6 => decode_char6(r.read(6)?),
        AbbrevOp::Array | AbbrevOp::Blob => Err("nested array/blob in abbrev"),
    }
}

fn read_abbrev_record(
    r: &mut BitReader<'_>,
    abbrev: &[AbbrevOp],
    out: &mut Vec<u64>,
) -> Result<u64, &'static str> {
    out.clear();
    let mut i = 0;
    while i < abbrev.len() {
        match abbrev[i] {
            AbbrevOp::Array => {
                let elem = *abbrev.get(i + 1).ok_or("dangling array abbrev")?;
                let count = r.vbr(6)? as usize;
                out.reserve(count);
                for _ in 0..count {
                    out.push(read_abbrev_scalar(r, elem)?);
                }
                i += 2;
            }
            AbbrevOp::Blob => {
                let count = r.vbr(6)? as usize;
                r.align32()?;
                out.reserve(count);
                for _ in 0..count {
                    out.push(r.read(8)?);
                }
                r.align32()?;
                i += 1;
            }
            op => {
                out.push(read_abbrev_scalar(r, op)?);
                i += 1;
            }
        }
    }
    if out.is_empty() {
        return Err("empty abbreviated record");
    }
    let code = out.remove(0);
    Ok(code)
}

fn decode_signed_vbr(x: u64) -> i64 {
    let mag = x >> 1;
    if x & 1 != 0 {
        mag.wrapping_neg() as i64
    } else {
        mag as i64
    }
}

fn ops_to_string(ops: &[u64]) -> Result<String, &'static str> {
    let mut bytes = Vec::with_capacity(ops.len());
    for &x in ops {
        bytes.push(u8::try_from(x).map_err(|_| "non-byte char in bitcode string")?);
    }
    String::from_utf8(bytes).map_err(|_| "non-UTF8 string in bitcode")
}

struct PendingGlobal {
    ty: Ty,
    ptr: Ty,
    space: u32,
    init_vid: Option<u32>,
}

struct PendingMdVal {
    md_idx: usize,
    ty: Ty,
    vid: u32,
}

struct Parser {
    m: Module,
    blockinfo_abbrevs: HashMap<u64, Vec<Vec<AbbrevOp>>>,
    /// Maps input bitcode type ID -> `Module` `Ty` (`None` for label/metadata types).
    raw_types: Vec<Option<Ty>>,
    pending_struct_name: Option<String>,
    /// `PARAMATTR_GROUP` id -> decoded `Option<Attr>`.
    attr_groups: HashMap<u64, Option<Attr>>,
    /// 1-based `PARAMATTR` list id -> decoded `Option<Attr>`.
    attr_lists: Vec<Option<Attr>>,
    pending_globals: Vec<PendingGlobal>,
    pending_global_inits: Vec<Option<u32>>,
    /// Forward-referenced `CST_CODE_AGGREGATE` constants resolved at `CONSTANTS_BLOCK` exit.
    pending_aggs: Vec<(u32, Ty, Vec<u64>)>,
    /// Input global/function value IDs -> symbol name from `VALUE_SYMTAB`.
    symtab: HashMap<u32, String>,
    /// `vid_to_v[abs_vid] = Some(V)` for globals, functions, constants, instructions.
    vid_to_v: Vec<Option<V>>,
    /// Number of globals + functions (fixed once `CONSTANTS_BLOCK` starts).
    const_base_vid: Option<usize>,
    /// Pending `MdDef::Value` entries whose `vid` may resolve after constants/globals.
    pending_md_vals: Vec<PendingMdVal>,
    pending_md_name: Option<String>,
    parsed_function_body: bool,
}

impl Parser {
    fn new() -> Self {
        Self {
            m: Module::default(),
            blockinfo_abbrevs: HashMap::new(),
            raw_types: Vec::new(),
            pending_struct_name: None,
            attr_groups: HashMap::new(),
            attr_lists: Vec::new(),
            pending_globals: Vec::new(),
            pending_global_inits: Vec::new(),
            pending_aggs: Vec::new(),
            symtab: HashMap::new(),
            vid_to_v: Vec::new(),
            const_base_vid: None,
            pending_md_vals: Vec::new(),
            pending_md_name: None,
            parsed_function_body: false,
        }
    }

    fn get_ty(&self, raw_id: u64) -> Result<Ty, &'static str> {
        self.raw_types
            .get(raw_id as usize)
            .copied()
            .flatten()
            .ok_or("invalid or unsupported type id")
    }

    fn zero_const(&mut self, ty: Ty) -> Result<V, &'static str> {
        match self.m.types[ty.0 as usize].clone() {
            TypeDef::Int(_) => Ok(self.m.int_const(ty, 0)),
            TypeDef::Float | TypeDef::Half => Ok(self.m.constant(ty, Const::Float(0))),
            TypeDef::Array(n, elem) => {
                let z = self.zero_const(elem)?;
                let fields = vec![z; n as usize];
                Ok(self.m.aggregate(ty, &fields))
            }
            TypeDef::Struct(_, fields) => {
                let mut zf = Vec::with_capacity(fields.len());
                for fty in fields {
                    zf.push(self.zero_const(fty)?);
                }
                Ok(self.m.aggregate(ty, &zf))
            }
            _ => Err("unsupported NULL constant type"),
        }
    }

    fn ensure_global_func_vids(&mut self) {
        if self.const_base_vid.is_some() {
            return;
        }
        let globals = std::mem::take(&mut self.pending_globals);
        let g_n = globals.len();
        let f_n = self.m.funcs.len();
        self.pending_global_inits.clear();
        self.m.globals.reserve(g_n);
        for pg in globals {
            self.pending_global_inits.push(pg.init_vid);
            self.m.globals.push(Global {
                name: String::new(),
                ty: pg.ty,
                ptr: pg.ptr,
                space: pg.space,
                init: None,
            });
        }
        self.vid_to_v.clear();
        for g in 0..g_n {
            self.vid_to_v.push(Some(V::Global(g as u32)));
        }
        for f in 0..f_n {
            self.vid_to_v.push(Some(V::Func(f as u32)));
        }
        self.const_base_vid = Some(g_n + f_n);
    }

    fn resolve_pending_aggs(&mut self) -> Result<(), &'static str> {
        let aggs = std::mem::take(&mut self.pending_aggs);
        for (ci, ty, elem_vids) in aggs {
            let mut ids = Vec::with_capacity(elem_vids.len());
            for elem_vid in elem_vids {
                let v = self
                    .vid_to_v
                    .get(elem_vid as usize)
                    .copied()
                    .flatten()
                    .ok_or("CST AGGREGATE bad element vid")?;
                let V::Const(ei) = v else {
                    return Err("CST AGGREGATE non-const element");
                };
                ids.push(ei);
            }
            let c = Const::Aggregate(ids);
            self.m.consts[ci as usize] = (ty, c.clone());
            self.m.const_ids.entry((ty, c)).or_insert(ci);
        }
        Ok(())
    }

    fn parse_block(
        &mut self,
        r: &mut BitReader<'_>,
        bid: u64,
        abw: u32,
        limit: usize,
    ) -> Result<(), &'static str> {
        if abw < 2 || abw > 32 {
            return Err("invalid abbrev width");
        }
        let mut abbrevs = self
            .blockinfo_abbrevs
            .get(&bid)
            .cloned()
            .unwrap_or_default();
        let mut bi_target: Option<u64> = None;
        let mut cur_const_ty: Option<Ty> = None;
        let mut cur_bb: usize = 0;
        let mut cur_vid: u32 = 0;
        let mut raw_phis: Vec<(u32, Vec<(u32, usize)>)> = Vec::new();
        let mut ops: Vec<u64> = Vec::new();

        if bid == CONSTANTS_BLOCK {
            self.ensure_global_func_vids();
        }
        if bid == FUNCTION_BLOCK {
            if self.parsed_function_body {
                return Err("multiple function bodies unsupported");
            }
            self.parsed_function_body = true;
            self.ensure_global_func_vids();
            cur_vid = self.vid_to_v.len() as u32;
        }

        while r.bit_pos + abw as usize <= limit {
            let aid = r.read(abw)?;
            match aid {
                0 => {
                    // END_BLOCK
                    r.align32()?;
                    if bid == CONSTANTS_BLOCK {
                        self.resolve_pending_aggs()?;
                    }
                    if bid == FUNCTION_BLOCK {
                        self.resolve_phis(&raw_phis)?;
                    }
                    return Ok(());
                }
                1 => {
                    // ENTER_SUBBLOCK
                    let sub_id = r.vbr(8)?;
                    let sub_abw = r.vbr(4)? as u32;
                    r.align32()?;
                    let sub_words = r.read(32)? as usize;
                    let sub_end = r
                        .bit_pos
                        .checked_add(sub_words.checked_mul(32).ok_or("subblock size overflow")?)
                        .ok_or("subblock end overflow")?;
                    if sub_end > limit {
                        return Err("subblock exceeds parent limit");
                    }
                    // Skip function-local VALUE_SYMTAB so local instruction names
                    // cannot overwrite module-level global/function names.
                    if bid == FUNCTION_BLOCK && sub_id == VALUE_SYMTAB_BLOCK {
                        r.bit_pos = sub_end;
                        continue;
                    }
                    self.parse_block(r, sub_id, sub_abw, sub_end)?;
                    if bid == FUNCTION_BLOCK && sub_id == CONSTANTS_BLOCK {
                        cur_vid = self.vid_to_v.len() as u32;
                    }
                    r.bit_pos = sub_end;
                }
                2 => {
                    // DEFINE_ABBREV
                    let ab = read_abbrev_def(r)?;
                    if bid == BLOCKINFO_BLOCK {
                        let target = bi_target.ok_or("BLOCKINFO abbrev without SETBID")?;
                        self.blockinfo_abbrevs.entry(target).or_default().push(ab);
                    } else {
                        abbrevs.push(ab);
                    }
                }
                _ => {
                    let code = if aid == 3 {
                        let c = r.vbr(6)?;
                        let n = r.vbr(6)? as usize;
                        ops.clear();
                        ops.reserve(n);
                        for _ in 0..n {
                            ops.push(r.vbr(6)?);
                        }
                        c
                    } else {
                        let idx = (aid - 4) as usize;
                        let ab = abbrevs.get(idx).ok_or("unknown abbrev id")?;
                        read_abbrev_record(r, ab, &mut ops)?
                    };
                    match bid {
                        BLOCKINFO_BLOCK => {
                            if code == 1 && let Some(&t) = ops.first() {
                                bi_target = Some(t);
                            }
                        }
                        PARAMATTR_GROUP_BLOCK => self.handle_paramattr_group(code, &ops)?,
                        PARAMATTR_BLOCK => self.handle_paramattr(code, &ops)?,
                        TYPE_BLOCK => self.handle_type(code, &ops)?,
                        MODULE_BLOCK => self.handle_module(code, &ops)?,
                        CONSTANTS_BLOCK => self.handle_const(code, &ops, &mut cur_const_ty)?,
                        METADATA_BLOCK => self.handle_metadata(code, &ops)?,
                        VALUE_SYMTAB_BLOCK => self.handle_symtab(code, &ops)?,
                        FUNCTION_BLOCK => self.handle_func_inst(
                            code,
                            &ops,
                            &mut cur_bb,
                            &mut cur_vid,
                            &mut raw_phis,
                        )?,
                        _ => {}
                    }
                }
            }
        }
        Err("block missing END_BLOCK")
    }

    fn handle_paramattr_group(&mut self, code: u64, ops: &[u64]) -> Result<(), &'static str> {
        if code != 3 || ops.len() < 2 {
            return Ok(());
        }
        let group_id = ops[0];
        // Only function-level attribute groups (`0xFFFF_FFFF`) apply to call effects;
        // parameter/return attribute groups must never promote a call to ReadOnly/ReadNone.
        if ops[1] != 0xFFFF_FFFF {
            self.attr_groups.insert(group_id, None);
            return Ok(());
        }
        let mut has_nodup = false;
        let mut has_readnone = false;
        let mut has_readonly = false;
        let mut has_nounwind = false;
        let mut k = 2;
        while k < ops.len() {
            match ops[k] {
                0 => {
                    if k + 1 >= ops.len() {
                        return Err("truncated enum attr in PARAMATTR_GROUP");
                    }
                    match ops[k + 1] {
                        12 => has_nodup = true,
                        18 => has_nounwind = true,
                        20 => has_readnone = true,
                        21 => has_readonly = true,
                        _ => {}
                    }
                    k += 2;
                }
                1 => {
                    if k + 2 >= ops.len() {
                        return Err("truncated int attr in PARAMATTR_GROUP");
                    }
                    k += 3;
                }
                3 => {
                    // String attribute: [3, chars..., 0]
                    k += 1;
                    while k < ops.len() && ops[k] != 0 {
                        k += 1;
                    }
                    if k >= ops.len() {
                        return Err("unterminated string attr in PARAMATTR_GROUP");
                    }
                    k += 1;
                }
                4 => {
                    // String key-value attribute: [4, key..., 0, val..., 0]
                    k += 1;
                    for _ in 0..2 {
                        while k < ops.len() && ops[k] != 0 {
                            k += 1;
                        }
                        if k >= ops.len() {
                            return Err("unterminated kv string attr in PARAMATTR_GROUP");
                        }
                        k += 1;
                    }
                }
                _ => return Err("unsupported PARAMATTR_GROUP entry kind"),
            }
        }
        let attr = if has_nodup {
            Some(Attr::NoDuplicate)
        } else if has_readnone {
            Some(Attr::ReadNone)
        } else if has_readonly {
            Some(Attr::ReadOnly)
        } else if has_nounwind {
            Some(Attr::NoUnwind)
        } else {
            None
        };
        self.attr_groups.insert(group_id, attr);
        Ok(())
    }

    fn handle_paramattr(&mut self, code: u64, ops: &[u64]) -> Result<(), &'static str> {
        if code == 1 {
            return Err("legacy PARAMATTR entry unsupported");
        }
        if code != 2 {
            return Ok(());
        }
        let mut resolved = None;
        for &gid in ops {
            if let Some(&Some(a)) = self.attr_groups.get(&gid) {
                resolved = Some(a);
                break;
            }
        }
        self.attr_lists.push(resolved);
        Ok(())
    }

    fn handle_type(&mut self, code: u64, ops: &[u64]) -> Result<(), &'static str> {
        match code {
            1 => {} // NUMENTRY
            2 => {
                let t = self.m.void();
                self.raw_types.push(Some(t));
            }
            3 => {
                let t = self.m.float();
                self.raw_types.push(Some(t));
            }
            5 | 16 => {
                // LABEL, METADATA — valid in TYPE_BLOCK but not Module value types.
                self.raw_types.push(None);
            }
            7 => {
                let bits = u32::try_from(*ops.first().ok_or("INT missing bits")?)
                    .map_err(|_| "INT width overflow")?;
                let t = self.m.int(bits);
                self.raw_types.push(Some(t));
            }
            8 => {
                let pointee = self.get_ty(*ops.first().ok_or("PTR missing pointee")?)?;
                let space = u32::try_from(ops.get(1).copied().unwrap_or(0))
                    .map_err(|_| "PTR space overflow")?;
                let t = self.m.ptr_in(pointee, space);
                self.raw_types.push(Some(t));
            }
            10 => {
                let t = self.m.half();
                self.raw_types.push(Some(t));
            }
            11 => {
                let n = u32::try_from(*ops.first().ok_or("ARRAY missing len")?)
                    .map_err(|_| "ARRAY len overflow")?;
                let elem = self.get_ty(*ops.get(1).ok_or("ARRAY missing elem")?)?;
                let t = self.m.array(n, elem);
                self.raw_types.push(Some(t));
            }
            18 => {
                // STRUCT_ANON: [ispacked, field_tys...]
                let mut fields = Vec::with_capacity(ops.len().saturating_sub(1));
                for &fid in ops.iter().skip(1) {
                    fields.push(self.get_ty(fid)?);
                }
                let t = self.m.ty(TypeDef::Struct(None, fields));
                self.raw_types.push(Some(t));
            }
            19 => {
                // STRUCT_NAME
                self.pending_struct_name = Some(ops_to_string(ops)?);
            }
            20 => {
                // STRUCT_NAMED: [ispacked, field_tys...]
                let name = self
                    .pending_struct_name
                    .take()
                    .ok_or("STRUCT_NAMED without STRUCT_NAME")?;
                let mut fields = Vec::with_capacity(ops.len().saturating_sub(1));
                for &fid in ops.iter().skip(1) {
                    fields.push(self.get_ty(fid)?);
                }
                let t = self.m.named_struct(&name, fields);
                self.raw_types.push(Some(t));
            }
            21 => {
                // FUNCTION: [isvararg, ret_ty, param_tys...]
                if ops.first().copied().unwrap_or(0) != 0 {
                    return Err("vararg function unsupported");
                }
                let ret = self.get_ty(*ops.get(1).ok_or("FUNC missing ret")?)?;
                let mut params = Vec::with_capacity(ops.len().saturating_sub(2));
                for &pid in ops.iter().skip(2) {
                    params.push(self.get_ty(pid)?);
                }
                let t = self.m.func_ty(ret, params);
                self.raw_types.push(Some(t));
            }
            _ => return Err("unsupported TYPE_BLOCK code"),
        }
        Ok(())
    }

    fn handle_module(&mut self, code: u64, ops: &[u64]) -> Result<(), &'static str> {
        match code {
            1 => {
                if ops.first().copied() != Some(1) {
                    return Err("unsupported bitcode VERSION");
                }
            }
            2 | 3 => {} // TRIPLE, DATALAYOUT (re-emitted canonically by Module::write)
            7 => {
                // GLOBALVAR: [ty, flags, init_id_plus_1, linkage, align, section...]
                if ops.len() < 4 {
                    return Err("short GLOBALVAR record");
                }
                if !self.m.funcs.is_empty() {
                    return Err("GLOBALVAR after FUNCTION unsupported");
                }
                let raw_ty = self.get_ty(ops[0])?;
                let flags = ops[1];
                let explicit_ty = (flags & 2) != 0;
                let is_const = (flags & 1) != 0;
                let (ty, ptr, space) = if explicit_ty {
                    let sp = (flags >> 2) as u32;
                    (raw_ty, self.m.ptr_in(raw_ty, sp), sp)
                } else if let TypeDef::Ptr(pointee, pspace) = self.m.types[raw_ty.0 as usize] {
                    (pointee, self.m.ptr_in(pointee, pspace), pspace)
                } else {
                    return Err("GLOBALVAR non-pointer implicit type");
                };
                let init_vid = if ops[2] > 0 {
                    Some(u32::try_from(ops[2] - 1).map_err(|_| "global init id overflow")?)
                } else {
                    None
                };
                if !is_const && init_vid.is_some() {
                    return Err("mutable initialized GLOBALVAR unsupported");
                }
                self.pending_globals.push(PendingGlobal {
                    ty,
                    ptr,
                    space,
                    init_vid,
                });
            }
            8 => {
                // FUNCTION: [ty, cc, isproto, linkage, paramattr, ...]
                if ops.len() < 5 {
                    return Err("short FUNCTION record");
                }
                let raw_ty = self.get_ty(ops[0])?;
                let fty = match self.m.types[raw_ty.0 as usize] {
                    TypeDef::Func(..) => raw_ty,
                    TypeDef::Ptr(inner, _)
                        if matches!(self.m.types[inner.0 as usize], TypeDef::Func(..)) =>
                    {
                        inner
                    }
                    _ => return Err("FUNCTION non-function type"),
                };
                // Ensure the function pointer type exists for `Module::type_of(V::Func(_))`.
                let _ = self.m.ptr(fty);
                let body = ops[2] == 0;
                let paramattr = ops[4] as usize;
                let attr = if paramattr > 0 {
                    self.attr_lists.get(paramattr - 1).copied().flatten()
                } else {
                    None
                };
                self.m.funcs.push(Func {
                    name: String::new(),
                    ty: fty,
                    attr,
                    body,
                });
            }
            _ => return Err("unsupported MODULE_BLOCK code"),
        }
        Ok(())
    }

    fn handle_const(
        &mut self,
        code: u64,
        ops: &[u64],
        cur_ty: &mut Option<Ty>,
    ) -> Result<(), &'static str> {
        match code {
            1 => {
                *cur_ty = Some(self.get_ty(*ops.first().ok_or("CST SETTYPE missing ty")?)?);
            }
            2 => {
                let ty = cur_ty.ok_or("CST NULL without SETTYPE")?;
                let v = self.zero_const(ty)?;
                self.vid_to_v.push(Some(v));
            }
            3 => {
                let ty = cur_ty.ok_or("CST UNDEF without SETTYPE")?;
                let v = self.m.undef(ty);
                self.vid_to_v.push(Some(v));
            }
            4 => {
                let ty = cur_ty.ok_or("CST INTEGER without SETTYPE")?;
                let raw = *ops.first().ok_or("CST INTEGER missing value")?;
                let v = self.m.int_const(ty, decode_signed_vbr(raw));
                self.vid_to_v.push(Some(v));
            }
            6 => {
                let ty = cur_ty.ok_or("CST FLOAT without SETTYPE")?;
                let bits = u32::try_from(*ops.first().ok_or("CST FLOAT missing bits")?)
                    .map_err(|_| "CST FLOAT bits overflow")?;
                let v = self.m.constant(ty, Const::Float(bits));
                self.vid_to_v.push(Some(v));
            }
            7 => {
                let ty = cur_ty.ok_or("CST AGGREGATE without SETTYPE")?;
                let all_ready = ops
                    .iter()
                    .all(|&ev| self.vid_to_v.get(ev as usize).and_then(|x| *x).is_some());
                if all_ready {
                    let mut fields = Vec::with_capacity(ops.len());
                    for &elem_vid in ops {
                        let v = self.vid_to_v[elem_vid as usize].unwrap();
                        if !matches!(v, V::Const(_)) {
                            return Err("CST AGGREGATE non-const element");
                        }
                        fields.push(v);
                    }
                    let v = self.m.aggregate(ty, &fields);
                    self.vid_to_v.push(Some(v));
                } else {
                    // Forward-referenced element (e.g. `fix_user_data_size` aggregate):
                    // reserve a dedicated constant slot and patch it at CONSTANTS_BLOCK exit.
                    let ci = self.m.consts.len() as u32;
                    self.m.consts.push((ty, Const::Undef));
                    self.vid_to_v.push(Some(V::Const(ci)));
                    self.pending_aggs.push((ci, ty, ops.to_vec()));
                }
            }
            _ => return Err("unsupported CONSTANTS_BLOCK code"),
        }
        Ok(())
    }

    fn handle_metadata(&mut self, code: u64, ops: &[u64]) -> Result<(), &'static str> {
        match code {
            1 => {
                let s = ops_to_string(ops)?;
                let _ = self.m.md_str(&s);
            }
            2 => {
                if ops.len() < 2 {
                    return Err("short METADATA_VALUE");
                }
                let ty = self.get_ty(ops[0])?;
                let vid = u32::try_from(ops[1]).map_err(|_| "METADATA_VALUE vid overflow")?;
                let md_idx = self.m.mds.len();
                self.m.mds.push(MdDef::Value(ty, V::Const(0)));
                self.pending_md_vals.push(PendingMdVal { md_idx, ty, vid });
            }
            3 => {
                let mut items = Vec::with_capacity(ops.len());
                for &o in ops {
                    items.push(if o == 0 {
                        None
                    } else {
                        Some(Md(u32::try_from(o - 1).map_err(|_| "MD node id overflow")?))
                    });
                }
                let _ = self.m.md_node(items);
            }
            4 => {
                self.pending_md_name = Some(ops_to_string(ops)?);
            }
            6 => {} // KIND (re-emitted canonically by Module::write)
            10 => {
                let name = self
                    .pending_md_name
                    .take()
                    .ok_or("NAMED_NODE without NAME")?;
                let mut nodes = Vec::with_capacity(ops.len());
                for &n in ops {
                    nodes.push(Md(u32::try_from(n).map_err(|_| "named MD id overflow")?));
                }
                self.m.named_md(&name, nodes);
            }
            _ => return Err("unsupported METADATA_BLOCK code"),
        }
        Ok(())
    }

    fn handle_symtab(&mut self, code: u64, ops: &[u64]) -> Result<(), &'static str> {
        if code == 1 && !ops.is_empty() {
            let vid = u32::try_from(ops[0]).map_err(|_| "symtab vid overflow")?;
            let name = ops_to_string(&ops[1..])?;
            self.symtab.insert(vid, name);
        }
        Ok(())
    }

    fn rel_v(&self, cur_vid: u32, delta: u64) -> Result<V, &'static str> {
        let d = u32::try_from(delta).map_err(|_| "rel vid overflow")?;
        let abs = cur_vid
            .checked_sub(d)
            .ok_or("forward reference outside PHI")?;
        self.vid_to_v
            .get(abs as usize)
            .copied()
            .flatten()
            .ok_or("dangling value reference")
    }

    fn record_inst(&mut self, bb: usize, ty: Ty, op: Op, cur_vid: &mut u32) -> V {
        let is_void = matches!(self.m.types[ty.0 as usize], TypeDef::Void);
        let v = self.m.push(bb, ty, op);
        if !is_void {
            self.vid_to_v.push(Some(v));
            *cur_vid += 1;
        }
        v
    }

    fn handle_func_inst(
        &mut self,
        code: u64,
        ops: &[u64],
        cur_bb: &mut usize,
        cur_vid: &mut u32,
        raw_phis: &mut Vec<(u32, Vec<(u32, usize)>)>,
    ) -> Result<(), &'static str> {
        if code != 1 && *cur_bb >= self.m.blocks.len() {
            return Err("instruction past declared blocks");
        }
        match code {
            1 => {
                // DECLAREBLOCKS
                let n = *ops.first().ok_or("DECLAREBLOCKS missing count")? as usize;
                self.m.blocks = vec![Block::default(); n];
                *cur_bb = 0;
            }
            2 => {
                // BINOP: [lhs, rhs, opcode, optional flags]
                if ops.len() < 3 {
                    return Err("short BINOP");
                }
                let a = self.rel_v(*cur_vid, ops[0])?;
                let b = self.rel_v(*cur_vid, ops[1])?;
                let bin = match ops[2] {
                    0 => Bin::Add,
                    1 => Bin::Sub,
                    2 => Bin::Mul,
                    3 => Bin::UDiv,
                    4 => Bin::SDiv,
                    5 => Bin::URem,
                    7 => Bin::Shl,
                    8 => Bin::LShr,
                    9 => Bin::AShr,
                    10 => Bin::And,
                    11 => Bin::Or,
                    12 => Bin::Xor,
                    _ => return Err("unsupported BINOP opcode"),
                };
                let ty = self.m.type_of(a);
                self.record_inst(*cur_bb, ty, Op::Bin(bin, a, b), cur_vid);
            }
            3 => {
                // CAST: [val, dst_ty, opcode]
                if ops.len() < 3 {
                    return Err("short CAST");
                }
                let v = self.rel_v(*cur_vid, ops[0])?;
                let dst = self.get_ty(ops[1])?;
                let cast = match ops[2] {
                    0 => Cast::Trunc,
                    1 => Cast::ZExt,
                    2 => Cast::SExt,
                    3 => Cast::FpToUi,
                    4 => Cast::FpToSi,
                    5 => Cast::UiToFp,
                    6 => Cast::SiToFp,
                    7 => Cast::FpTrunc,
                    11 => Cast::Bitcast,
                    _ => return Err("unsupported CAST opcode"),
                };
                self.record_inst(*cur_bb, dst, Op::Cast(cast, v), cur_vid);
            }
            10 => {
                // RET
                if !ops.is_empty() {
                    return Err("non-void RET unsupported");
                }
                if *cur_bb >= self.m.blocks.len() {
                    return Err("RET past declared blocks");
                }
                self.m.terminate(*cur_bb, Term::Ret);
                *cur_bb += 1;
            }
            11 => {
                // BR
                if *cur_bb >= self.m.blocks.len() {
                    return Err("BR past declared blocks");
                }
                if ops.len() == 1 {
                    let t = ops[0] as usize;
                    if t >= self.m.blocks.len() {
                        return Err("BR target out of range");
                    }
                    self.m.terminate(*cur_bb, Term::Br(t));
                } else if ops.len() == 3 {
                    let t = ops[0] as usize;
                    let f = ops[1] as usize;
                    if t >= self.m.blocks.len() || f >= self.m.blocks.len() {
                        return Err("CondBr target out of range");
                    }
                    let c = self.rel_v(*cur_vid, ops[2])?;
                    self.m.terminate(*cur_bb, Term::CondBr(c, t, f));
                } else {
                    return Err("invalid BR operand count");
                }
                *cur_bb += 1;
            }
            16 => {
                // PHI: [ty, (signed_delta, pred_bb)...]
                if ops.is_empty() || (ops.len() - 1) % 2 != 0 {
                    return Err("malformed PHI");
                }
                let ty = self.get_ty(ops[0])?;
                let inst_idx = self.m.insts.len() as u32;
                self.m.insts.push(Inst {
                    ty,
                    op: Op::Phi(Vec::new()),
                });
                self.m.blocks[*cur_bb].phis.push(inst_idx);
                let mut pairs = Vec::with_capacity((ops.len() - 1) / 2);
                let mut k = 1;
                while k + 1 < ops.len() {
                    let delta = decode_signed_vbr(ops[k]);
                    let abs = i64::from(*cur_vid) - delta;
                    let abs_u32 = u32::try_from(abs).map_err(|_| "negative PHI value id")?;
                    let pred_bb = ops[k + 1] as usize;
                    if pred_bb >= self.m.blocks.len() {
                        return Err("PHI pred block out of range");
                    }
                    pairs.push((abs_u32, pred_bb));
                    k += 2;
                }
                raw_phis.push((inst_idx, pairs));
                self.vid_to_v.push(Some(V::Inst(inst_idx)));
                *cur_vid += 1;
            }
            20 => {
                // LOAD: [ptr, (opt res_ty), align, vol]
                if ops.len() < 3 {
                    return Err("short LOAD");
                }
                let ptr = self.rel_v(*cur_vid, ops[0])?;
                let (ty, align, vol) = if ops.len() >= 4 {
                    (self.get_ty(ops[1])?, ops[2], ops[3])
                } else {
                    let t = match self.m.types[self.m.type_of(ptr).0 as usize] {
                        TypeDef::Ptr(inner, _) => inner,
                        _ => return Err("LOAD from non-pointer"),
                    };
                    (t, ops[1], ops[2])
                };
                if vol != 0 {
                    return Err("volatile LOAD unsupported");
                }
                if align != 0 && align != 3 {
                    return Err("unsupported LOAD alignment");
                }
                self.record_inst(*cur_bb, ty, Op::Load(ptr), cur_vid);
            }
            26 => {
                // EXTRACTVAL: [agg, idx0, ...]
                if ops.len() < 2 {
                    return Err("short EXTRACTVAL");
                }
                let mut cur = self.rel_v(*cur_vid, ops[0])?;
                for &idx_u64 in &ops[1..] {
                    let idx = u32::try_from(idx_u64).map_err(|_| "EXTRACTVAL index overflow")?;
                    let elem_ty = match &self.m.types[self.m.type_of(cur).0 as usize] {
                        TypeDef::Struct(_, fields) => *fields
                            .get(idx as usize)
                            .ok_or("EXTRACTVAL struct index OOB")?,
                        TypeDef::Array(_, t) => *t,
                        _ => return Err("EXTRACTVAL from non-aggregate"),
                    };
                    if ops.len() == 2 {
                        self.record_inst(*cur_bb, elem_ty, Op::Extract(cur, idx), cur_vid);
                    } else {
                        cur = self.m.push(*cur_bb, elem_ty, Op::Extract(cur, idx));
                    }
                }
                if ops.len() > 2 {
                    self.vid_to_v.push(Some(cur));
                    *cur_vid += 1;
                }
            }
            28 => {
                // CMP2: [lhs, rhs, pred]
                if ops.len() < 3 {
                    return Err("short CMP2");
                }
                let a = self.rel_v(*cur_vid, ops[0])?;
                let b = self.rel_v(*cur_vid, ops[1])?;
                let p = u8::try_from(ops[2]).map_err(|_| "CMP2 pred overflow")?;
                let i1t = self.m.int(1);
                self.record_inst(*cur_bb, i1t, Op::Cmp(p, a, b), cur_vid);
            }
            29 => {
                // VSELECT: [true_val, false_val, cond]
                if ops.len() < 3 {
                    return Err("short VSELECT");
                }
                let t = self.rel_v(*cur_vid, ops[0])?;
                let f = self.rel_v(*cur_vid, ops[1])?;
                let c = self.rel_v(*cur_vid, ops[2])?;
                let ty = self.m.type_of(t);
                self.record_inst(*cur_bb, ty, Op::Select(c, t, f), cur_vid);
            }
            34 => {
                // CALL: [paramattr, flags, (opt fty if flags & 1<<15), callee_rel, args...]
                if ops.len() < 3 {
                    return Err("short CALL");
                }
                let explicit_ty = (ops[1] & (1 << 15)) != 0;
                let callee_idx = if explicit_ty { 3 } else { 2 };
                if ops.len() <= callee_idx {
                    return Err("CALL missing callee");
                }
                let callee = self.rel_v(*cur_vid, ops[callee_idx])?;
                let V::Func(fid) = callee else {
                    return Err("indirect CALL unsupported");
                };
                let ret_ty = match self.m.types[self.m.funcs[fid as usize].ty.0 as usize] {
                    TypeDef::Func(ret, _) => ret,
                    _ => return Err("callee non-function type"),
                };
                let mut args = Vec::with_capacity(ops.len() - callee_idx - 1);
                for &d in &ops[callee_idx + 1..] {
                    args.push(self.rel_v(*cur_vid, d)?);
                }
                self.record_inst(*cur_bb, ret_ty, Op::Call(fid, args), cur_vid);
            }
            38 => {
                // ATOMICRMW: [ptr, val, op, vol, ordering, synchscope]
                if ops.len() < 3 {
                    return Err("short ATOMICRMW");
                }
                let ptr = self.rel_v(*cur_vid, ops[0])?;
                let val = self.rel_v(*cur_vid, ops[1])?;
                let rmw = match ops[2] {
                    0 => Rmw::Xchg,
                    1 => Rmw::Add,
                    2 => Rmw::Sub,
                    3 => Rmw::And,
                    5 => Rmw::Or,
                    6 => Rmw::Xor,
                    7 => Rmw::Max,
                    8 => Rmw::Min,
                    9 => Rmw::UMax,
                    10 => Rmw::UMin,
                    _ => return Err("unsupported ATOMICRMW op"),
                };
                let ty = self.m.type_of(val);
                self.record_inst(*cur_bb, ty, Op::AtomicRmw(rmw, ptr, val), cur_vid);
            }
            43 => {
                // GEP: [inbounds, elem_ty, ptr_rel, idx_rel...]
                if ops.len() < 3 {
                    return Err("short GEP");
                }
                let elem_ty = self.get_ty(ops[1])?;
                let ptr = self.rel_v(*cur_vid, ops[2])?;
                let space = match self.m.types[self.m.type_of(ptr).0 as usize] {
                    TypeDef::Ptr(_, sp) => sp,
                    _ => return Err("GEP on non-pointer"),
                };
                let mut idxs = Vec::with_capacity(ops.len() - 3);
                for &d in &ops[3..] {
                    idxs.push(self.rel_v(*cur_vid, d)?);
                }
                let mut cur_ty = elem_ty;
                for &idx_v in idxs.iter().skip(1) {
                    cur_ty = match &self.m.types[cur_ty.0 as usize] {
                        TypeDef::Array(_, inner) => *inner,
                        TypeDef::Struct(_, fields) => {
                            let k = self
                                .m
                                .int_value(idx_v)
                                .and_then(|x| usize::try_from(x).ok())
                                .ok_or("non-const struct GEP index")?;
                            *fields.get(k).ok_or("struct GEP index OOB")?
                        }
                        _ => return Err("GEP stepping into scalar"),
                    };
                }
                let res_ty = self.m.ptr_in(cur_ty, space);
                self.record_inst(*cur_bb, res_ty, Op::Gep(elem_ty, ptr, idxs), cur_vid);
            }
            44 => {
                // STORE: [ptr, val, align, vol]
                if ops.len() < 4 {
                    return Err("short STORE");
                }
                if ops[3] != 0 {
                    return Err("volatile STORE unsupported");
                }
                if ops[2] != 0 && ops[2] != 3 {
                    return Err("unsupported STORE alignment");
                }
                let ptr = self.rel_v(*cur_vid, ops[0])?;
                let val = self.rel_v(*cur_vid, ops[1])?;
                let void = self.m.void();
                self.record_inst(*cur_bb, void, Op::Store(ptr, val), cur_vid);
            }
            46 => {
                // CMPXCHG: [ptr, cmp, new, vol, succ_ord, synchscope, fail_ord, weak]
                if ops.len() < 3 {
                    return Err("short CMPXCHG");
                }
                let ptr = self.rel_v(*cur_vid, ops[0])?;
                let cmp = self.rel_v(*cur_vid, ops[1])?;
                let new = self.rel_v(*cur_vid, ops[2])?;
                let i1t = self.m.int(1);
                let val_ty = self.m.type_of(new);
                let pair = self.m.ty(TypeDef::Struct(None, vec![val_ty, i1t]));
                self.record_inst(*cur_bb, pair, Op::CmpXchg(ptr, cmp, new), cur_vid);
            }
            _ => return Err("unsupported FUNCTION_BLOCK opcode"),
        }
        Ok(())
    }

    fn resolve_phis(&mut self, raw_phis: &[(u32, Vec<(u32, usize)>)]) -> Result<(), &'static str> {
        for (inst_idx, pairs) in raw_phis {
            let mut incoming = Vec::with_capacity(pairs.len());
            for &(abs_vid, pred_bb) in pairs {
                let v = self
                    .vid_to_v
                    .get(abs_vid as usize)
                    .copied()
                    .flatten()
                    .ok_or("unresolved PHI incoming value")?;
                incoming.push((v, pred_bb));
            }
            self.m.insts[*inst_idx as usize].op = Op::Phi(incoming);
        }
        Ok(())
    }

    fn finalize(mut self) -> Result<Module, &'static str> {
        if !self.parsed_function_body {
            return Err("missing function body");
        }
        self.resolve_pending_aggs()?;
        // Finalize globals (resolving constant initialisers + symbol names).
        let g_n = self.m.globals.len();
        for (g_idx, init_vid) in self.pending_global_inits.into_iter().enumerate() {
            self.m.globals[g_idx].name = self
                .symtab
                .get(&(g_idx as u32))
                .cloned()
                .unwrap_or_else(|| format!("g{g_idx}"));
            self.m.globals[g_idx].init = match init_vid {
                Some(vid) => match self.vid_to_v.get(vid as usize).copied().flatten() {
                    Some(V::Const(ci)) => Some(ci),
                    _ => return Err("global init not a constant"),
                },
                None => None,
            };
        }
        // Finalize function names + `func_ids` lookup map.
        for (f_idx, f) in self.m.funcs.iter_mut().enumerate() {
            let vid = (g_n + f_idx) as u32;
            f.name = self
                .symtab
                .get(&vid)
                .cloned()
                .ok_or("unnamed function in bitcode")?;
            self.m.func_ids.insert(f.name.clone(), f_idx as u32);
        }
        // Resolve `METADATA_VALUE` operands.
        for pm in self.pending_md_vals {
            let v = self
                .vid_to_v
                .get(pm.vid as usize)
                .copied()
                .flatten()
                .ok_or("unresolved METADATA_VALUE operand")?;
            self.m.mds[pm.md_idx] = MdDef::Value(pm.ty, v);
        }
        Ok(self.m)
    }
}

pub(crate) fn parse_bitcode(bc: &[u8]) -> Result<Module, &'static str> {
    if bc.len() < 8 || &bc[0..4] != b"BC\xC0\xDE" {
        return Err("invalid LLVM bitcode magic");
    }
    let mut r = BitReader::new(bc);
    r.bit_pos = 32;
    let limit = r.total_bits();
    let mut p = Parser::new();
    while r.bit_pos + 2 <= limit {
        let aid = r.read(2)?;
        if aid != 1 {
            return Err("expected top-level ENTER_SUBBLOCK");
        }
        let sub_id = r.vbr(8)?;
        let sub_abw = r.vbr(4)? as u32;
        r.align32()?;
        let sub_words = r.read(32)? as usize;
        let sub_end = r
            .bit_pos
            .checked_add(sub_words.checked_mul(32).ok_or("top subblock overflow")?)
            .ok_or("top subblock end overflow")?;
        if sub_end > limit {
            return Err("top subblock past EOF");
        }
        p.parse_block(&mut r, sub_id, sub_abw, sub_end)?;
        r.bit_pos = sub_end;
    }
    p.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::pred;
    use crate::emit::shader::Shader;

    fn build_compute_container_with_f16_chain() -> Vec<u8> {
        let mut s = Shader::new(false);
        s.threads = Some([32, 1, 1]);
        let b = s.entry;
        let f32t = s.t.f32;
        let i32t = s.t.i32;
        let i16t = s.m.int(16);
        let h = s.root_srv_handle(0);
        let u = s.root_uav_handle(0, false);
        let z0 = s.m.i32(0);
        let k2 = s.m.i32(2);
        let tid = s.op(b, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[z0]);
        let off = s.m.bin(b, Bin::Shl, tid, k2);
        let iu = s.m.undef(i32t);
        let mask1 = s.m.i8(1);
        let four = s.m.i32(4);
        let ld = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h, off, iu, mask1, four],
        );
        let x = s.m.extract(b, ld, 0);
        // Convert f32 -> legacy f16 -> f32 -> fadd -> legacy f16 (narrow16 target).
        let x16 = s.op(b, "legacyF32ToF16", Attr::ReadNone, i32t, 130, &[x]);
        let xf = s.op(b, "legacyF16ToF32", Attr::ReadNone, f32t, 131, &[x16]);
        let one = s.m.f32(1.0f32.to_bits());
        let sum = s.m.bin(b, Bin::Add, xf, one);
        let out16 = s.op(b, "legacyF32ToF16", Attr::ReadNone, i32t, 130, &[sum]);
        let _ = s.m.cast(b, Cast::Trunc, out16, i16t);
        let out_f = s.m.cast(b, Cast::Bitcast, out16, f32t);
        let fu = s.m.undef(f32t);
        let _ = s.op(
            b,
            "rawBufferStore.f32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[u, off, iu, out_f, fu, fu, fu, mask1, four],
        );
        s.m.terminate(b, Term::Ret);
        s.finish()
    }

    #[test]
    fn reopt_round_trips_and_syncs_sfi0_half_math() {
        let orig = build_compute_container_with_f16_chain();
        let reopt = reopt_compute_dxil(&orig, true).expect("reopt should succeed");
        // Reparse the emitted container + bitcode cleanly.
        let chunks = parse_dxbc_chunks(&reopt).expect("valid DXBC");
        let dxil = chunks
            .iter()
            .find(|(t, _)| t == b"DXIL")
            .map(|(_, d)| *d)
            .expect("DXIL chunk");
        let bc_size = u32::from_le_bytes(dxil[20..24].try_into().unwrap()) as usize;
        let m2 = parse_bitcode(&dxil[24..24 + bc_size]).expect("valid re-emitted bitcode");
        assert_eq!(extract_compute_threads(&m2), Some([32, 1, 1]));
        let uses = m2.uses();
        let sfi0 = chunks
            .iter()
            .find(|(t, _)| t == b"SFI0")
            .map(|(_, d)| u64::from_le_bytes(d[0..8].try_into().unwrap()))
            .expect("SFI0 chunk");
        assert_eq!(sfi0 & 0x4_0000 != 0, uses.native_half);
        // Verify DXBC MD5 hash matches container::hash.
        assert_eq!(&reopt[4..20], &container::hash(&reopt[20..]));
    }

    #[test]
    fn reopt_skips_stat_chunk_and_rejects_malformed() {
        assert!(reopt_compute_dxil(b"not dxbc", true).is_err());
        let with_stat = container::build(&[
            (b"SFI0", &[0u8; 8]),
            (b"STAT", b"dxc"),
            (b"DXIL", &[0u8; 32]),
        ]);
        assert_eq!(
            reopt_compute_dxil(&with_stat, true).unwrap_err(),
            "DXC STAT chunk present"
        );
    }

    #[test]
    fn reopt_handles_forward_phi_and_legacy_mul_cleanup() {
        let mut s = Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let b0 = s.entry;
        let b_loop = s.m.new_block();
        let b_exit = s.m.new_block();
        let f32t = s.t.f32;
        let i32t = s.t.i32;
        let h = s.root_srv_handle(0);
        let u = s.root_uav_handle(0, false);
        let zero_i = s.m.i32(0);
        let one_i = s.m.i32(1);
        let four_i = s.m.i32(4);
        let iu = s.m.undef(i32t);
        let fu = s.m.undef(f32t);
        let mask1 = s.m.i8(1);
        s.m.terminate(b0, Term::Br(b_loop));

        let iv = s.m.phi(b_loop, i32t);
        let acc = s.m.phi(b_loop, f32t);
        let k2 = s.m.i32(2);
        let off = s.m.bin(b_loop, Bin::Shl, iv, k2);
        let ld = s.op(
            b_loop,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h, off, iu, mask1, four_i],
        );
        let x = s.m.extract(b_loop, ld, 0);
        // Flushed signed `SiToFp` input in a loop + nonzero constant 2.0 fed into `FAbs` (SOZ-insensitive!).
        let xf = s.m.cast(b_loop, Cast::SiToFp, iv, f32t);
        let two_f = s.m.f32(2.0f32.to_bits());
        let zero_f = s.m.f32(0.0f32.to_bits());
        let min_norm = s.m.f32(0x0080_0000);
        let ax = s.op(b_loop, "unary.f32", Attr::ReadNone, f32t, 6, &[xf]);
        let xz = s.m.cmp(b_loop, pred::OLT, ax, min_norm);
        let prod = s.m.bin(b_loop, Bin::Mul, xf, two_f);
        let lmul = s.m.select(b_loop, xz, zero_f, prod);
        let abs_lmul = s.op(b_loop, "unary.f32", Attr::ReadNone, f32t, 6, &[lmul]);
        let sum_x = s.m.bin(b_loop, Bin::Add, x, abs_lmul);
        let next_acc = s.m.bin(b_loop, Bin::Add, acc, sum_x);
        let next_iv = s.m.bin(b_loop, Bin::Add, iv, one_i);
        let cont = s.m.cmp(b_loop, pred::IULT, next_iv, four_i);
        s.m.terminate(b_loop, Term::CondBr(cont, b_loop, b_exit));
        s.m.set_phi(iv, vec![(zero_i, b0), (next_iv, b_loop)]);
        s.m.set_phi(acc, vec![(zero_f, b0), (next_acc, b_loop)]);

        let _ = s.op(
            b_exit,
            "rawBufferStore.f32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[u, zero_i, iu, next_acc, fu, fu, fu, mask1, four_i],
        );
        s.m.terminate(b_exit, Term::Ret);
        let orig = s.finish();

        let reopt = reopt_compute_dxil(&orig, true).expect("reopt with loop/phi should succeed");
        let chunks = parse_dxbc_chunks(&reopt).expect("valid DXBC");
        let dxil = chunks
            .iter()
            .find(|(t, _)| t == b"DXIL")
            .map(|(_, d)| *d)
            .unwrap();
        let bc_size = u32::from_le_bytes(dxil[20..24].try_into().unwrap()) as usize;
        let m2 = parse_bitcode(&dxil[24..24 + bc_size]).expect("valid re-emitted bitcode");
        // Verify the SOZ-insensitive legacy_mul select was collapsed by float_clean(4).
        let selects = m2
            .blocks
            .iter()
            .flat_map(|blk| &blk.body)
            .filter(|&&i| matches!(m2.insts[i as usize].op, Op::Select(..)))
            .count();
        assert_eq!(selects, 0, "float_clean(4) should collapse SOZ legacy_mul");
    }

    #[test]
    fn reopt_handles_function_local_constants_block() {
        use crate::emit::bitcode::Writer;

        // Build minimal LLVM 3.7 bitcode with a CONSTANTS_BLOCK nested INSIDE FUNCTION_BLOCK
        // (as llvm-as writes it for some hand-written programs).
        let mut w = Writer::default();
        w.bytes(b"BC\xC0\xDE");
        w.enter(MODULE_BLOCK, 3);
        w.record(1, &[1]); // VERSION = 1
        w.enter(TYPE_BLOCK, 4);
        w.record(1, &[4]); // 4 types: 0=void, 1=i32, 2=fn()->void, 3=fn(i32)->void
        w.record(2, &[]);
        w.record(7, &[32]);
        w.record(21, &[0, 0]);
        w.record(21, &[0, 0, 1]);
        w.exit();
        w.record(8, &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // vid 0: main (body)
        w.record(8, &[3, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // vid 1: sink (decl)
        w.enter(VALUE_SYMTAB_BLOCK, 4);
        w.record(1, &[0, b'm' as u64, b'a' as u64, b'i' as u64, b'n' as u64]);
        w.record(1, &[1, b's' as u64, b'i' as u64, b'n' as u64, b'k' as u64]);
        w.exit();
        w.enter(FUNCTION_BLOCK, 4);
        w.record(1, &[1]); // DECLAREBLOCKS 1
        // Function-local CONSTANTS_BLOCK: defines vid 2 = i32(42), vid 3 = i32(7).
        w.enter(CONSTANTS_BLOCK, 4);
        w.record(1, &[1]); // SETTYPE i32
        w.record(4, &[42 << 1]); // INTEGER 42 -> vid 2
        w.record(4, &[7 << 1]); // INTEGER 7 -> vid 3
        w.exit();
        // Function-local VALUE_SYMTAB_BLOCK (must be skipped, not overwrite vid 0/1!).
        w.enter(VALUE_SYMTAB_BLOCK, 4);
        w.record(1, &[0, b'b' as u64, b'a' as u64, b'd' as u64]);
        w.exit();
        // cur_vid MUST now be 4: add(vid 2, vid 3) -> rel deltas (2, 1) -> vid 4.
        w.record(2, &[2, 1, 0]); // BINOP Add -> vid 4
        // call sink(vid 4): cur_vid=5, callee=vid 1 (delta 4), arg=vid 4 (delta 1).
        w.record(34, &[0, 1 << 15, 3, 4, 1]);
        w.record(10, &[]); // RET
        w.exit();
        w.exit();
        let bc = w.finish();

        let m = parse_bitcode(&bc).expect("function-local CONSTANTS_BLOCK must parse");
        assert_eq!(m.funcs[0].name, "main");
        assert_eq!(m.funcs[1].name, "sink");
        let add_i = m.blocks[0].body[0];
        let Op::Bin(Bin::Add, a, b) = m.insts[add_i as usize].op else {
            panic!("expected Add");
        };
        assert_eq!(m.int_value(a), Some(42));
        assert_eq!(m.int_value(b), Some(7));
    }

    #[test]
    fn reopt_handles_lds_global_and_forward_const_aggregate() {
        let mut s = Shader::new(false);
        s.threads = Some([64, 1, 1]);
        s.lds_dwords = 64;
        let b = s.entry;
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        // User-data CBV triggers `fix_user_data_size`, producing a forward-referenced
        // CST_CODE_AGGREGATE in the emitted bitcode.
        let ud = s.user_data_handle();
        let zero = s.m.i32(0);
        let four = s.m.i32(4);
        let mask1 = s.m.i8(1);
        let tid = s.op(b, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
        let cb = s.op(b, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[ud, zero]);
        let w = s.m.extract(b, cb, 0);
        s.user_data = 4;
        let lds = s.lds();
        let ptr = s.m.element(b, lds, tid);
        s.m.store(b, ptr, w);
        let ld = s.m.load(b, ptr);
        let u = s.root_uav_handle(0, false);
        let iu = s.m.undef(i32t);
        let fu = s.m.undef(f32t);
        let ld_f = s.m.cast(b, Cast::Bitcast, ld, f32t);
        let _ = s.op(
            b,
            "rawBufferStore.f32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[u, zero, iu, ld_f, fu, fu, fu, mask1, four],
        );
        s.m.terminate(b, Term::Ret);
        let orig = s.finish();

        let reopt = reopt_compute_dxil(&orig, true)
            .expect("LDS global + forward aggregate must reopt cleanly");
        let chunks = parse_dxbc_chunks(&reopt).expect("valid DXBC");
        let dxil = chunks
            .iter()
            .find(|(t, _)| t == b"DXIL")
            .map(|(_, d)| *d)
            .unwrap();
        let bc_size = u32::from_le_bytes(dxil[20..24].try_into().unwrap()) as usize;
        let m2 = parse_bitcode(&dxil[24..24 + bc_size]).expect("valid re-emitted bitcode");
        assert_eq!(m2.globals.len(), 1);
        assert_eq!(m2.globals[0].space, 3);
    }

    #[test]
    fn reopt_v9_applies_low_or_and_preserves_valid_dxbc() {
        let mut s = Shader::new(false);
        s.threads = Some([32, 1, 1]);
        let b = s.entry;
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        let zero = s.m.i32(0);
        let four = s.m.i32(4);
        let mask1 = s.m.i8(1);
        let iu = s.m.undef(i32t);
        let fu = s.m.undef(f32t);
        let tid = s.op(b, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
        let base = s.m.bin(b, Bin::Shl, tid, four);
        let addr4 = s.m.bin(b, Bin::Add, base, four);
        let srv = s.root_srv_handle(0);
        let uav = s.root_uav_handle(0, false);
        let ld0 = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[srv, base, iu, mask1, four],
        );
        let ld4 = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[srv, addr4, iu, mask1, four],
        );
        let x0 = s.m.extract(b, ld0, 0);
        let x4 = s.m.extract(b, ld4, 0);
        let sum = s.m.bin(b, Bin::Add, x0, x4);
        let _ = s.op(
            b,
            "rawBufferStore.f32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[uav, zero, iu, sum, fu, fu, fu, mask1, four],
        );
        s.m.terminate(b, Term::Ret);
        let orig = s.finish();

        // Use `bounds_off = false` so `wide_window_v2` leaves both scalar loads intact
        // and `low_or_opt` deterministically rewrites `Add(base, 4)` -> `Or(base, 4)`.
        let reopt = reopt_compute_dxil_v9(
            &orig, false, 0, 2, true, true, 5, 7, true, 4, 1,
        )
        .expect("reopt_compute_dxil_v9 must succeed");
        assert_eq!(&reopt[4..20], &container::hash(&reopt[20..]));
        let chunks = parse_dxbc_chunks(&reopt).expect("valid DXBC");
        let dxil = chunks
            .iter()
            .find(|(t, _)| t == b"DXIL")
            .map(|(_, d)| *d)
            .unwrap();
        let bc_size = u32::from_le_bytes(dxil[20..24].try_into().unwrap()) as usize;
        let m2 = parse_bitcode(&dxil[24..24 + bc_size]).expect("valid re-emitted bitcode");
        opt::check::ssa(&m2).expect("reopt v9 must preserve valid SSA");
        let has_or4 = m2.insts.iter().any(|inst| {
            matches!(inst.op, Op::Bin(Bin::Or, _, rhs) if m2.int_value(rhs) == Some(4))
        });
        assert!(has_or4, "reopt v9 must rewrite aligned rawBufferLoad Add(base, 4) to Or(base, 4)");
    }

    #[test]
    fn reopt_v10_collapses_compute_form_a_waterfall_and_clears_wave_sfi0() {
        use crate::emit::bitcode::pred;
        let mut s = Shader::new(false);
        s.threads = Some([32, 1, 1]);
        let i32t = s.t.i32;
        let iu = s.m.undef(i32t);
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let two = s.m.i32(2);
        let four = s.m.i32(4);
        let cap = s.m.i32(16384);
        let mask1 = s.m.i8(1);

        let b0 = s.entry;
        let b_loop = s.m.new_block();
        let b_exit = s.m.new_block();
        let tid = s.op(b0, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
        let own = s.m.bin(b0, Bin::Shl, tid, two);
        s.m.terminate(b0, Term::Br(b_loop));

        let iter = s.m.phi(b_loop, i32t);
        let acc = s.m.phi(b_loop, i32t);
        let wrlf = s.op(b_loop, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own]);
        let m_eq = s.m.cmp(b_loop, pred::EQ, wrlf, own);
        let is0 = s.m.cmp(b_loop, pred::EQ, wrlf, zero);
        let r0 = s.m.select(b_loop, is0, four, zero);
        let is1 = s.m.cmp(b_loop, pred::EQ, wrlf, one); // impossible (`kz & 1 != 0`)
        let r1 = s.m.select(b_loop, is1, two, r0);
        let acc_next = s.m.select(b_loop, m_eq, r1, acc);
        let iter_next = s.m.bin(b_loop, Bin::Add, iter, one);
        let ge = s.m.cmp(b_loop, pred::IUGE, iter_next, cap);
        let done = s.m.bin(b_loop, Bin::Or, m_eq, ge);
        s.m.terminate(b_loop, Term::CondBr(done, b_exit, b_loop));
        s.m.set_phi(iter, vec![(zero, b0), (iter_next, b_loop)]);
        s.m.set_phi(acc, vec![(zero, b0), (acc_next, b_loop)]);

        let uav = s.root_uav_handle(0, false);
        let _ = s.op(
            b_exit,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[uav, zero, iu, acc_next, iu, iu, iu, mask1, four],
        );
        s.m.terminate(b_exit, Term::Ret);
        let orig = s.finish();

        // With `waterfall_v2 = false`, `waveReadLaneFirst` and `SFI0` `0x4000` remain.
        let reopt_off = reopt_compute_dxil_v10(
            &orig, false, 0, 2, true, true, 5, 7, true, 4, 1, false,
        )
        .expect("reopt_compute_dxil_v10(off) must succeed");
        let chunks_off = parse_dxbc_chunks(&reopt_off).unwrap();
        let sfi0_off = u64::from_le_bytes(
            chunks_off
                .iter()
                .find(|(t, _)| t == b"SFI0")
                .unwrap()
                .1[0..8]
                .try_into()
                .unwrap(),
        );
        assert_ne!(sfi0_off & 0x4000, 0, "SFI0 WAVE_OPS must stay set when waterfall_v2 is off");

        // With `waterfall_v2 = true`, the Form-A waterfall and `wrlf == 1` arm dissolve and `SFI0` `0x4000` clears.
        let reopt_on = reopt_compute_dxil_v10(
            &orig, false, 0, 2, true, true, 5, 7, true, 4, 1, true,
        )
        .expect("reopt_compute_dxil_v10(on) must succeed");
        assert_eq!(&reopt_on[4..20], &container::hash(&reopt_on[20..]));
        let chunks_on = parse_dxbc_chunks(&reopt_on).unwrap();
        let sfi0_on = u64::from_le_bytes(
            chunks_on
                .iter()
                .find(|(t, _)| t == b"SFI0")
                .unwrap()
                .1[0..8]
                .try_into()
                .unwrap(),
        );
        assert_eq!(sfi0_on & 0x4000, 0, "SFI0 WAVE_OPS must clear once waveReadLaneFirst dissolves");
        let dxil = chunks_on
            .iter()
            .find(|(t, _)| t == b"DXIL")
            .map(|(_, d)| *d)
            .unwrap();
        let bc_size = u32::from_le_bytes(dxil[20..24].try_into().unwrap()) as usize;
        let m2 = parse_bitcode(&dxil[24..24 + bc_size]).expect("valid re-emitted bitcode");
        opt::check::ssa(&m2).expect("reopt v10 must preserve valid SSA");
        assert_eq!(m2.written_calls("dx.op.waveReadLaneFirst.i32"), 0);
        assert_eq!(m2.written_shape().0, 1, "merged into 1 straight-line block");
    }

    #[test]
    fn reopt_all_real_codex_dxils_when_dir_set() {
        let Ok(dir) = std::env::var("WINMAC_TEST_CODEX_DIR") else {
            return;
        };
        let mut ok_count = 0usize;
        let mut stat_skip = 0usize;
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("read WINMAC_TEST_CODEX_DIR")
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(".compute.dxil"))
            })
            .collect();
        entries.sort();
        for path in entries {
            let bytes = std::fs::read(&path).expect("read dxil");
            match reopt_compute_dxil(&bytes, true) {
                Ok(reopt) => {
                    let c = crate::Container::parse(&reopt)
                        .unwrap_or_else(|e| panic!("{}: Container::parse failed: {e}", path.display()));
                    let dxil_part = c.part(crate::FourCC(*b"DXIL")).expect("DXIL part");
                    let _ = crate::DxilProgram::parse(dxil_part.data)
                        .unwrap_or_else(|e| panic!("{}: DxilProgram::parse failed: {e}", path.display()));
                    assert_eq!(&reopt[4..20], &container::hash(&reopt[20..]));
                    let chunks = parse_dxbc_chunks(&reopt).expect("valid DXBC");
                    let dxil = chunks.iter().find(|(t, _)| t == b"DXIL").unwrap().1;
                    let bc_size = u32::from_le_bytes(dxil[20..24].try_into().unwrap()) as usize;
                    let m2 = parse_bitcode(&dxil[24..24 + bc_size])
                        .unwrap_or_else(|e| panic!("{}: re-parse failed: {e}", path.display()));
                    let sfi0 = chunks
                        .iter()
                        .find(|(t, _)| t == b"SFI0")
                        .map(|(_, d)| u64::from_le_bytes(d[0..8].try_into().unwrap()))
                        .unwrap_or(0);
                    assert_eq!(sfi0 & 0x4_0000 != 0, m2.uses().native_half);
                    ok_count += 1;
                }
                Err("DXC STAT chunk present") => stat_skip += 1,
                Err(why) => panic!("{}: unexpected reopt error: {why}", path.display()),
            }
        }
        assert!(ok_count >= 21, "expected >=21 real Codex DXILs, got ok={ok_count} stat={stat_skip}");
        eprintln!("REAL_CODEX_REOPT_PASS: ok={ok_count} stat_skip={stat_skip}");
    }
}
