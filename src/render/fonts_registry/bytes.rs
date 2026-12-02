use super::FontId;

/// Raw embedded OpenType bytes for a font identity.
///
/// `Math` aliases the shared `crate::render::FONT_DATA` so the existing fast paths that
/// compare against it (and the MATH-table extractors) keep working unchanged.
#[inline]
pub fn font_bytes(id: FontId) -> &'static [u8] {
    match id {
        FontId::Math | FontId::MathScript | FontId::MathScriptScript | FontId::MathDisplay => {
            crate::render::FONT_DATA
        },
        FontId::RomanRegular => include_bytes!("../fonts/lmroman10-regular.otf"),
        FontId::RomanBold => include_bytes!("../fonts/lmroman10-bold.otf"),
        FontId::RomanItalic => include_bytes!("../fonts/lmroman10-italic.otf"),
        FontId::RomanBoldItalic => include_bytes!("../fonts/lmroman10-bolditalic.otf"),
        FontId::SansRegular => include_bytes!("../fonts/lmsans10-regular.otf"),
        FontId::SansBold => include_bytes!("../fonts/lmsans10-bold.otf"),
        FontId::SansItalic => include_bytes!("../fonts/lmsans10-oblique.otf"),
        FontId::SansBoldItalic => include_bytes!("../fonts/lmsans10-boldoblique.otf"),
        FontId::MonoRegular => include_bytes!("../fonts/lmmono10-regular.otf"),
        FontId::MonoItalic => include_bytes!("../fonts/lmmono10-italic.otf"),
        FontId::MonoBold => include_bytes!("../fonts/lmmonolt10-bold.otf"),
        FontId::MonoBoldItalic => include_bytes!("../fonts/lmmonolt10-boldoblique.otf"),
    }
}
