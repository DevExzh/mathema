//! Issue #30: what the OMML for Word and PowerPoint says about an equation
//! holds for every construct, not only for the ones that were reported. The
//! spacing has its own test, `omml_office_spacing.rs`.

use mathema::{OmmlOptions, OmmlRunProperties, from_latex, from_omml};

#[path = "support/omml_schema.rs"]
mod omml_schema;
use omml_schema::{check_schema, dialects};

/// Constructs that draw something besides their characters.
const DRAWN: &[&str] = &[
    r"\frac{a}{b}",
    r"\binom{a}{b}",
    r"\tfrac{a}{b}",
    r"\sqrt{x}",
    r"\sqrt[3]{x}",
    r"\left(x\right)",
    r"\left[\frac{a}{b}\right\}",
    r"\left(a\middle|b\right)",
    r"\begin{pmatrix}a\\b\end{pmatrix}",
    r"\begin{cases}a\\b\end{cases}",
    r"\hat{x}",
    r"\vec{x}",
    r"\widetilde{xy}",
    r"\overline{x}",
    r"\underline{x}",
    r"\overbrace{x}^{n}",
    r"\underbrace{x}_{n}",
    r"\overbracket{x}",
    r"\overrightarrow{AB}",
    r"\Overrightarrow{AB}",
    r"\overgroup{AB}",
    r"\underrightarrow{AB}",
    r"\boxed{x}",
    r"\cancel{x}",
    r"\sum_{i}^{n} x",
    r"\int x",
    r"\displaystyle\int x",
    r"\int\limits_a^b x",
    r"\oint_C f",
    r"\iint f",
    r"\bigcup_i A",
    r"\sin x",
    r"\smallint x",
    r"x_i^2 + y",
    r"\mathbin{\mathrm{mod}} b",
    r"\text{and}",
];

const OBJECTS: [&str; 8] = [
    "acc",
    "bar",
    "borderBox",
    "d",
    "f",
    "groupChr",
    "nary",
    "rad",
];

/// Every object that draws a sign, and every run, has the color of the
/// formula it is in.
#[test]
fn every_sign_and_run_is_colored() {
    let [_, word, drawing] = dialects();
    for latex in DRAWN {
        for (options, color) in [
            (&word, r#"<w:color w:val="FF0000"/>"#),
            (&drawing, r#"<a:srgbClr val="FF0000"/>"#),
        ] {
            let parsed = from_latex(&format!(r"\textcolor{{red}}{{{latex}}}")).unwrap();
            let (omml, diagnostics) = parsed.to_omml_with_options(options).unwrap();
            check_schema(&omml);
            assert!(
                !diagnostics.iter().any(|d| d.message.contains("color")),
                "{latex}: {diagnostics:?}"
            );
            for object in OBJECTS {
                let objects = omml.matches(&format!("<m:{object}>")).count();
                let properties: Vec<_> = omml
                    .split(&format!("<m:{object}Pr>"))
                    .skip(1)
                    .map(|rest| rest.split(&format!("</m:{object}Pr>")).next().unwrap())
                    .collect();
                assert_eq!(properties.len(), objects, "{latex}: {omml}");
                for found in properties {
                    let control = found.split("<m:ctrlPr>").nth(1).unwrap_or_default();
                    assert!(control.contains(color), "{latex} m:{object}: {omml}");
                }
            }
            for run in omml.split("<m:r>").skip(1) {
                let run = run.split("</m:r>").next().unwrap();
                let blank = ["\u{200B}", "\u{2009}", " "]
                    .iter()
                    .any(|blank| run.ends_with(&format!(">{blank}</m:t>")));
                assert!(blank || run.contains(color), "{latex}: {run}: {omml}");
            }
            // The reader has the color of all of it, and writes it again.
            let read = from_omml(&omml).unwrap();
            assert!(read.diagnostics().is_empty(), "{latex}: {omml}");
            let (again, _) = read.to_omml_with_options(options).unwrap();
            assert_eq!(again, omml, "{latex}");
        }
    }
}

/// A sign and its content can have different colors.
#[test]
fn a_sign_has_its_own_color() {
    let word = dialects()[1];
    for latex in [
        r"\textcolor{red}{\sqrt{\textcolor{blue}{x}}}",
        r"\textcolor{red}{\frac{a}{\textcolor{blue}{\hat{b}}}}+c",
        r"\sqrt{\textcolor{red}{\left(x\right)}}",
    ] {
        let parsed = from_latex(latex).unwrap();
        let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
        let (again, _) = from_omml(&omml)
            .unwrap()
            .to_omml_with_options(&word)
            .unwrap();
        assert_eq!(again, omml, "{latex}");
    }
    // Word writes an object's properties into every object of an equation it
    // has edited. A run in a colored object with no color is black.
    let omml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:rad><m:radPr><m:degHide m:val="1"/><m:ctrlPr><w:rPr><w:rFonts w:ascii="Cambria Math"/><w:color w:val="FF0000"/></w:rPr></m:ctrlPr></m:radPr><m:deg/><m:e><m:r><m:t>x</m:t></m:r></m:e></m:rad></m:oMath>"#;
    let latex = from_omml(omml).unwrap().to_latex().unwrap();
    assert_eq!(latex, r"\textcolor{#FF0000}{\sqrt{\textcolor{#000000}{x}}}");
}

/// Word draws a character that is no mark through the base of an `m:acc`, and
/// puts the base under an `m:groupChr` at the top unless it is told not to.
#[test]
fn marks_are_over_their_base() {
    for latex in [
        r"\overrightarrow{AB}",
        r"\overleftarrow{AB}",
        r"\overleftrightarrow{AB}",
        r"\Overrightarrow{AB}",
        r"\overrightharpoon{AB}",
        r"\overleftharpoon{AB}",
        r"\overgroup{AB}",
        r"\overparen{AB}",
        r"\overlinesegment{AB}",
        r"\overbracket{AB}",
        r"\overbrace{AB}",
        r"\widehat{AB}",
        r"\vec{a}",
        r"\mathring{a}",
        r"\ddddot{a}",
    ] {
        for options in &dialects()[1..] {
            let parsed = from_latex(latex).unwrap();
            let (omml, _) = parsed.to_omml_with_options(options).unwrap();
            check_schema(&omml);
            if let Some(rest) = omml.split(r#"<m:accPr><m:chr m:val=""#).nth(1) {
                let mark = rest.chars().next().unwrap();
                assert!(
                    matches!(mark, '\u{300}'..='\u{36F}' | '\u{20D0}'..='\u{20FF}'),
                    "{latex}: {omml}"
                );
            } else {
                assert!(
                    omml.contains(r#"<m:pos m:val="top"/><m:vertJc m:val="bot"/>"#),
                    "{latex}: {omml}"
                );
            }
        }
    }
}

/// Weight and slant are kept in every font of text.
#[test]
fn text_keeps_its_weight_and_slant() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    for outer in ["text", "textrm", "textsf", "texttt", "textnormal"] {
        for (inner, properties) in [
            (r"\textbf{b}", "<w:rPr><w:b/></w:rPr>"),
            (r"\textit{b}", "<w:rPr><w:i/></w:rPr>"),
            (r"\textbf{\textit{b}}", "<w:rPr><w:b/><w:i/></w:rPr>"),
        ] {
            let latex = format!(r"\{outer}{{a {inner}}}");
            let parsed = from_latex(&latex).unwrap();
            let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
            assert!(
                omml.contains(&format!("{properties}<m:t>b</m:t>")),
                "{latex}: {omml}"
            );
        }
    }
}

/// Operators read back with their class, and a sign as itself.
#[test]
fn operators_read_back_as_operators() {
    let word = dialects()[1];
    for (latex, back) in [
        (r"a\mathbin{x}b", r"a\mathbin{x}b"),
        (r"a\mathrel{R}b", r"a\mathbin{R}b"),
        (r"a:b", r"a:b"),
        (r"a\bigcirc b", r"a\bigcirc b"),
        (r"a\textcolor{red}{:}b", r"a\textcolor{#FF0000}{:}b"),
        (r"\sin x", "\\sin\u{2061}x"),
    ] {
        let parsed = from_latex(latex).unwrap();
        let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
        let read = from_omml(&omml).unwrap();
        assert!(read.diagnostics().is_empty(), "{latex}: {omml}");
        let expected = from_latex(back).unwrap().to_mathml().unwrap();
        assert_eq!(read.to_mathml().unwrap(), expected, "{latex}: {omml}");
    }
    // Pure OMML still keeps every class.
    let parsed = from_latex(r"a\mathop{x}b").unwrap();
    let back = from_omml(&parsed.to_omml().unwrap()).unwrap();
    assert_eq!(back.to_latex().unwrap(), parsed.to_latex().unwrap());
}

/// The formulas of the issue.
#[test]
fn reported_formulas() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    let emulated = |content: &str| {
        format!(
            r#"<m:box><m:boxPr><m:opEmu m:val="1"/><m:noBreak m:val="0"/></m:boxPr><m:e>{content}</m:e></m:box>"#
        )
    };
    let run = |text: &str| format!("<m:r><m:t>{text}</m:t></m:r>");
    let upright: String = ["m", "o", "d"]
        .map(|c| format!(r#"<m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>{c}</m:t></m:r>"#))
        .concat();
    for (latex, expected) in [
        (
            r"(a \cdot b) \mathbin{\mathrm{mod}} 257",
            emulated(&upright),
        ),
        (
            r"f\mathrel{\mathop{:}}=g",
            emulated(&run(":")) + &run("=") + &run("g"),
        ),
        (
            r"c\mathop{\delta}e",
            format!(
                "<m:func><m:fName>{}</m:fName><m:e>{}</m:e></m:func>",
                run("δ"),
                run("e")
            ),
        ),
        (
            r"\sum_{\begin{subarray}{l} i\in\Lambda\\ 0<j<n\end{subarray}}",
            "<m:m>".to_owned(),
        ),
    ] {
        let parsed = from_latex(latex).unwrap();
        assert!(parsed.diagnostics().is_empty(), "{latex}");
        let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
        check_schema(&omml);
        assert!(omml.contains(&expected), "{latex}: {omml}");
    }
}

/// Operators nested in each other, and long lists, take bounded work and
/// stay as deep as the reader goes.
#[test]
fn operators_take_operands_within_bounds() {
    let word = dialects()[1];
    for latex in [
        r"\sin ".repeat(5_000) + "x",
        r"\sum ".repeat(400) + "x",
        r"\mathop{a}b".repeat(5_000),
        format!(r"\int {}", "x".repeat(20_000)),
        format!(r"\int {}x", "(".repeat(5_000)),
    ] {
        let Ok(parsed) = from_latex(&latex) else {
            continue;
        };
        let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
        from_omml(&omml).unwrap();
        assert!(omml.len() < 400 * latex.len(), "{}", omml.len());
    }
}

/// The text of `omml` in order, without what only spaces or fills it.
fn shown(omml: &str) -> String {
    omml.split("<m:t")
        .skip(1)
        .filter_map(|rest| rest.split_once('>')?.1.split("</m:t>").next())
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace() && !matches!(c, '\u{200B}' | '\u{2061}'))
        .collect()
}

/// How far the operand of an operator goes, which the space after it shows:
/// `[x]` is an `m:func` or an `m:nary`, with its argument after `|`.
#[test]
fn operands_end_where_tex_sets_space() {
    let [pure, word, drawing] = dialects();
    let outline = |omml: &str| {
        let mut out = String::new();
        for tag in omml.split('<').skip(1) {
            let (tag, text) = tag.split_once('>').unwrap();
            match tag.split(' ').next().unwrap() {
                "m:func" | "m:nary" => out.push('['),
                "/m:func" | "/m:nary" => out.push(']'),
                "/m:fName" | "/m:sup" => out.push('|'),
                "m:box" => out.push('{'),
                "/m:box" => out.push('}'),
                "m:chr" => out.push_str(tag.split('"').nth(1).unwrap()),
                "m:t" => out.push_str(text),
                _ => {},
            }
        }
        out
    };
    for (latex, expected) in [
        (r"\int f(x)\,dx", "[∫|f(x)\u{2009}dx]"),
        (r"\int f(x)+g", "[∫|f(x)]+g"),
        (r"\sum_i a_i b_i = c", "[∑i|aibi]=c"),
        (r"\sin x=y", "[sin|x]=y"),
        (r"\sin x,y", "[sin|x],y"),
        (r"\sin x\cos y", "[sin|x][cos|y]"),
        (r"\log\sin x", "[log|[sin|x]]"),
        (r"\sin(x+y)z-w", "[sin|(x+y)z]−w"),
        (r"(\sin x)y", "([sin|x])y"),
        (r"\sin -x", "[sin|−x]"),
        // The sum in the limit does not take the operand of the outer one.
        (r"\sum_{\sum_i} a b", "[∑[∑i|\u{200B}]|ab]"),
        (r"\mathop{x_{\sin}} a b", "[xsin|ab]"),
        (r"\sum :b", "[∑|\u{200B}]{:}b"),
        (r"\sum = b", "[∑|=b]"),
        (r"\sin \quad x", "sin\u{2003}x"),
        // `\idotsint` is `\int\cdots\int`, with signs of one size.
        (r"\idotsint x\,dx = 1", "[∫|⋯][∫|x\u{2009}dx]=1"),
        (r"a+\idotsint", "a+[∫|⋯][∫|\u{200B}]"),
        (r"\idotsint_V f(x)", "[∫|⋯][∫V|f(x)]"),
        (r"\int\idotsint x", "[∫|[∫|⋯][∫|x]]"),
        (r"\frac{\idotsint_a^b f}{2}", "[∫|⋯][∫ab|f]2"),
        (r"a\sin", "a\u{2009}sin"),
        (r"a, \mathrel{R} b", "a,\u{2009}{R}b"),
    ] {
        let parsed = from_latex(latex).unwrap();
        for options in [&word, &drawing] {
            let (omml, _) = parsed.to_omml_with_options(options).unwrap();
            check_schema(&omml);
            assert_eq!(outline(&omml), expected, "{latex}: {omml}");
            let plain = parsed.to_omml_with_options(&pure).unwrap().0;
            if !latex.contains("idotsint") {
                assert_eq!(shown(&omml), shown(&plain), "{latex}");
            }
        }
    }
}

/// Word splits names and numbers into runs, and gives every object an
/// `m:ctrlPr`: they are one name and one number in a colored object too.
#[test]
fn runs_in_a_colored_object_are_joined() {
    for (color, latex) in [
        ("000000", r"\textcolor{#000000}{\frac{\sin{}x}{123}}"),
        (
            "FF0000",
            r"\textcolor{#FF0000}{\frac{\textcolor{#000000}{\sin}{}\textcolor{#000000}{x}}{\textcolor{#000000}{123}}}",
        ),
    ] {
        let upright =
            |t: &str| format!(r#"<m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>{t}</m:t></m:r>"#);
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:f><m:fPr><m:ctrlPr><w:rPr><w:color w:val="{color}"/></w:rPr></m:ctrlPr></m:fPr><m:num><m:func><m:fName>{}{}</m:fName><m:e><m:r><m:t>x</m:t></m:r></m:e></m:func></m:num><m:den><m:r><m:t>12</m:t></m:r><m:r><m:t>3</m:t></m:r></m:den></m:f></m:oMath>"#,
            upright("si"),
            upright("n")
        );
        assert_eq!(from_omml(&omml).unwrap().to_latex().unwrap(), latex);
    }
}

/// An arrow with no accent command is written as a command in LaTeX.
#[test]
fn group_arrows_have_commands_in_latex() {
    for arrow in ["⇒", "⇐", "⇔", "⇌", "↑", "↦", "↼", "⇀", "→", "↔"] {
        for pos in ["top", "bot"] {
            let omml = format!(
                r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:groupChr><m:groupChrPr><m:chr m:val="{arrow}"/><m:pos m:val="{pos}"/></m:groupChrPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:groupChr></m:oMath>"#
            );
            let latex = from_omml(&omml).unwrap().to_latex().unwrap();
            assert!(latex.is_ascii(), "{arrow} {pos}: {latex}");
        }
    }
}

/// An equation array in a colored brace keeps its columns, in however many
/// runs its rows are.
#[test]
fn alignment_points_in_a_colored_object_are_kept() {
    let run = |t: &str| format!("<m:r><m:t>{t}</m:t></m:r>");
    let read = |rows: [&[&str]; 2], color: &str| {
        let rows: String = rows
            .iter()
            .map(|runs| {
                format!(
                    "<m:e>{}</m:e>",
                    runs.iter().map(|t| run(t)).collect::<String>()
                )
            })
            .collect();
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:d><m:dPr><m:begChr m:val="{{"/><m:endChr m:val=""/>{color}</m:dPr><m:e><m:eqArr>{rows}</m:eqArr></m:e></m:d></m:oMath>"#
        );
        from_omml(&omml).unwrap().to_latex().unwrap()
    };
    let red = r#"<m:ctrlPr><w:rPr><w:color w:val="FF0000"/></w:rPr></m:ctrlPr>"#;
    let plain = read([&["a&amp;=b"], &["c&amp;=d"]], "");
    for rows in [
        [&["a&amp;=b"][..], &["c&amp;=d"][..]],
        [&["a", "&amp;=b"], &["c", "&amp;", "=d"]],
    ] {
        let colored = read(rows, red);
        assert!(!colored.contains(r"\&"), "{colored}");
        // The same formula, but for the colors.
        let config = mathema::Config::default().with_ignore_color(true);
        let without = mathema::from_latex_with(&colored, &config).unwrap();
        let expected = from_latex(&plain).unwrap().to_mathml().unwrap();
        assert_eq!(without.to_mathml().unwrap(), expected, "{colored}");
    }
}

/// Parts of a name in different colors are not one name.
#[test]
fn name_parts_of_different_colors_stay_apart() {
    let omml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:f><m:fPr><m:ctrlPr><w:rPr><w:color w:val="FF0000"/></w:rPr></m:ctrlPr></m:fPr><m:num><m:func><m:fName><m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>si</m:t></m:r><m:r><m:rPr><m:sty m:val="p"/></m:rPr><w:rPr><w:color w:val="FF0000"/></w:rPr><m:t>n</m:t></m:r></m:fName><m:e><m:r><m:t>x</m:t></m:r></m:e></m:func></m:num><m:den><m:r><m:t>2</m:t></m:r></m:den></m:f></m:oMath>"#;
    let latex = from_omml(omml).unwrap().to_latex().unwrap();
    assert!(
        latex.contains(r"\textcolor{#000000}{\mathrm{si}}\mathrm{n}"),
        "{latex}"
    );
}

/// The argument of a function in the name of another is no name.
#[test]
fn an_operand_in_a_name_is_no_name() {
    let parsed = from_latex(r"\mathop{\sin x y}z").unwrap();
    let (omml, _) = parsed.to_omml_with_options(&dialects()[1]).unwrap();
    assert!(
        omml.contains("<m:r><m:t>x</m:t></m:r><m:r><m:t>y</m:t></m:r>"),
        "{omml}"
    );
}
