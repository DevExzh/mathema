//! Observe large byte-buffer allocations on the calling test thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static OBSERVER: Cell<Option<fn(usize)>> = const { Cell::new(None) };
}

pub fn observe<T>(observer: fn(usize), operation: impl FnOnce() -> T) -> T {
    struct Restore(Option<fn(usize)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OBSERVER.set(self.0);
        }
    }
    let _restore = Restore(OBSERVER.replace(Some(observer)));
    operation()
}

fn record(layout: Layout, size: usize) {
    if layout.align() == 1 && size >= 4096 {
        let _ = OBSERVER.try_with(|slot| {
            if let Some(observer) = slot.get() {
                observer(size);
            }
        });
    }
}

struct Allocator;
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout, layout.size());
        // SAFETY: forward the caller's allocation contract to System.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: ptr was allocated by System with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(layout, size);
        // SAFETY: preserve the original pointer, layout and requested size.
        unsafe { System.realloc(ptr, layout, size) }
    }
}
