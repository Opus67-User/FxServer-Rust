use std::{
    alloc::{GlobalAlloc, Layout},
    ffi::c_void,
};

use mimalloc::MiMalloc;

unsafe extern "C" {
    fn mi_malloc(size: usize) -> *mut c_void;
    fn mi_zalloc(size: usize) -> *mut c_void;
    fn mi_realloc(pointer: *mut c_void, size: usize) -> *mut c_void;
}

const NATURAL_ALIGNMENT: usize = 16;

pub(crate) struct Allocator;

fn fits(size: usize, align: usize) -> bool {
    align <= NATURAL_ALIGNMENT && size >= align
}

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if fits(layout.size(), layout.align()) {
                mi_malloc(layout.size()).cast()
            } else {
                MiMalloc.alloc(layout)
            }
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if fits(layout.size(), layout.align()) {
                mi_zalloc(layout.size()).cast()
            } else {
                MiMalloc.alloc_zeroed(layout)
            }
        }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { MiMalloc.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        unsafe {
            if fits(size, layout.align()) {
                mi_realloc(pointer.cast(), size).cast()
            } else {
                MiMalloc.realloc(pointer, layout, size)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_keeps_its_alignment_and_contents() {
        for align in [1, 2, 4, 8, 16, 32, 64, 4096] {
            for size in (1..600).chain([4096, 5000, 70_000, 3_000_000]) {
                let layout = Layout::from_size_align(size, align).unwrap();
                unsafe {
                    let blocks: [*mut u8; 8] = std::array::from_fn(|_| Allocator.alloc(layout));
                    for (fill, block) in (1..).zip(blocks) {
                        assert!(!block.is_null() && (block as usize).is_multiple_of(align));
                        block.write_bytes(fill, size);
                    }
                    for (fill, block) in (1..).zip(blocks) {
                        let grown = size * 2 + 3;
                        let block = Allocator.realloc(block, layout, grown);
                        assert!(!block.is_null() && (block as usize).is_multiple_of(align));
                        let kept = std::slice::from_raw_parts(block, size);
                        assert!(kept.iter().all(|&byte| byte == fill));
                        Allocator.dealloc(block, Layout::from_size_align(grown, align).unwrap());
                    }
                    let zeroed = Allocator.alloc_zeroed(layout);
                    assert!((zeroed as usize).is_multiple_of(align));
                    let bytes = std::slice::from_raw_parts(zeroed, size);
                    assert!(bytes.iter().all(|&byte| byte == 0));
                    Allocator.dealloc(zeroed, layout);
                }
            }
        }
    }
}
