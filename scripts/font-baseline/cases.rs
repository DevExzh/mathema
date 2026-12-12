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

// This module is copied into both current and historical renderers. The
// latter return the box or ID directly. Both must produce a complete trace.
#[allow(dead_code)]
pub(super) trait TraceLayout<T> {
    fn for_trace(self) -> T;
}

impl<T> TraceLayout<T> for T {
    fn for_trace(self) -> T {
        self
    }
}

impl<T, E: std::fmt::Debug> TraceLayout<T> for Result<T, E> {
    fn for_trace(self) -> T {
        self.unwrap()
    }
}
