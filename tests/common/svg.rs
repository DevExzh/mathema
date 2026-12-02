//! Compare SVG paint and canvas geometry across different source spellings.

pub fn drawing(mut svg: String) -> String {
    let document = roxmltree::Document::parse(&svg).expect("well-formed SVG");
    let metadata: Vec<_> = document
        .root_element()
        .children()
        .filter(|n| matches!(n.tag_name().name(), "title" | "desc" | "metadata"))
        .map(|n| n.range())
        .collect();
    for range in metadata.into_iter().rev() {
        svg.replace_range(range, "");
    }
    svg
}
