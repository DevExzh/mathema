//! The UnicodeMath writer writes once under the request's limits, whatever
//! the depth limit: a write past the byte limit stops there, so a write that
//! ends in an output limit allocates no buffer for all of its output, and
//! one too deep for its scripts on nothing allocates none for a second.
//! Finding which scripts on nothing are grouped, and the bound on the depth
//! of the output, take a byte per node of a list, as a buffer that doubles,
//! once for each list met while the output is within its byte limit.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use mathema::{Config, Error, from_latex_with};

// This integration-test binary runs one test so the counter sees only the
// allocations of the write it measures.
struct CountedSystem;
static LARGEST: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: CountedSystem = CountedSystem;

/// Counts allocations of bytes, as the output and its text are; lists of
/// nodes and indices are not counted.
fn record(layout: Layout, size: usize) {
    if layout.align() == 1 {
        LARGEST.fetch_max(size, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for CountedSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout, layout.size());
        // SAFETY: forward the caller's allocation contract unchanged to System.
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record(layout, new_size);
        // SAFETY: p was allocated by System with `layout`.
        unsafe { System.realloc(p, layout, new_size) }
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // SAFETY: p was allocated by System with the same layout.
        unsafe { System.dealloc(p, layout) };
    }
}

#[test]
fn writes_near_the_depth_limit_stop_at_the_byte_limit() {
    let payloads = [
        format!(r"+\text{{{}}}", "T".repeat(32_768)),
        format!("{}z", "+(x)".repeat(2048)),
        format!("{}z", "+p_i".repeat(2048)),
    ];
    for payload in &payloads {
        let input = format!(r"{{{{}}^m\tiny}}a{payload}");
        for depth in [2, 128] {
            let config = Config::default().with_max_depth(depth);
            let result = from_latex_with(&input, &config).unwrap();
            let nodes = result.compact_expr().arena.node_count();
            let full = result.to_unicode_math_with(&config);
            if depth == 128 {
                assert!(full.is_ok(), "{full:?}");
            } else {
                assert!(matches!(full, Err(Error::LimitExceeded { .. })), "{full:?}");
            }
            for limit in [1, 64, 4096] {
                let limited = config.with_max_output_bytes(Some(limit));
                LARGEST.store(0, Ordering::Relaxed);
                let written = result.to_unicode_math_with(&limited);
                let largest = LARGEST.load(Ordering::Relaxed);
                assert!(
                    matches!(
                        written,
                        Err(Error::OutputLimit { .. } | Error::LimitExceeded { .. })
                    ),
                    "{depth} {limit}: {written:?}"
                );
                assert!(
                    largest <= 2 * limit + 4096 + 2 * nodes,
                    "{depth} {limit} {}: an allocation of {largest} bytes",
                    &payload[..8]
                );
            }
            // Output that fits exactly is written.
            if let Ok(full) = full {
                let exact = config.with_max_output_bytes(Some(full.len()));
                assert_eq!(result.to_unicode_math_with(&exact).unwrap(), full);
                let short = config.with_max_output_bytes(Some(full.len() - 1));
                assert!(matches!(
                    result.to_unicode_math_with(&short),
                    Err(Error::OutputLimit { .. })
                ));
            }
        }
    }
}
