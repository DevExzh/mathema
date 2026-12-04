//! A style, size or color switch inside a group reads back from MathML as
//! the scope it was written as (`<mstyle>`), wherever in the group it is.

use mathema::{Format, convert, from_latex, from_mathml};

const SWITCHES: &[&str] = &[
    r"\textstyle",
    r"\displaystyle",
    r"\scriptstyle",
    r"\large",
    r"\small",
    r"\color{red}",
];

/// Each switch at the start, in the middle and at the end of a group, in a
/// few lists around it, and two switches in one group.
fn sources() -> Vec<String> {
    let mut sources = Vec::new();
    for switch in SWITCHES {
        for group in [
            format!("{{{switch} a b}}"),
            format!("{{a {switch} b}}"),
            format!("{{a b {switch}}}"),
        ] {
            sources.push(format!("x{group}y"));
            sources.push(format!("x+{group}"));
            sources.push(format!(r"\left({group}\right)"));
            sources.push(group);
        }
        for other in SWITCHES {
            sources.push(format!("x{{a {switch} b {other} c}}y"));
        }
    }
    sources
}

#[test]
fn switches_in_groups_read_back_as_written() {
    for source in sources() {
        let written = convert(&source, Format::LaTeX, Format::MathML).unwrap();
        assert_eq!(
            from_latex(&source).unwrap().to_mathml().unwrap(),
            written,
            "{source}"
        );
        let reread = from_mathml(&written).unwrap();
        assert_eq!(reread.to_mathml().unwrap(), written, "{source}");
        assert_eq!(
            convert(&written, Format::MathML, Format::MathML).unwrap(),
            written,
            "{source}"
        );
    }
}
