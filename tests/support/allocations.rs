//! Observe allocation requests on the calling test thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

type Observer = fn(Layout, usize);

thread_local! {
    static OBSERVER: Cell<Option<Observer>> = const { Cell::new(None) };
}

pub fn observe<T>(observer: Observer, operation: impl FnOnce() -> T) -> T {
    struct Restore(Option<Observer>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OBSERVER.set(self.0);
        }
    }
    let _restore = Restore(OBSERVER.replace(Some(observer)));
    operation()
}

pub fn large_byte_buffer(layout: Layout, size: usize) -> bool {
    layout.align() == 1 && size >= 4096
}

fn record(layout: Layout, size: usize) {
    let _ = OBSERVER.try_with(|slot| {
        if let Some(observer) = slot.get() {
            observer(layout, size);
        }
    });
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
