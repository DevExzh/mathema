#![cfg(feature = "render")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use mathema::{clear_font_caches, from_latex, release_thread_render_cache};

// This integration-test binary runs one test so the counter measures live Rust
// allocations across complete renders without interference from other tests.
struct CountedSystem;
static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: CountedSystem = CountedSystem;

unsafe impl GlobalAlloc for CountedSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forward the caller's allocation contract unchanged to System.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: p was allocated by System with the same layout.
        unsafe { System.dealloc(p, layout) };
    }
}

fn render_text(text: &str) -> String {
    from_latex(&format!(r"\text{{{text}}}"))
        .unwrap()
        .to_svg()
        .unwrap()
}

#[test]
fn missing_scalars_do_not_accumulate_and_clear_releases_live_font_memory() {
    let sample: String = ('!'..='~').filter(char::is_ascii_alphanumeric).collect();
    let expected = render_text(&sample);
    drop(render_text("中"));
    release_thread_render_cache();
    clear_font_caches();
    let baseline = LIVE_BYTES.load(Ordering::Relaxed);

    for batch in 0..32 {
        let text: String = (0..256)
            .filter_map(|i| char::from_u32(0x4e00 + batch * 256 + i))
            .collect();
        drop(render_text(&text));
    }
    release_thread_render_cache();
    let missing = LIVE_BYTES.load(Ordering::Relaxed);
    assert!(
        missing <= baseline + 16 * 1024,
        "missing glyph growth: {baseline} -> {missing}"
    );

    assert_eq!(render_text(&sample), expected);
    release_thread_render_cache();
    let populated = LIVE_BYTES.load(Ordering::Relaxed);
    clear_font_caches();
    let cleared = LIVE_BYTES.load(Ordering::Relaxed);
    #[cfg(not(mathema_font_tables))]
    assert!(
        populated >= cleared + 16 * 1024,
        "font cache clear: {populated} -> {cleared}"
    );
    #[cfg(mathema_font_tables)]
    {
        assert_eq!(
            populated, baseline,
            "ASCII and missing glyphs use static tables"
        );
        assert_eq!(cleared, populated);
        let recipe = render_text("★");
        release_thread_render_cache();
        let assembled = LIVE_BYTES.load(Ordering::Relaxed);
        clear_font_caches();
        assert!(
            LIVE_BYTES.load(Ordering::Relaxed) < assembled,
            "assembled recipe released"
        );
        assert_eq!(render_text("★"), recipe);
    }
    assert_eq!(render_text(&sample), expected);
    eprintln!(
        "missing glyph growth {} bytes, font cache clear released {} bytes",
        missing.saturating_sub(baseline),
        populated - cleared
    );
}
