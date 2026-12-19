//! Global allocator that maps large blocks straight from the kernel.
//!
//! libmalloc keeps recently freed large blocks in a cache that
//! `malloc_zone_pressure_relief` does not empty. A screenshot is 15–16 MB per display, so
//! after a capture closed the menu-bar daemon could keep a whole capture's worth of pixels
//! dirty for as long as it stayed idle. Blocks of at least [`THRESHOLD`] bytes are
//! `mmap`ed and `munmap`ed here instead, so their pages go back to the system the moment
//! they are freed. Smaller blocks go to the system allocator unchanged.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr;

/// Allocations this size or larger bypass libmalloc. Frames, readbacks, PNG/QOI buffers
/// and decompressed pins are all far above it; ordinary small objects never reach it.
const THRESHOLD: usize = 1 << 20;
/// `mmap` returns page-aligned memory; stricter alignments stay with the system allocator.
const MAX_ALIGN: usize = 4096;
/// `VM_MAKE_TAG(240)`, the first application-defined tag: these regions show up as
/// "Memory Tag 240" in `vmmap` / `footprint`.
const VM_TAG: libc::c_int = 240 << 24;

/// Current and lifetime peak physical footprint, in bytes (same metric as mem_bench).
pub fn process_footprint() -> Option<(u64, u64)> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the selected flavor matches the output allocation. Read only on success.
    unsafe {
        if libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V4,
            info.as_mut_ptr().cast(),
        ) != 0
        {
            return None;
        }
        let info = info.assume_init();
        Some((info.ri_phys_footprint, info.ri_lifetime_max_phys_footprint))
    }
}

pub struct LargeMmapAlloc;

#[inline]
fn is_large(layout: Layout) -> bool {
    layout.size() >= THRESHOLD && layout.align() <= MAX_ALIGN
}

unsafe fn map(size: usize) -> *mut u8 {
    // SAFETY: anonymous private mapping, no file or fixed address involved.
    let p = unsafe {
        libc::mmap(
            ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            VM_TAG,
            0,
        )
    };
    if p == libc::MAP_FAILED {
        ptr::null_mut()
    } else {
        p.cast()
    }
}

unsafe impl GlobalAlloc for LargeMmapAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if is_large(layout) {
            unsafe { map(layout.size()) }
        } else {
            unsafe { System.alloc(layout) }
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if is_large(layout) {
            // Fresh anonymous pages are already zero.
            unsafe { map(layout.size()) }
        } else {
            unsafe { System.alloc_zeroed(layout) }
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if is_large(layout) {
            // SAFETY: `ptr`/`size` are exactly what `map` returned for this layout.
            unsafe { libc::munmap(ptr.cast(), layout.size()) };
        } else {
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the caller guarantees `new_size` is valid for `layout.align()`.
        let new_layout = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        if !is_large(layout) && !is_large(new_layout) {
            return unsafe { System.realloc(ptr, layout, new_size) };
        }
        let new = unsafe { self.alloc(new_layout) };
        if !new.is_null() {
            unsafe {
                ptr::copy_nonoverlapping(ptr, new, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_blocks_round_trip_through_realloc_and_come_back_zeroed() {
        let a = LargeMmapAlloc;
        unsafe {
            // small -> large -> larger -> small, keeping the contents across each move.
            let small = Layout::from_size_align(64, 8).unwrap();
            let p = a.alloc(small);
            assert!(!p.is_null());
            ptr::write_bytes(p, 0xAB, 64);
            let p = a.realloc(p, small, THRESHOLD + 4096);
            assert!(!p.is_null());
            assert!((0..64).all(|i| *p.add(i) == 0xAB));
            ptr::write_bytes(p.add(64), 0xCD, THRESHOLD + 4096 - 64);
            let large = Layout::from_size_align(THRESHOLD + 4096, 8).unwrap();
            let p = a.realloc(p, large, 3 * THRESHOLD);
            assert!(!p.is_null());
            assert_eq!(*p.add(THRESHOLD), 0xCD);
            let larger = Layout::from_size_align(3 * THRESHOLD, 8).unwrap();
            let p = a.realloc(p, larger, 32);
            assert!(!p.is_null());
            assert!((0..32).all(|i| *p.add(i) == 0xAB));
            a.dealloc(p, Layout::from_size_align(32, 8).unwrap());

            let zl = Layout::from_size_align(2 * THRESHOLD, 64).unwrap();
            let z = a.alloc_zeroed(zl);
            assert!(!z.is_null());
            assert_eq!(z as usize % 64, 0);
            assert!((0..zl.size()).step_by(997).all(|i| *z.add(i) == 0));
            a.dealloc(z, zl);
        }
    }

    #[test]
    fn over_aligned_large_blocks_fall_back_to_the_system_allocator() {
        let layout = Layout::from_size_align(2 * THRESHOLD, 2 * MAX_ALIGN).unwrap();
        assert!(!is_large(layout));
        let a = LargeMmapAlloc;
        unsafe {
            let p = a.alloc(layout);
            assert!(!p.is_null());
            assert_eq!(p as usize % layout.align(), 0);
            a.dealloc(p, layout);
        }
    }
}
