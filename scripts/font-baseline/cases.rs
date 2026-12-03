use super::RenderOptions;

pub(super) fn formulas() -> impl Iterator<Item = (&'static str, &'static str, RenderOptions)> {
    include_str!("formulas.tsv").lines().map(|line| {
        let mut columns = line.splitn(3, '\t');
        let name = columns.next().unwrap();
        let display = columns.next().unwrap().parse::<bool>().unwrap();
        // Field assignment builds the options both at revisions before
        // `RenderOptions` became non-exhaustive and after.
        let mut options = RenderOptions::default();
        options.display_mode = Some(display);
        if name == "metadata" {
            options.font_size_px = 12.5;
            options.fg_color = "#74419e80".into();
        }
        (name, columns.next().unwrap(), options)
    })
}
