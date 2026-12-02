//! Direct destination fills for every vertical size variant and assembly part.
use super::*;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fmt::Write as _};

#[test]
fn vector_comparison() {
    let mut ids = BTreeSet::new();
    for ch in (0..=0x10ffff).filter_map(char::from_u32) {
        if let Some(variants) = super::super::glyph_variants::vertical_variants(ch) {
            ids.extend(variants.into_iter().map(|v| v.glyph_id));
        }
        if let Some(assembly) = super::super::glyph_variants::vertical_assembly(ch, 7.0) {
            ids.extend(assembly.placements.iter().map(|p| p.glyph_id));
        }
    }
    let mut records = String::new();
    let color = Color::from_rgba8(52, 134, 230, 163);
    for gid in ids {
        for size in [12.5, 64.0] {
            for mirror in [false, true] {
                let mut pixmap = Pixmap::new(384, 384).unwrap();
                let mut transform = HorizontalTransform::identity();
                if mirror {
                    transform = transform.reflect(0.0, 384.0);
                }
                draw_glyph_variant(&mut pixmap, color, gid, size, 96.375, 196.625, transform);
                writeln!(
                    records,
                    "{gid}\t{size}\t{mirror}\t{:x}",
                    Sha256::digest(pixmap.data())
                )
                .unwrap();
            }
        }
    }
    std::fs::write(
        std::env::var_os("MATHEMA_VECTOR_SNAPSHOT").unwrap(),
        records,
    )
    .unwrap();
}
