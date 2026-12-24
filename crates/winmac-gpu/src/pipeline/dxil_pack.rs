//! Optional, read-only backing store for translated DXIL. The ordinary cache and
//! translator remain authoritative. A miss or byte mismatch leaves the Vec intact.
//! The pack must be an immutable local snapshot. Publish by a new name, never
//! modify, truncate, rotate or synchronise an active file from outside Wine.
use std::collections::HashMap;
use std::ops::Range;

const MAX_SIZE: usize = 1 << 30;
const MAX_ENTRIES: usize = 65536;
const RECORD: usize = 48;
type Index = HashMap<[u8; 32], Range<usize>>;

fn number(bytes: &[u8]) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(bytes.try_into().ok()?)).ok()
}

// The complete index precedes the payloads. Validate all ranges even if a run
// never asks for their contents. Byte equality is decided lazily on actual use.
fn parse(data: &[u8]) -> Option<Index> {
    if data.len() > MAX_SIZE || data.get(..8)? != b"DXILPK01" {
        return None;
    }
    let count = number(data.get(8..16)?)?;
    if !(1..=MAX_ENTRIES).contains(&count) {
        return None;
    }
    let mut pos = 16 + count * RECORD;
    let records = data.get(16..pos)?;
    let mut index = Index::with_capacity(count);
    for row in records.chunks_exact(RECORD) {
        let hash = row[..32].try_into().ok()?;
        let off = number(&row[32..40])?;
        let len = number(&row[40..])?;
        let end = off.checked_add(len)?;
        if off != pos || len == 0 || end > data.len() || index.insert(hash, off..end).is_some() {
            return None;
        }
        pos = end.next_multiple_of(16);
    }
    (pos == data.len()).then_some(index)
}

fn identical<'a>(index: &Index, data: &'a [u8], original: &[u8]) -> Option<&'a [u8]> {
    let range = index.get(blake3::hash(original).as_bytes())?;
    let found = data.get(range.clone())?;
    (found == original).then_some(found)
}

#[cfg(windows)]
pub(crate) use windows::{Slot, file, report, take};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        PAGE_READONLY, UnmapViewOfFile,
    };

    // The file stays open, denying writes/deletes under Windows. The mapped
    // slice never outlives View. Nothing publishes it before complete validation.
    struct View {
        file: File,
        addr: MEMORY_MAPPED_VIEW_ADDRESS,
        size: usize,
    }
    // SAFETY: stable, immutable mapping. View owns the only unmap operation,
    // lifetime-bound to all borrowed slices below. No writable view is created.
    unsafe impl Send for View {}
    unsafe impl Sync for View {}
    impl Drop for View {
        fn drop(&mut self) {
            // SAFETY: this View owns exactly one successful map.
            unsafe { UnmapViewOfFile(self.addr) };
        }
    }
    impl View {
        fn open(path: std::ffi::OsString) -> Option<Self> {
            // FILE_SHARE_READ. The native producer has already published and
            // closed this file. Refuse ordinary writable cache files.
            let file = File::options().read(true).share_mode(1).open(path).ok()?;
            let meta = file.metadata().ok()?;
            let size = usize::try_from(meta.len()).ok()?;
            if !meta.is_file() || !meta.permissions().readonly() || !(16..=MAX_SIZE).contains(&size)
            {
                return None;
            }
            // SAFETY: file is a live read handle, the unnamed section uses
            // the complete file with the system's default security attributes.
            let raw = unsafe {
                CreateFileMappingW(
                    file.as_raw_handle(),
                    std::ptr::null(),
                    PAGE_READONLY,
                    0,
                    0,
                    std::ptr::null(),
                )
            };
            if raw.is_null() {
                return None;
            }
            // SAFETY: successful CreateFileMappingW yielded an owned handle.
            let map = unsafe { OwnedHandle::from_raw_handle(raw) };
            // SAFETY: aligned offset zero, bounded by the section size.
            let addr = unsafe { MapViewOfFile(map.as_raw_handle(), FILE_MAP_READ, 0, 0, size) };
            if addr.Value.is_null() {
                return None;
            }
            Some(Self {
                file,
                addr,
                size,
            })
        }

        fn bytes(&self) -> &[u8] {
            // SAFETY: the unmodified read-only file and the matching view are
            // held for the lifetime of self, and size is at most 1 GiB.
            unsafe { std::slice::from_raw_parts(self.addr.Value.cast::<u8>(), self.size) }
        }
    }
    struct Pack {
        view: View,
        index: Index,
    }
    static PACK: OnceLock<Option<Pack>> = OnceLock::new();
    static MATCHES: AtomicU64 = AtomicU64::new(0);
    static FALLBACK: AtomicU64 = AtomicU64::new(0);
    static LIVE_BYTES: AtomicU64 = AtomicU64::new(0);
    static LIVE_CAPACITY: AtomicU64 = AtomicU64::new(0);
    static TOTAL_BYTES: AtomicU64 = AtomicU64::new(0);

    /// The pack's file, once it is open (`WINMAC_FILE_CACHE_LEAN`).
    pub(crate) fn file() -> Option<&'static File> {
        Some(&PACK.get()?.as_ref()?.view.file)
    }

    fn open() -> Option<Pack> {
        let path = std::env::var_os("WINMAC_DXIL_PACK").filter(|p| !p.is_empty())?;
        let pack = View::open(path).and_then(|view| {
            let index = parse(view.bytes())?;
            Some(Pack { view, index })
        });
        if let Some(ref p) = pack {
            tracing::info!(
                entries = p.index.len(),
                size = p.view.size,
                "DXIL pack opened"
            );
        } else {
            tracing::warn!("DXIL pack unavailable or invalid, keeping ordinary translations");
        }
        pack
    }

    pub(crate) struct Slot {
        pub(crate) bytes: &'static [u8],
        capacity: u64,
    }
    impl Drop for Slot {
        fn drop(&mut self) {
            LIVE_BYTES.fetch_sub(self.bytes.len() as u64, Relaxed);
            LIVE_CAPACITY.fetch_sub(self.capacity, Relaxed);
        }
    }
    pub(crate) fn take(code: &mut Vec<u8>) -> Option<Slot> {
        let pack = PACK.get_or_init(open).as_ref()?;
        let Some(bytes) = identical(&pack.index, pack.view.bytes(), code) else {
            FALLBACK.fetch_add(1, Relaxed);
            return None;
        };
        let capacity = code.capacity() as u64;
        *code = Vec::new();
        MATCHES.fetch_add(1, Relaxed);
        LIVE_BYTES.fetch_add(bytes.len() as u64, Relaxed);
        LIVE_CAPACITY.fetch_add(capacity, Relaxed);
        TOTAL_BYTES.fetch_add(bytes.len() as u64, Relaxed);
        Some(Slot { bytes, capacity })
    }

    pub(crate) fn report(frame: u64) {
        if PACK.get().is_some_and(Option::is_some) {
            tracing::info!(
                frame,
                matches = MATCHES.load(Relaxed),
                fallback = FALLBACK.load(Relaxed),
                live_b = LIVE_BYTES.load(Relaxed),
                live_capacity_b = LIVE_CAPACITY.load(Relaxed),
                total_b = TOTAL_BYTES.load(Relaxed),
                "DXIL pack counters"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Vec<u8> {
        let mut v = b"DXILPK01".to_vec();
        v.extend(1u64.to_le_bytes());
        v.extend(blake3::hash(b"ABCDE").as_bytes());
        v.extend(64u64.to_le_bytes());
        v.extend(5u64.to_le_bytes());
        v.extend(b"ABCDE");
        v.resize(80, 0);
        v
    }

    #[test]
    fn exact_match_only() {
        let mut v = sample();
        let idx = parse(&v).unwrap();
        assert_eq!(identical(&idx, &v, b"ABCDE"), Some(&v[64..69]));
        assert!(identical(&idx, &v, b"guest").is_none());
        v[64] ^= 1;
        assert!(identical(&idx, &v, b"ABCDE").is_none());
    }
    #[test]
    fn rejects_truncation_overflow_offset_gaps_and_trailing_bytes() {
        let v = sample();
        for end in 0..v.len() {
            assert!(parse(&v[..end]).is_none());
        }
        for (off, value) in [
            (0, 0u64),
            (8, 0),
            (8, 65537),
            (48, 0),
            (48, 65),
            (48, u64::MAX),
            (56, 0),
            (56, 17),
            (56, u64::MAX),
        ] {
            let mut bad = v.clone();
            bad[off..off + 8].copy_from_slice(&value.to_le_bytes());
            assert!(parse(&bad).is_none());
        }
        assert!(parse(&[v, vec![0]].concat()).is_none());
    }
    #[test]
    fn cannot_redirect_equal_keys() {
        let mut v = sample();
        v[8] = 2;
        v[48] = 112;
        v.splice(64..64, v[16..64].to_vec());
        v[96] = 128;
        v.extend_from_within(112..128);
        assert!(parse(&v).is_none());
    }
}
