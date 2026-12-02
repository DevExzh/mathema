use super::{AssemblyPart, AssemblyRecipe, Axis, VariantGlyph};
use crate::render::{
    font_data::{self, Construction},
    fonts_registry::FontId,
};

const UP_EM: f64 = font_data::face(FontId::Math).units_per_em() as f64;

pub(super) fn variants(
    ch: char,
    axis: Axis,
) -> Option<impl DoubleEndedIterator<Item = VariantGlyph> + Clone> {
    let construction = Construction::get(ch, axis)?;
    Some(construction.variants().map(|(gid, advance)| {
        let row = font_data::face(FontId::Math)
            .row(gid)
            .expect("validated variant GID");
        VariantGlyph {
            glyph_id: gid.0,
            advance_em: f64::from(advance) / UP_EM,
            y_max_em: f64::from(row.bounds.y_max) / UP_EM,
            y_min_em: f64::from(row.bounds.y_min) / UP_EM,
            h_adv_em: f64::from(row.advance) / UP_EM,
        }
    }))
}

pub(super) fn recipe(ch: char) -> Option<AssemblyRecipe> {
    let construction = Construction::get(ch, Axis::Vertical)?;
    if !construction.has_parts() {
        return None;
    }
    let mut width_em = 0.0_f64;
    let parts = construction
        .parts()
        .map(|part| {
            let row = font_data::face(FontId::Math)
                .row(part.gid)
                .expect("validated assembly GID");
            width_em = width_em.max(f64::from(row.advance) / UP_EM);
            AssemblyPart {
                glyph_id: part.gid.0,
                full_adv_em: f64::from(part.advance) / UP_EM,
                start_conn_em: f64::from(part.start) / UP_EM,
                end_conn_em: f64::from(part.end) / UP_EM,
                is_extender: part.extender,
                y_min_em: f64::from(row.bounds.y_min) / UP_EM,
                y_max_em: f64::from(row.bounds.y_max) / UP_EM,
            }
        })
        .collect();
    Some(AssemblyRecipe { parts, width_em })
}

pub(super) fn has_assembly(ch: char) -> bool {
    Construction::get(ch, Axis::Vertical).is_some_and(|c| c.has_parts())
}

pub(super) const fn min_overlap() -> f64 {
    font_data::math_values::MIN_CONNECTOR_OVERLAP as f64 / UP_EM
}
pub const fn display_operator_min_height() -> f64 {
    font_data::math_values::DISPLAY_OPERATOR_MIN_HEIGHT as f64 / UP_EM
}
