//! The UnicodeMath writer writes each spelling it tries under the request's
//! limits: a spelling past the byte limit stops there, so a write that ends
//! in an output limit allocates no buffer for all of its output.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use mathema::{Config, Error, from_latex_with};

// This integration-test binary runs one test so the counter sees only the
// allocations of the write it measures.
struct CountedSystem;
static LARGEST: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: CountedSystem = CountedSystem;

unsafe impl GlobalAlloc for CountedSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST.fetch_max(layout.size(), Ordering::Relaxed);
        // SAFETY: forward the caller's allocation contract unchanged to System.
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LARGEST.fetch_max(new_size, Ordering::Relaxed);
        // SAFETY: p was allocated by System with `layout`.
        unsafe { System.realloc(p, layout, new_size) }
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // SAFETY: p was allocated by System with the same layout.
        unsafe { System.dealloc(p, layout) };
    }
}

#[test]
fn spellings_tried_past_the_depth_limit_stop_at_the_byte_limit() {
    let input = format!(r"{{{{}}^m\tiny}}a+\text{{{}}}", "T".repeat(32_768));
    let depth = Config::default().with_max_depth(2);
    let result = from_latex_with(&input, &depth).unwrap();
    let full = result.to_unicode_math_with(&depth).unwrap();
    assert!(full.starts_with("〖〖〗^m〗a+"), "{}", &full[..32]);

    for limit in [1, 64, 4096] {
        let config = depth.with_max_output_bytes(Some(limit));
        LARGEST.store(0, Ordering::Relaxed);
        let written = result.to_unicode_math_with(&config);
        let largest = LARGEST.load(Ordering::Relaxed);
        assert!(
            matches!(written, Err(Error::OutputLimit { .. })),
            "{limit}: {written:?}"
        );
        assert!(
            largest <= 2 * limit + 4096,
            "{limit}: an allocation of {largest} bytes"
        );
    }

    // A shorter spelling that fits is written though a longer one does not.
    let exact = depth.with_max_output_bytes(Some(full.len()));
    assert_eq!(result.to_unicode_math_with(&exact).unwrap(), full);
    let short = depth.with_max_output_bytes(Some(full.len() - 1));
    assert!(matches!(
        result.to_unicode_math_with(&short),
        Err(Error::OutputLimit { .. })
    ));
}
