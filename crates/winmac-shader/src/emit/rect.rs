//! The console's rectangle lists on the host. A rectangle comes as three
//! corners in any order (the blits put the right angle at `v1`, the tiled
//! lighting at `v0`), and the hardware adds the fourth opposite the right
//! angle `vc`, at `va + vb - vc`, for the position and every attribute. The
//! host has no such primitive; a geometry shader made for the vertex shader
//! that feeds it takes each triangle `(v0, v1, v2)`, finds the right angle
//! opposite its longest side, and emits the triangle with its completion
//! `(va, vb, v3)` (`va` before `vc`, `vb` after it), both turning the same
//! way. Integer outputs (which can only be flat) keep `va`'s value at the
//! fourth corner.

use super::bitcode::{Attr, Bin, Term, V, pred};
use super::shader::Shader;
use crate::ShaderError;
use crate::dxbc::{Container, FourCC, u32_at};

/// Which of a rectangle's three corners (x and y of each) holds the right
/// angle: the one opposite the longest side, else (ties, NaN) `1`. The
/// geometry shader of [`rectangle_gs`] makes the same choice on the GPU.
pub fn right_angle(xy: [[f32; 2]; 3]) -> usize {
    let side = |i: usize, j: usize| {
        let (dx, dy) = (xy[i][0] - xy[j][0], xy[i][1] - xy[j][1]);
        dx * dx + dy * dy
    };
    let (d12, d20, d01) = (side(1, 2), side(2, 0), side(0, 1));
    if d12 > d20 && d12 > d01 {
        0
    } else if d01 > d12 && d01 > d20 {
        2
    } else {
        1
    }
}

/// The geometry shader that completes the rectangles of the vertex shader
/// container `vs` (its output signature is the shader's input and output).
pub fn rectangle_gs(vs: &[u8]) -> Result<Vec<u8>, ShaderError> {
    let c = Container::parse(vs)?;
    let part = c
        .part(FourCC::OSG1)
        .ok_or(ShaderError::Malformed("a vertex shader without outputs"))?;
    let mut elements = super::signature(part.data)?;
    elements.retain(|e| e.row.is_some());
    for e in &mut elements {
        e.usage = (1 << e.cols) - 1;
    }
    let mut s = Shader::new(false);
    s.gs = Some(6);
    let b = s.entry;
    // Corner k's values, element by element, component by component.
    let mut corners: Vec<Vec<Vec<super::bitcode::V>>> = Vec::new();
    for k in 0..3u32 {
        let mut values = Vec::new();
        for (id, e) in elements.iter().enumerate() {
            let (ty, suffix) = if e.comp == 9 {
                (s.t.f32, ".f32")
            } else {
                (s.t.i32, ".i32")
            };
            let mut comps = Vec::new();
            for col in 0..e.cols {
                let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), s.m.i32(k)];
                comps.push(s.op(b, &format!("loadInput{suffix}"), Attr::ReadNone, ty, 4, &args));
            }
            values.push(comps);
        }
        corners.push(values);
    }
    // The right angle, as [`right_angle`] picks it from the position.
    let position = elements
        .iter()
        .position(|e| e.kind == 3 && e.cols >= 2 && e.comp == 9)
        .ok_or(ShaderError::Malformed("a rectangle list without a position"))?;
    let side = |s: &mut Shader, i: usize, j: usize| {
        let mut sum = None;
        for (&p, &q) in corners[i][position].iter().zip(&corners[j][position]).take(2) {
            let d = s.m.bin(b, Bin::Sub, p, q);
            let sq = s.m.bin(b, Bin::Mul, d, d);
            sum = Some(match sum {
                Some(x) => s.m.bin(b, Bin::Add, x, sq),
                None => sq,
            });
        }
        sum.expect("two columns")
    };
    let (d12, d20, d01) = (side(&mut s, 1, 2), side(&mut s, 2, 0), side(&mut s, 0, 1));
    let longest = |s: &mut Shader, d: V, others: [V; 2]| {
        let [x, y] = others.map(|o| s.m.cmp(b, pred::OGT, d, o));
        s.m.bin(b, Bin::And, x, y)
    };
    let (at0, at2) = (longest(&mut s, d12, [d20, d01]), longest(&mut s, d01, [d12, d20]));
    // `x0` if the right angle is at v0, `x2` if at v2, else `x1`.
    let pick = |s: &mut Shader, [x0, x1, x2]: [V; 3]| {
        let x = s.m.select(b, at2, x2, x1);
        s.m.select(b, at0, x0, x)
    };
    // The completing triangle (va, vb, v3), element by element.
    let mut second: [Vec<Vec<V>>; 3] = Default::default();
    for (id, e) in elements.iter().enumerate() {
        let mut cols: [Vec<V>; 3] = Default::default();
        let [c0, c1, c2] = [0, 1, 2].map(|k| &corners[k][id]);
        for ((&v0, &v1), &v2) in c0.iter().zip(c1).zip(c2) {
            let va = pick(&mut s, [v2, v0, v1]);
            let vb = pick(&mut s, [v1, v2, v0]);
            let v3 = if e.comp == 9 {
                let vc = pick(&mut s, [v0, v1, v2]);
                let sum = s.m.bin(b, Bin::Add, va, vb);
                s.m.bin(b, Bin::Sub, sum, vc)
            } else {
                va
            };
            for (k, v) in [va, vb, v3].into_iter().enumerate() {
                cols[k].push(v);
            }
        }
        for (k, c) in cols.into_iter().enumerate() {
            second[k].push(c);
        }
    }
    corners.extend(second);
    for triangle in [[0, 1, 2], [3, 4, 5]] {
        for k in triangle {
            for (id, e) in elements.iter().enumerate() {
                let suffix = if e.comp == 9 { ".f32" } else { ".i32" };
                for col in 0..e.cols {
                    let v = corners[k][id][usize::from(col)];
                    let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), v];
                    s.op(b, &format!("storeOutput{suffix}"), Attr::NoUnwind, s.t.void, 5, &args);
                }
            }
            let stream = [s.m.i8(0)];
            s.op(b, "emitStream", Attr::NoUnwind, s.t.void, 97, &stream);
        }
        let stream = [s.m.i8(0)];
        s.op(b, "cutStream", Attr::NoUnwind, s.t.void, 98, &stream);
    }
    s.inputs = elements.clone();
    s.outputs = elements;
    s.m.terminate(b, Term::Ret);
    Ok(s.finish())
}

/// Returns `Some(flat_mask)` for a paired pixel shader (bit `r * 4 + c` set iff
/// row `r < 32`, column `c < 4` is a `Constant`/`nointerpolation` input in
/// `PSV0`), or `None` if direct rect-VS must fall back to GS emulation (PS reads
/// `SV_PrimitiveID`, has an unreadable/missing `PSV0`, or has a flat input on
/// `row >= 32`). Unallocated system values (`f.row.is_none()`, e.g.
/// `SV_IsFrontFace`) carry no VS->PS row and are skipped. For `None` (depth-only
/// pass), returns `Some(0)`.
pub fn rect_direct_flat_mask(ps: Option<&[u8]>) -> Option<u128> {
    let Some(ps_bytes) = ps else {
        return Some(0);
    };
    let c = Container::parse(ps_bytes).ok()?;
    if let Some(isg) = c.part(FourCC::ISG1) {
        let elems = super::signature(isg.data).ok()?;
        if elems.iter().any(|e| e.kind == 10) {
            return None; // Conservative fallback when PS reads SV_PrimitiveID.
        }
    }
    let flat_ps = psv_flat_inputs(ps_bytes)?;
    let mut mask = 0u128;
    for f in flat_ps {
        if f.kind == 10 {
            return None;
        }
        let Some((r, fc, fcols)) = f.row else {
            // Unallocated system values (e.g. `SV_IsFrontFace` kind == 13)
            // have no VS->PS interpolation row; `SV_PrimitiveID` was rejected above.
            continue;
        };
        if r >= 32 {
            return None;
        }
        let end_col = (fc.saturating_add(fcols)).min(4);
        for col in fc..end_col {
            mask |= 1u128 << (r * 4 + u32::from(col));
        }
    }
    Some(mask)
}

/// Computes per-VS-output flatness booleans (integer outputs `comp != 9`, or
/// float outputs marked `Constant`/`nointerpolation` in `ps`'s `PSV0`), or
/// `None` if `ps` fails [`rect_direct_flat_mask`].
pub(crate) fn rect_direct_output_flats(
    outputs: &[super::container::SigElement],
    ps: Option<&[u8]>,
) -> Option<Vec<bool>> {
    let _ = rect_direct_flat_mask(ps)?;
    let flat_ps = match ps {
        Some(ps_bytes) => psv_flat_inputs(ps_bytes)?,
        None => Vec::new(),
    };
    Some(
        outputs
            .iter()
            .map(|e| {
                if e.comp != 9 {
                    return true;
                }
                if e.kind == 3 {
                    return false;
                }
                flat_ps.iter().any(|f| {
                    let sem_match = f.kind == e.kind
                        && f.index == e.index
                        && (e.kind != 0 || f.name.eq_ignore_ascii_case(&e.name));
                    let row_match = match (e.row, f.row) {
                        (Some(er), Some((fr, fc, fcols))) => {
                            er == fr && e.col < fc + fcols && fc < e.col + e.cols
                        }
                        _ => false,
                    };
                    sem_match || row_match
                })
            })
            .collect(),
    )
}

/// One input signature element read from a pixel shader's `PSV0` table that
/// uses `Constant` (`nointerpolation`, `interp == 1`) interpolation.
struct PsvFlatInput {
    kind: u8,
    name: String,
    index: u32,
    row: Option<(u32, u8, u8)>,
}

/// Parses `PSV0` of pixel container `ps` and returns all input elements whose
/// interpolation mode is `1` (`Constant` / `nointerpolation`), or `None` if
/// `PSV0` is absent or malformed.
fn psv_flat_inputs(ps: &[u8]) -> Option<Vec<PsvFlatInput>> {
    let c = Container::parse(ps).ok()?;
    let p = c.part(FourCC::PSV0)?.data;
    let mut pos = 0usize;
    let info_sz = u32_at(p, pos).ok()? as usize;
    pos = pos.checked_add(4)?;
    if info_sz < 36 || pos.checked_add(info_sz)? > p.len() {
        return None;
    }
    let info = &p[pos..pos + info_sz];
    pos += info_sz;
    let in_cnt = usize::from(info[28]);
    let out_cnt = usize::from(info[29]);
    let prim_cnt = usize::from(info[30]);
    let bind_cnt = u32_at(p, pos).ok()? as usize;
    pos = pos.checked_add(4)?;
    if bind_cnt > 0 {
        let bind_sz = u32_at(p, pos).ok()? as usize;
        pos = pos.checked_add(4)?.checked_add(bind_cnt.checked_mul(bind_sz)?)?;
        if pos > p.len() {
            return None;
        }
    }
    let str_len = u32_at(p, pos).ok()? as usize;
    pos = pos.checked_add(4)?;
    let strings = p.get(pos..pos.checked_add(str_len)?)?;
    pos += str_len;
    let idx_cnt = u32_at(p, pos).ok()? as usize;
    pos = pos.checked_add(4)?;
    let idx_bytes = idx_cnt.checked_mul(4)?;
    let idx_slice = p.get(pos..pos.checked_add(idx_bytes)?)?;
    pos += idx_bytes;
    let mut flat = Vec::new();
    if in_cnt + out_cnt + prim_cnt > 0 {
        let el_sz = u32_at(p, pos).ok()? as usize;
        pos = pos.checked_add(4)?;
        if el_sz < 14 || pos.checked_add((in_cnt + out_cnt + prim_cnt).checked_mul(el_sz)?)? > p.len() {
            return None;
        }
        for i in 0..in_cnt {
            let e = &p[pos + i * el_sz..pos + (i + 1) * el_sz];
            let interp = e[13];
            if interp != 1 {
                continue;
            }
            let noff = u32_at(e, 0).ok()? as usize;
            let ipos = u32_at(e, 4).ok()? as usize;
            let start_row = u32::from(e[9]);
            let cols_alloc = e[10];
            let kind = e[11];
            let name = strings
                .get(noff..)?
                .split(|&b| b == 0)
                .next()
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default();
            let index = if ipos < idx_cnt {
                u32_at(idx_slice, ipos * 4).ok()?
            } else {
                0
            };
            let row = (cols_alloc & 0x40 != 0).then_some((
                start_row,
                (cols_alloc >> 4) & 3,
                (cols_alloc & 0xf).max(1),
            ));
            flat.push(PsvFlatInput { kind, name, index, row });
        }
    }
    Some(flat)
}

/// Geometry shader that completes each rectangle of `vs` as a single 4-vertex
/// triangle strip (`maxvertexcount(4)`, `[vc, vb, va, v3]` + 1 `cutStream`)
/// instead of two separate 3-vertex triangles (`maxvertexcount(6)`).
///
/// Preserves winding, directed diagonal edge `(va, vb)`, and exact provoking
/// vertices (`v0` on triangle 0, `va` on triangle 1 under every odd-strip
/// convention) for both integer outputs (`comp != 9`) and `nointerpolation`
/// float outputs (`interp == 1` in `ps`'s `PSV0`) by emitting `[v0, va, va, va]`.
/// Falls back to [`rectangle_gs`] if `ps` is present with an unreadable `PSV0`
/// and `vs` exports any arbitrary float element.
pub fn rectangle_gs_strip(vs: &[u8], ps: Option<&[u8]>) -> Result<Vec<u8>, ShaderError> {
    let c = Container::parse(vs)?;
    let part = c
        .part(FourCC::OSG1)
        .ok_or(ShaderError::Malformed("a vertex shader without outputs"))?;
    let mut elements = super::signature(part.data)?;
    elements.retain(|e| e.row.is_some());
    let flat_ps = match ps {
        Some(ps_bytes) => match psv_flat_inputs(ps_bytes) {
            Some(f) => f,
            None => {
                if elements.iter().any(|e| e.kind == 0 && e.comp == 9) {
                    return rectangle_gs(vs);
                }
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let is_flat = |e: &super::container::SigElement| -> bool {
        if e.comp != 9 {
            return true;
        }
        if e.kind == 3 {
            return false;
        }
        flat_ps.iter().any(|f| {
            let sem_match = f.kind == e.kind
                && f.index == e.index
                && (e.kind != 0 || f.name.eq_ignore_ascii_case(&e.name));
            let row_match = match (e.row, f.row) {
                (Some(er), Some((fr, fc, fcols))) => {
                    er == fr && e.col < fc + fcols && fc < e.col + e.cols
                }
                _ => false,
            };
            sem_match || row_match
        })
    };
    for e in &mut elements {
        e.usage = (1 << e.cols) - 1;
    }
    let mut s = Shader::new(false);
    s.gs = Some(4);
    let b = s.entry;
    let mut corners: Vec<Vec<Vec<super::bitcode::V>>> = Vec::new();
    for k in 0..3u32 {
        let mut values = Vec::new();
        for (id, e) in elements.iter().enumerate() {
            let (ty, suffix) = if e.comp == 9 { (s.t.f32, ".f32") } else { (s.t.i32, ".i32") };
            let mut comps = Vec::new();
            for col in 0..e.cols {
                let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), s.m.i32(k)];
                comps.push(s.op(b, &format!("loadInput{suffix}"), Attr::ReadNone, ty, 4, &args));
            }
            values.push(comps);
        }
        corners.push(values);
    }
    let position = elements
        .iter()
        .position(|e| e.kind == 3 && e.cols >= 2 && e.comp == 9)
        .ok_or(ShaderError::Malformed("a rectangle list without a position"))?;
    let side = |s: &mut Shader, i: usize, j: usize| {
        let mut sum = None;
        for (&p, &q) in corners[i][position].iter().zip(&corners[j][position]).take(2) {
            let d = s.m.bin(b, Bin::Sub, p, q);
            let sq = s.m.bin(b, Bin::Mul, d, d);
            sum = Some(match sum {
                Some(x) => s.m.bin(b, Bin::Add, x, sq),
                None => sq,
            });
        }
        sum.expect("two columns")
    };
    let (d12, d20, d01) = (side(&mut s, 1, 2), side(&mut s, 2, 0), side(&mut s, 0, 1));
    let longest = |s: &mut Shader, d: V, others: [V; 2]| {
        let [x, y] = others.map(|o| s.m.cmp(b, pred::OGT, d, o));
        s.m.bin(b, Bin::And, x, y)
    };
    let (at0, at2) = (longest(&mut s, d12, [d20, d01]), longest(&mut s, d01, [d12, d20]));
    let pick = |s: &mut Shader, [x0, x1, x2]: [V; 3]| {
        let x = s.m.select(b, at2, x2, x1);
        s.m.select(b, at0, x0, x)
    };
    let mut strip: [Vec<Vec<V>>; 4] = Default::default();
    for (id, e) in elements.iter().enumerate() {
        let flat = is_flat(e);
        let mut cols: [Vec<V>; 4] = Default::default();
        let [c0, c1, c2] = [0, 1, 2].map(|k| &corners[k][id]);
        for ((&v0, &v1), &v2) in c0.iter().zip(c1).zip(c2) {
            let va = pick(&mut s, [v2, v0, v1]);
            let verts = if flat {
                [v0, va, va, va]
            } else {
                let vb = pick(&mut s, [v1, v2, v0]);
                let vc = pick(&mut s, [v0, v1, v2]);
                let sum = s.m.bin(b, Bin::Add, va, vb);
                let v3 = s.m.bin(b, Bin::Sub, sum, vc);
                [vc, vb, va, v3]
            };
            for (k, v) in verts.into_iter().enumerate() {
                cols[k].push(v);
            }
        }
        for (k, c) in cols.into_iter().enumerate() {
            strip[k].push(c);
        }
    }
    for vertex in &strip {
        for (id, e) in elements.iter().enumerate() {
            let suffix = if e.comp == 9 { ".f32" } else { ".i32" };
            for col in 0..e.cols {
                let v = vertex[id][usize::from(col)];
                let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), v];
                s.op(b, &format!("storeOutput{suffix}"), Attr::NoUnwind, s.t.void, 5, &args);
            }
        }
        let stream = [s.m.i8(0)];
        s.op(b, "emitStream", Attr::NoUnwind, s.t.void, 97, &stream);
    }
    let stream = [s.m.i8(0)];
    s.op(b, "cutStream", Attr::NoUnwind, s.t.void, 98, &stream);
    s.inputs = elements.clone();
    s.outputs = elements;
    s.m.terminate(b, Term::Ret);
    Ok(s.finish())
}

#[cfg(test)]
mod rule_tests {
    use super::{
        psv_flat_inputs, rect_direct_flat_mask, rect_direct_output_flats, rectangle_gs_strip,
        right_angle,
    };
    use super::super::bitcode::{Attr, Bin, Cast, Term, opt, pred};
    use super::super::container::SigElement;
    use super::super::shader::Shader;
    use crate::dxbc::{Container, FourCC, u32_at};

    /// The right angle is found wherever it is; triangles that are no
    /// rectangle's take the corner opposite their longest side (their
    /// widest angle), and ties and NaN keep the blits' corner, `v1`.
    #[test]
    fn right_angles_are_found_in_any_order() {
        let (tl, bl, br, tr) = ([0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]);
        assert_eq!(right_angle([tl, bl, br]), 1);
        assert_eq!(right_angle([tl, bl, tr]), 0);
        assert_eq!(right_angle([bl, tr, tl]), 2);
        assert_eq!(right_angle([[0.0, 0.0], [3.0, 1.0], [1.0, 0.0]]), 2, "obtuse at v2");
        assert_eq!(right_angle([tl, tl, tl]), 1, "a point");
        assert_eq!(right_angle([tl, [f32::NAN, 0.0], br]), 1);
    }

    #[test]
    fn strip_gs_emits_four_vertices_and_detects_psv_flat_floats() {
        let make_elem = |name: &str, kind: u8, comp: u8, interp: u8, row: u32, cols: u8| SigElement {
            name: name.into(),
            index: 0,
            kind,
            comp,
            interp,
            row: Some(row),
            col: 0,
            cols,
            usage: (1 << cols) - 1,
            half: false,
        };
        let mut vs = Shader::new(false);
        vs.outputs = vec![
            make_elem("SV_Position", 3, 9, 4, 0, 4),
            make_elem("TEXCOORD", 0, 9, 2, 1, 2),
        ];
        vs.m.terminate(vs.entry, Term::Ret);
        let vs_bytes = vs.finish();

        let mut ps = Shader::new(true);
        ps.inputs = vec![
            make_elem("SV_Position", 3, 9, 4, 0, 4),
            make_elem("TEXCOORD", 0, 9, 1, 1, 2), // nointerpolation float!
        ];
        ps.m.terminate(ps.entry, Term::Ret);
        let ps_bytes = ps.finish();

        let flat = psv_flat_inputs(&ps_bytes).expect("PSV0 parsed");
        assert_eq!(flat.len(), 1);
        assert_eq!(flat[0].name, "TEXCOORD");
        assert_eq!(flat[0].row, Some((1, 0, 2)));

        let gs = rectangle_gs_strip(&vs_bytes, Some(&ps_bytes)).expect("strip GS");
        let c = Container::parse(&gs).expect("valid DXBC");
        let psv = c.part(FourCC::PSV0).expect("PSV0").data;
        let max_verts = u16::from_le_bytes([psv[4 + 26], psv[4 + 27]]);
        assert_eq!(max_verts, 4);
        assert_eq!(u32_at(psv, 4 + 4).unwrap(), 5, "TriangleStrip output topology");

        // Fallback check: malformed PS PSV0 with arbitrary float VS export falls back to 6-vertex GS.
        let fb = rectangle_gs_strip(&vs_bytes, Some(&[0u8; 16])).expect("fallback GS");
        let c_fb = Container::parse(&fb).expect("valid fallback DXBC");
        let psv_fb = c_fb.part(FourCC::PSV0).expect("PSV0").data;
        assert_eq!(u16::from_le_bytes([psv_fb[4 + 26], psv_fb[4 + 27]]), 6);
    }

    #[test]
    fn rect_direct_flat_mask_and_rewrite_handle_eligible_and_reject_ineligible() {
        let make_elem = |name: &str, kind: u8, comp: u8, interp: u8, row: u32, cols: u8| SigElement {
            name: name.into(),
            index: 0,
            kind,
            comp,
            interp,
            row: Some(row),
            col: 0,
            cols,
            usage: (1 << cols) - 1,
            half: false,
        };
        // Depth-only PS -> mask 0.
        assert_eq!(rect_direct_flat_mask(None), Some(0));
        // Malformed PS -> None (fallback to GS).
        assert_eq!(rect_direct_flat_mask(Some(&[0u8; 16])), None);

        // PS with flat TEXCOORD at row 1, col 0..2 -> bits 4..=5 set.
        let mut ps_flat = Shader::new(true);
        ps_flat.inputs = vec![
            make_elem("SV_Position", 3, 9, 4, 0, 4),
            make_elem("TEXCOORD", 0, 9, 1, 1, 2),
        ];
        ps_flat.m.terminate(ps_flat.entry, Term::Ret);
        let ps_flat_bytes = ps_flat.finish();
        assert_eq!(rect_direct_flat_mask(Some(&ps_flat_bytes)), Some(0b0011u128 << 4));

        // Packed same-row different-column flat inputs MUST produce distinct u128 masks.
        let mut ps_flat_hi = Shader::new(true);
        let mut hi_elem = make_elem("TEXCOORD", 0, 9, 1, 1, 2);
        hi_elem.col = 2;
        ps_flat_hi.inputs = vec![make_elem("SV_Position", 3, 9, 4, 0, 4), hi_elem];
        ps_flat_hi.m.terminate(ps_flat_hi.entry, Term::Ret);
        let ps_flat_hi_bytes = ps_flat_hi.finish();
        assert_eq!(rect_direct_flat_mask(Some(&ps_flat_hi_bytes)), Some(0b1100u128 << 4));

        // PS reading SV_PrimitiveID -> rejected (None).
        let mut ps_prim = Shader::new(true);
        ps_prim.inputs = vec![
            make_elem("SV_Position", 3, 9, 4, 0, 4),
            make_elem("SV_PrimitiveID", 10, 5, 1, 1, 1),
        ];
        ps_prim.m.terminate(ps_prim.entry, Term::Ret);
        let ps_prim_bytes = ps_prim.finish();
        assert_eq!(rect_direct_flat_mask(Some(&ps_prim_bytes)), None);

        // Build an eligible no-VB SV_VertexID VS exporting SV_Position (f32) + TEXCOORD (u32 flat).
        let build_vs = |with_vb: bool, with_loop: bool| -> Shader {
            let mut s = Shader::new(false);
            let b0 = s.entry;
            s.inputs = if with_vb {
                vec![
                    make_elem("POSITION", 0, 9, 0, 0, 4),
                    make_elem("SV_VertexID", 1, 5, 0, 1, 1),
                ]
            } else {
                vec![make_elem("SV_VertexID", 1, 5, 0, 0, 1)]
            };
            s.outputs = vec![
                make_elem("SV_Position", 3, 9, 0, 0, 4),
                make_elem("TEXCOORD", 0, 5, 1, 1, 1),
            ];
            let vid_id = if with_vb { 1u32 } else { 0u32 };
            let undef = s.m.undef(s.t.i32);
            let load_args = [s.m.i32(vid_id), s.m.i32(0), s.m.i8(0), undef];
            let vid = s.op(b0, "loadInput.i32", Attr::ReadNone, s.t.i32, 4, &load_args);
            let f0 = s.m.f32(0);
            let f1 = s.m.f32(1.0f32.to_bits());
            let (b_ret, out_i_val) = if with_loop {
                let b_loop = s.m.new_block();
                let b_exit = s.m.new_block();
                s.m.terminate(b0, Term::Br(b_loop));
                let c0 = s.m.i32(0);
                let cmp = s.m.cmp(b_loop, pred::EQ, vid, c0);
                s.m.terminate(b_loop, Term::CondBr(cmp, b_loop, b_exit));
                (b_exit, vid)
            } else {
                // 2-block acyclic diamond to verify multi-block DAG + Phi cloning.
                let b_a = s.m.new_block();
                let b_b = s.m.new_block();
                let b_join = s.m.new_block();
                let c0 = s.m.i32(0);
                let cmp = s.m.cmp(b0, pred::EQ, vid, c0);
                s.m.terminate(b0, Term::CondBr(cmp, b_a, b_b));
                let one = s.m.i32(1);
                let va = s.m.bin(b_a, Bin::Add, vid, one);
                s.m.terminate(b_a, Term::Br(b_join));
                let two = s.m.i32(2);
                let vb = s.m.bin(b_b, Bin::Add, vid, two);
                s.m.terminate(b_b, Term::Br(b_join));
                let phi = s.m.phi(b_join, s.t.i32);
                s.m.set_phi(phi, vec![(va, b_a), (vb, b_b)]);
                (b_join, phi)
            };
            for (col, val) in [(0u8, f0), (1, f1), (2, f0), (3, f1)] {
                let args = [s.m.i32(0), s.m.i32(0), s.m.i8(col), val];
                s.op(b_ret, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &args);
            }
            let out_i = [s.m.i32(1), s.m.i32(0), s.m.i8(0), out_i_val];
            s.op(b_ret, "storeOutput.i32", Attr::NoUnwind, s.t.void, 5, &out_i);
            s.m.terminate(b_ret, Term::Ret);
            s
        };

        // Eligible acyclic multi-block VS rewrites cleanly and produces valid DXBC.
        let mut s_ok = build_vs(false, false);
        let flats = rect_direct_output_flats(&s_ok.outputs, None).expect("flats");
        assert_eq!(flats, vec![false, true]);
        assert_eq!(
            s_ok.m.rewrite_rect_direct_vs(&s_ok.inputs, &s_ok.outputs, &flats),
            Ok(())
        );
        let dxil = s_ok.finish();
        assert!(Container::parse(&dxil).is_ok());

        // VB-input VS MUST be rejected.
        let mut s_vb = build_vs(true, false);
        assert_eq!(
            s_vb.m.rewrite_rect_direct_vs(&s_vb.inputs, &s_vb.outputs, &flats),
            Err("vb_input")
        );

        // Looped VS MUST be rejected.
        let mut s_loop = build_vs(false, true);
        assert_eq!(
            s_loop.m.rewrite_rect_direct_vs(&s_loop.inputs, &s_loop.outputs, &flats),
            Err("loop")
        );
    }

    #[test]
    fn rect_direct_v2_accepts_22_block_dag_hoists_entry_and_drops_dead_wave_op() {
        let make_elem = |name: &str, kind: u8, comp: u8, interp: u8, row: Option<u32>, cols: u8| {
            SigElement {
                name: name.into(),
                index: 0,
                kind,
                comp,
                interp,
                row,
                col: 0,
                cols,
                usage: (1 << cols) - 1,
                half: false,
            }
        };

        // 1. PS with unallocated `SV_IsFrontFace` (`kind == 13, row == None, interp == 1`)
        //    + `SV_Barycentrics` (`kind == 28, row == None`) MUST be accepted with mask 0.
        let mut ps_sys = Shader::new(true);
        ps_sys.inputs = vec![
            make_elem("SV_Position", 3, 9, 4, Some(0), 4),
            make_elem("SV_IsFrontFace", 13, 5, 1, None, 1),
            make_elem("SV_Barycentrics", 28, 9, 2, None, 3),
        ];
        ps_sys.m.terminate(ps_sys.entry, Term::Ret);
        let ps_sys_bytes = ps_sys.finish();
        assert_eq!(rect_direct_flat_mask(Some(&ps_sys_bytes)), Some(0));

        // 2. 22-block acyclic DAG (tiled lighting shape: entry + 7 sequential diamonds)
        //    with entry-block `cbufferLoadLegacy` + `rawBufferLoad` depending only on
        //    `SV_InstanceID`: MUST pass `rewrite_rect_direct_vs`, hoist both entry-block
        //    loads ONCE (not 3x), and produce valid DXBC.
        let mut s_tl = Shader::new(false);
        let b0 = s_tl.entry;
        s_tl.inputs = vec![
            make_elem("SV_VertexID", 1, 5, 0, Some(0), 1),
            make_elem("SV_InstanceID", 2, 5, 0, Some(1), 1),
        ];
        s_tl.outputs = vec![make_elem("SV_Position", 3, 9, 0, Some(0), 4)];
        let undef = s_tl.m.undef(s_tl.t.i32);
        let vid_args = [s_tl.m.i32(0), s_tl.m.i32(0), s_tl.m.i8(0), undef];
        let vid = s_tl.op(b0, "loadInput.i32", Attr::ReadNone, s_tl.t.i32, 4, &vid_args);
        let iid_args = [s_tl.m.i32(1), s_tl.m.i32(0), s_tl.m.i8(0), undef];
        let iid = s_tl.op(b0, "loadInput.i32", Attr::ReadNone, s_tl.t.i32, 4, &iid_args);

        let cb_h = s_tl.root_cbv_handle(0);
        let c0 = s_tl.m.i32(0);
        let cb_ret = s_tl.op(
            b0,
            "cbufferLoadLegacy.i32",
            Attr::ReadOnly,
            s_tl.t.cbuf_ret,
            59,
            &[cb_h, c0],
        );
        let cb_w0 = s_tl.m.extract(b0, cb_ret, 0);
        let srv_h = s_tl.root_srv_handle(1);
        let shl2 = s_tl.m.i32(2);
        let byte_off = s_tl.m.bin(b0, Bin::Shl, iid, shl2);
        let mask1 = s_tl.m.i8(1);
        let align4 = s_tl.m.i32(4);
        let raw_ret = s_tl.op(
            b0,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s_tl.t.res_ret,
            139,
            &[srv_h, byte_off, undef, mask1, align4],
        );
        let base_x = s_tl.m.extract(b0, raw_ret, 0);

        // Build 7 chained diamonds -> 1 + 7 * 3 = 22 reachable blocks.
        let mut cur_bb = b0;
        let mut cur_val = s_tl.m.bin(b0, Bin::Add, vid, cb_w0);
        for step in 0..7u32 {
            let b_t = s_tl.m.new_block();
            let b_f = s_tl.m.new_block();
            let b_j = s_tl.m.new_block();
            let k = s_tl.m.i32(step + 1);
            let cmp = s_tl.m.cmp(cur_bb, pred::EQ, cur_val, k);
            s_tl.m.terminate(cur_bb, Term::CondBr(cmp, b_t, b_f));
            let vt = s_tl.m.bin(b_t, Bin::Add, cur_val, k);
            s_tl.m.terminate(b_t, Term::Br(b_j));
            let vf = s_tl.m.bin(b_f, Bin::Xor, cur_val, k);
            s_tl.m.terminate(b_f, Term::Br(b_j));
            let phi = s_tl.m.phi(b_j, s_tl.t.i32);
            s_tl.m.set_phi(phi, vec![(vt, b_t), (vf, b_f)]);
            cur_bb = b_j;
            cur_val = phi;
        }
        // Emit `SV_Position` in a block dominating `b_ret` (tests `dominates_ret` too).
        let b_ret = s_tl.m.new_block();
        let cur_f = s_tl.m.cast(cur_bb, Cast::SiToFp, cur_val, s_tl.t.f32);
        let pos_x = s_tl.m.bin(cur_bb, Bin::Add, base_x, cur_f);
        let f0 = s_tl.m.f32(0);
        let f1 = s_tl.m.f32(1.0f32.to_bits());
        for (col, val) in [(0u8, pos_x), (1, cur_f), (2, f0), (3, f1)] {
            let args = [s_tl.m.i32(0), s_tl.m.i32(0), s_tl.m.i8(col), val];
            s_tl.op(cur_bb, "storeOutput.f32", Attr::NoUnwind, s_tl.t.void, 5, &args);
        }
        s_tl.m.terminate(cur_bb, Term::Br(b_ret));
        s_tl.m.terminate(b_ret, Term::Ret);

        let flats_pos = vec![false];
        assert_eq!(
            s_tl.m
                .rewrite_rect_direct_vs(&s_tl.inputs, &s_tl.outputs, &flats_pos),
            Ok(())
        );
        assert_eq!(
            s_tl.m.written_call_blocks("dx.op.cbufferLoadLegacy.i32"),
            vec![0],
            "entry-block cbufferLoadLegacy must be hoisted once"
        );
        assert_eq!(
            s_tl.m.written_call_blocks("dx.op.rawBufferLoad.f32"),
            vec![0],
            "SV_InstanceID-only rawBufferLoad must be hoisted once"
        );
        assert!(Container::parse(&s_tl.finish()).is_ok());

        // 3. Dead `waveReadLaneFirst.i32` (tiled weathering, pre-opt shape):
        //    rejected before pre-opt, accepted cleanly after `opt::DEAD`.
        let mut s_tw = Shader::new(false);
        let b0 = s_tw.entry;
        s_tw.inputs = vec![make_elem("SV_VertexID", 1, 5, 0, Some(0), 1)];
        s_tw.outputs = vec![make_elem("SV_Position", 3, 9, 0, Some(0), 4)];
        let undef = s_tw.m.undef(s_tw.t.i32);
        let vid_args = [s_tw.m.i32(0), s_tw.m.i32(0), s_tw.m.i8(0), undef];
        let vid = s_tw.op(b0, "loadInput.i32", Attr::ReadNone, s_tw.t.i32, 4, &vid_args);
        let _dead_wave = s_tw.op(
            b0,
            "waveReadLaneFirst.i32",
            Attr::NoUnwind,
            s_tw.t.i32,
            118,
            &[vid],
        );
        let vid_f = s_tw.m.cast(b0, Cast::SiToFp, vid, s_tw.t.f32);
        let f0 = s_tw.m.f32(0);
        let f1 = s_tw.m.f32(1.0f32.to_bits());
        for (col, val) in [(0u8, vid_f), (1, f1), (2, f0), (3, f1)] {
            let args = [s_tw.m.i32(0), s_tw.m.i32(0), s_tw.m.i8(col), val];
            s_tw.op(b0, "storeOutput.f32", Attr::NoUnwind, s_tw.t.void, 5, &args);
        }
        s_tw.m.terminate(b0, Term::Ret);
        assert_eq!(
            s_tw.m
                .rewrite_rect_direct_vs(&s_tw.inputs, &s_tw.outputs, &flats_pos),
            Err("forbidden_call")
        );
        s_tw.m.optimise(
            opt::FOLD | opt::REUSE | opt::FACTS | opt::LOADS | opt::DEAD | opt::HOST_TABLES,
        );
        assert_eq!(
            s_tw.m
                .rewrite_rect_direct_vs(&s_tw.inputs, &s_tw.outputs, &flats_pos),
            Ok(())
        );
        assert!(Container::parse(&s_tw.finish()).is_ok());

        // 4. Live `waveReadLaneFirst.i32` feeding `SV_Position` MUST still be rejected.
        let mut s_live_wave = Shader::new(false);
        let b0 = s_live_wave.entry;
        s_live_wave.inputs = vec![make_elem("SV_VertexID", 1, 5, 0, Some(0), 1)];
        s_live_wave.outputs = vec![make_elem("SV_Position", 3, 9, 0, Some(0), 4)];
        let undef = s_live_wave.m.undef(s_live_wave.t.i32);
        let vid_args = [s_live_wave.m.i32(0), s_live_wave.m.i32(0), s_live_wave.m.i8(0), undef];
        let vid = s_live_wave.op(
            b0,
            "loadInput.i32",
            Attr::ReadNone,
            s_live_wave.t.i32,
            4,
            &vid_args,
        );
        let live_wave = s_live_wave.op(
            b0,
            "waveReadLaneFirst.i32",
            Attr::NoUnwind,
            s_live_wave.t.i32,
            118,
            &[vid],
        );
        let wave_f = s_live_wave.m.cast(b0, Cast::SiToFp, live_wave, s_live_wave.t.f32);
        let f0 = s_live_wave.m.f32(0);
        let f1 = s_live_wave.m.f32(1.0f32.to_bits());
        for (col, val) in [(0u8, wave_f), (1, f1), (2, f0), (3, f1)] {
            let args = [s_live_wave.m.i32(0), s_live_wave.m.i32(0), s_live_wave.m.i8(col), val];
            s_live_wave.op(b0, "storeOutput.f32", Attr::NoUnwind, s_live_wave.t.void, 5, &args);
        }
        s_live_wave.m.terminate(b0, Term::Ret);
        s_live_wave.m.optimise(
            opt::FOLD | opt::REUSE | opt::FACTS | opt::LOADS | opt::DEAD | opt::HOST_TABLES,
        );
        assert_eq!(
            s_live_wave
                .m
                .rewrite_rect_direct_vs(&s_live_wave.inputs, &s_live_wave.outputs, &flats_pos),
            Err("forbidden_call")
        );
    }

    #[test]
    fn rect_direct_v3_handles_vid0_raw_stores_and_uniform_wave_first() {
        let make_elem = |name: &str, kind: u8, comp: u8, interp: u8, row: Option<u32>, cols: u8| {
            SigElement {
                name: name.into(),
                index: 0,
                kind,
                comp,
                interp,
                row,
                col: 0,
                cols,
                usage: (1 << cols) - 1,
                half: false,
            }
        };
        let flats_pos = vec![false];

        // 1. Positive: the shape of tiled lighting and tiled weathering:
        //    - `(SV_VertexID | SV_InstanceID) == 0` one-sided diamond with empty
        //      else trampoline executing 3 uniform `rawBufferStore.i32` calls
        //    - Draw-uniform `waveReadLaneFirst.i32` in BOTH entry block (hoisted
        //      once!) and a uniform child block
        //    - 70-block acyclic DAG (> 64, <= 128)
        let mut s = Shader::new(false);
        let b0 = s.entry;
        s.inputs = vec![
            make_elem("SV_VertexID", 1, 5, 0, Some(0), 1),
            make_elem("SV_InstanceID", 2, 5, 0, Some(1), 1),
        ];
        s.outputs = vec![make_elem("SV_Position", 3, 9, 0, Some(0), 4)];
        let undef = s.m.undef(s.t.i32);
        let vid_args = [s.m.i32(0), s.m.i32(0), s.m.i8(0), undef];
        let vid = s.op(b0, "loadInput.i32", Attr::ReadNone, s.t.i32, 4, &vid_args);
        let iid_args = [s.m.i32(1), s.m.i32(0), s.m.i8(0), undef];
        let iid = s.op(b0, "loadInput.i32", Attr::ReadNone, s.t.i32, 4, &iid_args);

        let cb_h = s.root_cbv_handle(0);
        let c0 = s.m.i32(0);
        let cb_ret = s.op(
            b0,
            "cbufferLoadLegacy.i32",
            Attr::ReadOnly,
            s.t.cbuf_ret,
            59,
            &[cb_h, c0],
        );
        let cb_idx = s.m.extract(b0, cb_ret, 0);
        let cb_v0 = s.m.extract(b0, cb_ret, 1);
        let cb_v1 = s.m.extract(b0, cb_ret, 2);
        let cb_v2 = s.m.extract(b0, cb_ret, 3);
        let uav_h = s.root_uav_handle(0, false);

        // Draw-uniform `waveReadLaneFirst.i32` in entry (must hoist ONCE into entry).
        let wf_entry = s.op(
            b0,
            "waveReadLaneFirst.i32",
            Attr::NoUnwind,
            s.t.i32,
            118,
            &[cb_v0],
        );

        // One-sided `(vid | iid) == 0` diamond with empty `else` trampoline.
        let or_vi = s.m.bin(b0, Bin::Or, vid, iid);
        let is_zero = s.m.cmp(b0, pred::EQ, c0, or_vi);
        let b_store = s.m.new_block();
        let b_else_tramp = s.m.new_block();
        let b_merge = s.m.new_block();
        s.m.terminate(b0, Term::CondBr(is_zero, b_store, b_else_tramp));
        let mask1 = s.m.i8(1);
        let align4 = s.m.i32(4);
        for (off, val) in [(0u32, cb_v0), (4, cb_v1), (8, cb_v2)] {
            let off_v = s.m.i32(off);
            let st_args = [uav_h, cb_idx, off_v, val, undef, undef, undef, mask1, align4];
            s.op(
                b_store,
                "rawBufferStore.i32",
                Attr::NoUnwind,
                s.t.void,
                140,
                &st_args,
            );
        }
        s.m.terminate(b_store, Term::Br(b_merge));
        s.m.terminate(b_else_tramp, Term::Br(b_merge));

        // Draw-uniform `waveReadLaneFirst.i32` inside a uniform child block (`b_merge`).
        let wf_merge = s.op(
            b_merge,
            "waveReadLaneFirst.i32",
            Attr::NoUnwind,
            s.t.i32,
            118,
            &[cb_v1],
        );
        let mut cur_bb = b_merge;
        let mut cur_val = s.m.bin(b_merge, Bin::Add, vid, wf_entry);
        cur_val = s.m.bin(b_merge, Bin::Add, cur_val, wf_merge);

        // Add 22 diamonds -> 4 + 22 * 3 = 70 reachable blocks (> 64, <= 128).
        for step in 0..22u32 {
            let b_t = s.m.new_block();
            let b_f = s.m.new_block();
            let b_j = s.m.new_block();
            let k = s.m.i32(step + 1);
            let cmp = s.m.cmp(cur_bb, pred::EQ, cur_val, k);
            s.m.terminate(cur_bb, Term::CondBr(cmp, b_t, b_f));
            let vt = s.m.bin(b_t, Bin::Add, cur_val, k);
            s.m.terminate(b_t, Term::Br(b_j));
            let vf = s.m.bin(b_f, Bin::Xor, cur_val, k);
            s.m.terminate(b_f, Term::Br(b_j));
            let phi = s.m.phi(b_j, s.t.i32);
            s.m.set_phi(phi, vec![(vt, b_t), (vf, b_f)]);
            cur_bb = b_j;
            cur_val = phi;
        }
        let pos_x = s.m.cast(cur_bb, Cast::SiToFp, cur_val, s.t.f32);
        let f0 = s.m.f32(0);
        let f1 = s.m.f32(1.0f32.to_bits());
        for (col, val) in [(0u8, pos_x), (1, f1), (2, f0), (3, f1)] {
            let args = [s.m.i32(0), s.m.i32(0), s.m.i8(col), val];
            s.op(cur_bb, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &args);
        }
        s.m.terminate(cur_bb, Term::Ret);

        assert_eq!(
            s.m.rewrite_rect_direct_vs(&s.inputs, &s.outputs, &flats_pos),
            Ok(())
        );
        // `rawBufferStore.i32` MUST appear ONLY in corner 0 (3 calls, 1 block, NOT 9 calls!).
        let st_blocks = s.m.written_call_blocks("dx.op.rawBufferStore.i32");
        assert_eq!(st_blocks.len(), 3, "rawBufferStore must only be emitted in corner 0");
        assert_eq!(st_blocks[0], st_blocks[1]);
        assert_eq!(st_blocks[1], st_blocks[2]);
        // Entry `waveReadLaneFirst` hoisted once into block 0, merge one cloned 3x.
        let wf_blocks = s.m.written_call_blocks("dx.op.waveReadLaneFirst.i32");
        assert_eq!(wf_blocks.iter().filter(|&&b| b == 0).count(), 1);
        assert!(Container::parse(&s.finish()).is_ok());

        // 2. Negative: `waveReadLaneFirst` on `SV_InstanceID` MUST be rejected
        //    (multi-instance waves can span instances differently under 6v vs 3v).
        let mut s_iid_wf = Shader::new(false);
        let b0 = s_iid_wf.entry;
        s_iid_wf.inputs = vec![
            make_elem("SV_VertexID", 1, 5, 0, Some(0), 1),
            make_elem("SV_InstanceID", 2, 5, 0, Some(1), 1),
        ];
        s_iid_wf.outputs = vec![make_elem("SV_Position", 3, 9, 0, Some(0), 4)];
        let undef = s_iid_wf.m.undef(s_iid_wf.t.i32);
        let vid_args = [s_iid_wf.m.i32(0), s_iid_wf.m.i32(0), s_iid_wf.m.i8(0), undef];
        let vid = s_iid_wf.op(b0, "loadInput.i32", Attr::ReadNone, s_iid_wf.t.i32, 4, &vid_args);
        let iid_args = [s_iid_wf.m.i32(1), s_iid_wf.m.i32(0), s_iid_wf.m.i8(0), undef];
        let iid = s_iid_wf.op(b0, "loadInput.i32", Attr::ReadNone, s_iid_wf.t.i32, 4, &iid_args);
        let wf_iid = s_iid_wf.op(
            b0,
            "waveReadLaneFirst.i32",
            Attr::NoUnwind,
            s_iid_wf.t.i32,
            118,
            &[iid],
        );
        let sum = s_iid_wf.m.bin(b0, Bin::Add, vid, wf_iid);
        let fx = s_iid_wf.m.cast(b0, Cast::SiToFp, sum, s_iid_wf.t.f32);
        let f0 = s_iid_wf.m.f32(0);
        let f1 = s_iid_wf.m.f32(1.0f32.to_bits());
        for (col, val) in [(0u8, fx), (1, f1), (2, f0), (3, f1)] {
            let args = [s_iid_wf.m.i32(0), s_iid_wf.m.i32(0), s_iid_wf.m.i8(col), val];
            s_iid_wf.op(b0, "storeOutput.f32", Attr::NoUnwind, s_iid_wf.t.void, 5, &args);
        }
        s_iid_wf.m.terminate(b0, Term::Ret);
        assert_eq!(
            s_iid_wf
                .m
                .rewrite_rect_direct_vs(&s_iid_wf.inputs, &s_iid_wf.outputs, &flats_pos),
            Err("forbidden_call")
        );

        // 3. Negative: `waveReadLaneFirst` with uniform operand inside a
        //    `SV_VertexID`-divergent branch MUST be rejected.
        let mut s_div_wf = Shader::new(false);
        let b0 = s_div_wf.entry;
        s_div_wf.inputs = vec![make_elem("SV_VertexID", 1, 5, 0, Some(0), 1)];
        s_div_wf.outputs = vec![make_elem("SV_Position", 3, 9, 0, Some(0), 4)];
        let undef = s_div_wf.m.undef(s_div_wf.t.i32);
        let vid_args = [s_div_wf.m.i32(0), s_div_wf.m.i32(0), s_div_wf.m.i8(0), undef];
        let vid = s_div_wf.op(b0, "loadInput.i32", Attr::ReadNone, s_div_wf.t.i32, 4, &vid_args);
        let c0 = s_div_wf.m.i32(0);
        let c7 = s_div_wf.m.i32(7);
        let cmp = s_div_wf.m.cmp(b0, pred::EQ, vid, c0);
        let b_t = s_div_wf.m.new_block();
        let b_f = s_div_wf.m.new_block();
        let b_j = s_div_wf.m.new_block();
        s_div_wf.m.terminate(b0, Term::CondBr(cmp, b_t, b_f));
        let wf_div = s_div_wf.op(
            b_t,
            "waveReadLaneFirst.i32",
            Attr::NoUnwind,
            s_div_wf.t.i32,
            118,
            &[c7],
        );
        s_div_wf.m.terminate(b_t, Term::Br(b_j));
        s_div_wf.m.terminate(b_f, Term::Br(b_j));
        let phi = s_div_wf.m.phi(b_j, s_div_wf.t.i32);
        s_div_wf.m.set_phi(phi, vec![(wf_div, b_t), (c0, b_f)]);
        let fx = s_div_wf.m.cast(b_j, Cast::SiToFp, phi, s_div_wf.t.f32);
        let f0 = s_div_wf.m.f32(0);
        let f1 = s_div_wf.m.f32(1.0f32.to_bits());
        for (col, val) in [(0u8, fx), (1, f1), (2, f0), (3, f1)] {
            let args = [s_div_wf.m.i32(0), s_div_wf.m.i32(0), s_div_wf.m.i8(col), val];
            s_div_wf.op(b_j, "storeOutput.f32", Attr::NoUnwind, s_div_wf.t.void, 5, &args);
        }
        s_div_wf.m.terminate(b_j, Term::Ret);
        assert_eq!(
            s_div_wf
                .m
                .rewrite_rect_direct_vs(&s_div_wf.inputs, &s_div_wf.outputs, &flats_pos),
            Err("forbidden_call")
        );

        // 4. Negative: `rawBufferStore.i32` guarded by `vid == 0` where `merge_bb`
        //    has a `Phi` distinguishing `store_bb` from `else_bb` MUST be rejected.
        let mut s_phi_st = Shader::new(false);
        let b0 = s_phi_st.entry;
        s_phi_st.inputs = vec![make_elem("SV_VertexID", 1, 5, 0, Some(0), 1)];
        s_phi_st.outputs = vec![make_elem("SV_Position", 3, 9, 0, Some(0), 4)];
        let undef = s_phi_st.m.undef(s_phi_st.t.i32);
        let vid_args = [s_phi_st.m.i32(0), s_phi_st.m.i32(0), s_phi_st.m.i8(0), undef];
        let vid = s_phi_st.op(b0, "loadInput.i32", Attr::ReadNone, s_phi_st.t.i32, 4, &vid_args);
        let uav_h = s_phi_st.root_uav_handle(0, false);
        let c0 = s_phi_st.m.i32(0);
        let c1 = s_phi_st.m.i32(1);
        let cmp = s_phi_st.m.cmp(b0, pred::EQ, vid, c0);
        let b_st = s_phi_st.m.new_block();
        let b_m = s_phi_st.m.new_block();
        s_phi_st.m.terminate(b0, Term::CondBr(cmp, b_st, b_m));
        let st_args = [
            uav_h,
            c0,
            c0,
            c1,
            undef,
            undef,
            undef,
            s_phi_st.m.i8(1),
            s_phi_st.m.i32(4),
        ];
        s_phi_st.op(b_st, "rawBufferStore.i32", Attr::NoUnwind, s_phi_st.t.void, 140, &st_args);
        s_phi_st.m.terminate(b_st, Term::Br(b_m));
        let phi = s_phi_st.m.phi(b_m, s_phi_st.t.i32);
        s_phi_st.m.set_phi(phi, vec![(c1, b_st), (c0, b0)]);
        let fx = s_phi_st.m.cast(b_m, Cast::SiToFp, phi, s_phi_st.t.f32);
        let f0 = s_phi_st.m.f32(0);
        let f1 = s_phi_st.m.f32(1.0f32.to_bits());
        for (col, val) in [(0u8, fx), (1, f1), (2, f0), (3, f1)] {
            let args = [s_phi_st.m.i32(0), s_phi_st.m.i32(0), s_phi_st.m.i8(col), val];
            s_phi_st.op(b_m, "storeOutput.f32", Attr::NoUnwind, s_phi_st.t.void, 5, &args);
        }
        s_phi_st.m.terminate(b_m, Term::Ret);
        assert_eq!(
            s_phi_st
                .m
                .rewrite_rect_direct_vs(&s_phi_st.inputs, &s_phi_st.outputs, &flats_pos),
            Err("forbidden_call")
        );
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::bitcode::{Attr, Term};
    use super::super::container::SigElement;
    use super::super::host::{Draw, Host};
    use super::super::shader::Shader;

    fn element(name: &str, kind: u8, interp: u8, row: u32, cols: u8) -> SigElement {
        SigElement {
            name: name.into(),
            index: 0,
            kind,
            comp: 9,
            interp,
            row: Some(row),
            col: 0,
            cols,
            usage: (1 << cols) - 1,
            half: false,
        }
    }

    /// A shader copying its inputs to its outputs (vertex), or writing
    /// target 0 from TEXCOORD (pixel).
    fn shader(pixel: bool) -> Vec<u8> {
        let mut s = Shader::new(pixel);
        let b = s.entry;
        let (inputs, outputs) = if pixel {
            (
                vec![element("SV_Position", 3, 4, 0, 4), element("TEXCOORD", 0, 2, 1, 2)],
                vec![element("SV_Target", 16, 0, 0, 4)],
            )
        } else {
            (
                vec![element("POSITION", 0, 0, 0, 4), element("TEXCOORD", 0, 0, 1, 2)],
                vec![element("SV_Position", 3, 0, 0, 4), element("TEXCOORD", 0, 0, 1, 2)],
            )
        };
        let load = |s: &mut Shader, id: u32, col: u8| {
            let args = [s.m.i32(id), s.m.i32(0), s.m.i8(col), s.m.undef(s.t.i32)];
            s.op(b, "loadInput.f32", Attr::ReadNone, s.t.f32, 4, &args)
        };
        let values: Vec<_> = if pixel {
            let one = s.m.f32(1f32.to_bits());
            vec![load(&mut s, 1, 0), load(&mut s, 1, 1), one, one]
        } else {
            [(0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (1, 1)]
                .into_iter()
                .map(|(id, c)| load(&mut s, id, c))
                .collect()
        };
        let mut k = 0;
        for (id, e) in outputs.iter().enumerate() {
            for col in 0..e.cols {
                let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), values[k]];
                s.op(b, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &args);
                k += 1;
            }
        }
        s.inputs = inputs;
        s.outputs = outputs;
        s.m.terminate(b, Term::Ret);
        s.finish()
    }

    /// One rectangle with a coordinate attribute, its right angle at each of
    /// the three corners in turn (the blits' top left, bottom left, bottom
    /// right; the tiled lighting's top left, bottom left, top right; and
    /// one with it last): every pixel of the square is drawn, the attribute
    /// interpolated over it, the missing half included. Three corners on one
    /// line draw nothing.
    #[test]
    fn rectangles_get_their_fourth_corner() {
        let (vs, ps) = (shader(false), shader(true));
        let gs = super::rectangle_gs(&vs).unwrap();
        if let Ok(mut v) =
            super::super::validator::Validator::load(super::super::validator::Validator::default_path().as_deref())
        {
            for c in [&vs, &gs, &ps] {
                v.validate(&mut c.clone()).unwrap();
            }
        }
        let corner = |x: f32, y: f32| [x, y, 0.5, 1.0, x, y];
        let (tl, bl, br, tr) = (corner(-0.5, 0.5), corner(-0.5, -0.5), corner(0.5, -0.5), corner(0.5, 0.5));
        let orders = [[tl, bl, br], [tl, bl, tr], [bl, tr, tl], [tl, corner(0.0, 0.0), br]];
        for warp in [false, true] {
            let Ok(host) = Host::new(warp) else { continue };
            let root = host.root_signature_for(&[]).unwrap();
            let pso = host.pipeline_gs(&root, &vs, &gs, &ps).unwrap();
            for (n, order) in orders.iter().enumerate() {
                let vertices = order.concat();
                let draw = Draw {
                    roots: Vec::new(),
                    textures: &[],
                    samplers: &[],
                    vertices: &vertices,
                    stride: 24,
                    size: (32, 32),
                    mesh_groups: 0,
                };
                let texels = host.draw(&root, &pso, &draw).unwrap();
                for (i, t) in texels.iter().enumerate() {
                    let (x, y) = ((i % 32) as f32, (i / 32) as f32);
                    let (u, v) = ((x + 0.5) / 16.0 - 1.0, 1.0 - (y + 0.5) / 16.0);
                    let inside = n < 3 && u.abs() < 0.5 && v.abs() < 0.5;
                    let want = if inside { [u, v, 1.0, 1.0] } else { [0.0; 4] };
                    let near = t.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4);
                    assert!(near, "warp {warp} order {n} pixel ({x}, {y}): {t:?}, want {want:?}");
                }
            }
        }
    }
}
