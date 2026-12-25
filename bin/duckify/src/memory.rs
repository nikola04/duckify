//! Allocator for macOS that gives blocks of a page or more back to the system as soon as they are freed.
//!
//! The system's allocator keeps the pages of freed blocks for later, and
//! `malloc_zone_pressure_relief` does not change that. Decoded covers are most of the
//! memory Duckify uses, so freeing them in the background would then save nothing.

#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr;

/// Blocks from this size on get pages of their own. A 64 px cover, the size in lists,
/// is exactly one page on Apple Silicon, so nothing is wasted on it.
const BIG: usize = 16 * 1024;
/// The smallest page on any Mac; `mmap` promises no stricter alignment.
const PAGE: usize = 4096;

pub struct ReturnsBigBlocks;

/// Depends only on the layout, so a block is freed the way it was allocated.
fn is_big(layout: Layout) -> bool {
    layout.size() >= BIG && layout.align() <= PAGE
}

// SAFETY: small blocks go to `System` unchanged. Big ones are private mappings of at
// least `size` bytes, aligned to a page, and unmapped with the size they were mapped with.
unsafe impl GlobalAlloc for ReturnsBigBlocks {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !is_big(layout) {
            return System.alloc(layout);
        }
        let block = libc::mmap(
            ptr::null_mut(),
            layout.size(),
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        );
        if block == libc::MAP_FAILED {
            return ptr::null_mut();
        }
        block.cast()
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if is_big(layout) {
            libc::munmap(block.cast(), layout.size());
        } else {
            System.dealloc(block, layout);
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if is_big(layout) {
            // New mappings are zeroed.
            self.alloc(layout)
        } else {
            System.alloc_zeroed(layout)
        }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(new_size, layout.align());
        if !is_big(layout) && !is_big(new) {
            return System.realloc(block, layout, new_size);
        }
        let moved = self.alloc(new);
        if !moved.is_null() {
            ptr::copy_nonoverlapping(block, moved, layout.size().min(new_size));
            self.dealloc(block, layout);
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_survive_growing_and_shrinking_across_the_limit() {
        let mut v: Vec<u8> = (0..1000).map(|i| i as u8).collect();
        for size in [BIG - 1, BIG, BIG * 5 + 3, BIG, 2000] {
            v.resize(size, 7);
            v.shrink_to_fit();
            assert!(v[..1000].iter().enumerate().all(|(i, b)| *b == i as u8));
            assert!(v[size - 500..].iter().all(|b| *b == 7));
        }
    }

    #[test]
    fn zeroed_blocks_are_zeroed_after_reuse() {
        for size in [BIG / 2, BIG, BIG * 3] {
            drop(vec![9u8; size]);
            assert!(vec![0u8; size].iter().all(|b| *b == 0));
        }
    }

    #[test]
    fn strict_alignment_is_kept() {
        let layout = Layout::from_size_align(BIG, 1 << 16).unwrap();
        // SAFETY: allocated and freed once, with the same layout.
        unsafe {
            let block = ReturnsBigBlocks.alloc(layout);
            assert!(!block.is_null() && block as usize % layout.align() == 0);
            ReturnsBigBlocks.dealloc(block, layout);
        }
    }
}
