//! Whether a draw of the title is a movie it lays over all of its plane (`crate::metal::movie_place`).

use super::{Recording, Root};
use crate::descriptor::View;
use crate::metal::movie_place::{BLOCK, CORNER, place};
use crate::object::This;
use winmac_shader::native::{ResourceType, RootType};

/// `N` bytes of title memory at `at`.
fn read<const N: usize>(at: u64) -> Option<[u8; N]> {
    let mut bytes = [0u8; N];
    (at != 0 && crate::host::read_into(at as usize as *const u8, &mut bytes)).then_some(bytes)
}

impl Recording {
    /// The viewport for this draw in place of the title's own, if it is one.
    #[cold]
    #[inline(never)]
    pub(super) fn movie_viewport(&self) -> Option<[f32; 6]> {
        let p = crate::pipeline::metal_pipeline(self.pipeline as This).filter(|p| !p.compute)?;
        let (w, h, _) = crate::resource::texture_kind(self.colors.first().copied().flatten()?.resource)?;
        let plane = (w as u32, h);
        let &[view] = self.viewports.as_slice() else { return None };
        if view[..4] != [0.0, 0.0, plane.0 as f32, plane.1 as f32] {
            return None;
        }
        // (The one buffer its corners are in.)
        if p.vertex_slots.count_ones() != 1 {
            return None;
        }
        let corners = self.vertex.get(p.vertex_slots.trailing_zeros() as usize).copied().flatten().filter(|v| v.stride as usize == CORNER && v.size as usize >= 4 * CORNER)?;
        let (start, end, _, _) = self.heap_spans[0]?;
        let (mut picture, mut block) = (None, None);
        for u in p.stages.iter().filter_map(|(shader, _)| shader.translated()).flat_map(|t| &t.used) {
            if u.root != RootType::Table || !matches!(u.kind, ResourceType::Srv | ResourceType::Cbv) {
                continue;
            }
            let Some(&Root::Table(table)) = self.roots[0].get(usize::from(u.slot)) else { continue };
            let at = table + u64::from(u.table_offset_dwords) * 4;
            let Some(pin) = (start..end).contains(&at).then(|| crate::descriptor::view(at)).flatten() else { continue };
            let placed = crate::descriptor::host::placed_texture(&pin);
            match placed.as_ref().unwrap_or(&pin) {
                &View::Shader(r, _) if r != 0 => {
                    let (w, h, _) = crate::resource::texture_kind(r as This)?;
                    // It reads one picture and no more.
                    if picture.replace((r, w as u32, h)).is_some_and(|(before, _, _)| before != r) {
                        return None;
                    }
                }
                &View::Constant(address, size) if size as usize >= BLOCK => {
                    block.get_or_insert(address);
                }
                _ => {}
            }
        }
        let (_, w, h) = picture?;
        let (left, wide) = place(plane, (w, h), &read::<{ 4 * CORNER }>(corners.address)?, &read::<BLOCK>(block?)?)?;
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| crate::metal::movie_place::say(plane, (w, h), wide));
        Some([left, view[1], wide, view[3], view[4], view[5]])
    }
}
