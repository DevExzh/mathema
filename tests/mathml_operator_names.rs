//! An operator name of one operator glyph (`\operatorname{:}`) through
//! MathML: the writer gives its `<mo>` the thin spaces of every operator name,
//! which the reader reads as the name's own, not as an author's spacing of the
//! glyph. A colon between its author's spaces keeps them.

use mathema::{Format, convert};

fn through_mathml(latex: &str) -> String {
    let mathml = convert(latex, Format::LaTeX, Format::MathML).unwrap();
    convert(&mathml, Format::MathML, Format::LaTeX).unwrap()
}

#[test]
fn a_colon_operator_name_is_written_as_every_operator_name() {
    assert_eq!(
        convert(r"\operatorname{:}x", Format::LaTeX, Format::MathML).unwrap(),
        concat!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">"#,
            r#"<mo data-mathema-operator="name" lspace="0.1667em" rspace="0.1667em">:</mo>"#,
            "<mi>x</mi></math>",
        ),
    );
}

#[test]
fn operator_names_of_operator_glyphs_read_back_as_themselves() {
    for name in [":", "=", ",", "+", ";", "<", "a:b", "::", r"\colon"] {
        for form in [
            r"\operatorname{N}x",
            r"\operatorname*{N}x",
            r"a\operatorname{N}b",
            r"\operatorname{N}",
            r"\operatorname{N}_a^b x",
            r"\operatorname*{N}_a x",
        ] {
            let latex = form.replace('N', name);
            let first = through_mathml(&latex);
            assert_eq!(
                convert(&latex, Format::LaTeX, Format::LaTeX).unwrap(),
                first,
                "{latex}"
            );
            assert_eq!(through_mathml(&first), first, "{latex}");
        }
    }
}

#[test]
fn a_colon_keeps_the_spaces_its_author_gave_it() {
    let latex = |mathml: &str| convert(mathml, Format::MathML, Format::LaTeX).unwrap();
    assert_eq!(
        latex(r#"<math><mi>a</mi><mo lspace="0.1em" rspace="0.1em">:</mo><mi>b</mi></math>"#),
        r"a\hspace{0.1em}{:}\hspace{0.1em}b"
    );
    // Spaces other than an operator name's on a name are its author's too.
    assert_eq!(
        latex(concat!(
            r#"<math><mi>a</mi><mo data-mathema-operator="name" lspace="0.4em" "#,
            r#"rspace="0.1667em">:</mo><mi>b</mi></math>"#
        )),
        r"a{\hspace{0.4em}\operatorname{:}\hspace{0.1667em}}b"
    );
}
