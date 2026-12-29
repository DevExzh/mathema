//! Issue #30: what the OMML for Word and PowerPoint says about an equation
//! holds for every construct, not only for the ones that were reported. The
//! spacing has its own test, `omml_office_spacing.rs`.

use mathema::{OmmlAtomBoxes, OmmlOptions, OmmlRunProperties, from_latex, from_omml};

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
            // A run in OMML does not say that its sign is a small one.
            if !latex.contains("smallint") {
                assert_eq!(again, omml, "{latex}");
            }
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

/// Word draws an arrow that is no mark through the base of an `m:acc`, and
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
                // A bracket stays an accent: Word for Windows 2019 draws the
                // base of a group character smaller (#30).
                let mark = rest.chars().next().unwrap();
                assert!(
                    matches!(
                        mark,
                        '\u{300}'..='\u{36F}'
                            | '\u{20D0}'..='\u{20FF}'
                            | '\u{23B4}'
                            | '\u{23DC}'..='\u{23E1}'
                    ),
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

/// Operators Word does not space read back with their space, and a colon
/// that is a relation as U+2236 RATIO, which Word spaces.
#[test]
fn operators_read_back_with_their_space() {
    let word = dialects()[1];
    for (latex, back) in [
        (r"a\mathbin{x}b", r"a\:x\:b"),
        (r"a\mathrel{R}b", r"a\;R\;b"),
        (r"a:b", r"a\vcentcolon b"),
        // The circle reads back as an operator with the space written
        // beside it, which the reader cannot tell from one the source has.
        (r"a\bigcirc b", r"a\:\bigcirc\:b"),
        (r"a\mathrel{\bigcirc} b", r"a\;\bigcirc\;b"),
        (
            r"a\textcolor{red}{:}b",
            r"a\textcolor{#FF0000}{\vcentcolon}b",
        ),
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
    let run = |text: &str| format!("<m:r><m:t>{text}</m:t></m:r>");
    // Word for Windows 2019 draws the content of an `m:box` with `m:opEmu`
    // smaller (#30), so an operator Word does not space has TeX's space
    // written beside it.
    let emulated = |content: &str| format!("{}{content}{}", run("\u{205F}"), run("\u{205F}"));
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
            run("f") + &run("\u{2236}") + &run("=") + &run("g"),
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
        assert!(!omml.contains("m:opEmu"), "{latex}: {omml}");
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
        // A colon that is a relation is U+2236 RATIO for Word.
        .map(|c| if c == '\u{2236}' { ':' } else { c })
        .collect()
}

/// How far the operand of an operator goes, which the space after it shows:
/// `[x]` is an `m:func` or an `m:nary`, with its argument after `|`. A limit
/// an n-ary operator does not have holds U+200B.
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
        (r"\int f(x)\,dx", "[∫\u{200B}\u{200B}|f(x)\u{2009}dx]"),
        (r"\int f(x)+g", "[∫\u{200B}\u{200B}|f(x)]+g"),
        (r"\sum_i a_i b_i = c", "[∑i\u{200B}|aibi]=c"),
        (r"\sin x=y", "[sin|x]=y"),
        (r"\sin x,y", "[sin|x],y"),
        (r"\sin x\cos y", "[sin|x][cos|y]"),
        (r"\log\sin x", "[log|[sin|x]]"),
        (r"\sin(x+y)z-w", "[sin|(x+y)z]−w"),
        (r"(\sin x)y", "([sin|x])y"),
        (r"\sin -x", "[sin|−x]"),
        // The sum in the limit does not take the operand of the outer one.
        (r"\sum_{\sum_i} a b", "[∑[∑i\u{200B}|\u{200B}]\u{200B}|ab]"),
        (r"\mathop{x_{\sin}} a b", "[xsin|ab]"),
        (r"\sum :b", "[∑\u{200B}\u{200B}|\u{200B}]\u{2236}b"),
        (r"\sum = b", "[∑\u{200B}\u{200B}|=b]"),
        (r"\sin \quad x", "sin\u{2003}x"),
        // `\idotsint` is `\int\cdots\int`, with signs of one size.
        (
            r"\idotsint x\,dx = 1",
            "[∫\u{200B}\u{200B}|⋯][∫\u{200B}\u{200B}|x\u{2009}dx]=1",
        ),
        (
            r"a+\idotsint",
            "a+[∫\u{200B}\u{200B}|⋯][∫\u{200B}\u{200B}|\u{200B}]",
        ),
        (
            r"\idotsint_V f(x)",
            "[∫\u{200B}\u{200B}|⋯][∫V\u{200B}|f(x)]",
        ),
        (
            r"\int\idotsint x",
            "[∫\u{200B}\u{200B}|[∫\u{200B}\u{200B}|⋯][∫\u{200B}\u{200B}|x]]",
        ),
        (
            r"\frac{\idotsint_a^b f}{2}",
            "[∫\u{200B}\u{200B}|⋯][∫ab|f]2",
        ),
        (r"a\sin", "a\u{2009}sin"),
        (r"a, \mathrel{R} b", "a,R\u{2005}b"),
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

/// A large sign is large in Word wherever it is: in a run it would be small,
/// and one beside an `m:nary` another size.
#[test]
fn every_large_sign_is_an_nary() {
    let math = |content: &str| {
        format!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">{content}</math>"#
        )
    };
    let int = "<mo>∫</mo>";
    for content in [
        format!("<mrow>{int}{int}</mrow><mi>b</mi>"),
        format!("<mrow>{int}{int}{int}</mrow><mi>b</mi>"),
        format!("<munder><mrow>{int}{int}</mrow><mi>D</mi></munder><mi>f</mi>"),
        format!("<msub><mrow>{int}{int}</mrow><mi>D</mi></msub><mi>f</mi>"),
        format!("<mrow>{int}<mo>…</mo>{int}</mrow><mi>b</mi>"),
        format!("{int}<mo>⋯</mo>{int}<mi>b</mi>"),
        "<mi>b</mi><mo>∑</mo><mo>=</mo><mi>b</mi><mo>∑</mo><mi>b</mi>".to_owned(),
        format!("<mfrac><mrow>{int}<mi>b</mi></mrow>{int}</mfrac>"),
        format!(r#"<mstyle mathcolor="red">{int}</mstyle><mi>b</mi>"#),
        format!("<msubsup>{int}<mn>0</mn><mn>1</mn></msubsup>"),
    ] {
        let parsed = mathema::from_mathml(&math(&content)).unwrap();
        let signs = content.matches(['∫', '∑']).count();
        for options in &dialects()[1..] {
            let (omml, _) = parsed.to_omml_with_options(options).unwrap();
            check_schema(&omml);
            assert_eq!(omml.matches("<m:nary>").count(), signs, "{content}: {omml}");
            assert!(
                !omml.contains("<m:t>∫") && !omml.contains("<m:t>∑"),
                "{omml}"
            );
        }
    }
    // The scripts of a group are beside its last sign, with the operand in it.
    for (content, sub) in [
        (
            format!("<msub><mrow>{int}{int}</mrow><mi>D</mi></msub><mi>f</mi>"),
            "D",
        ),
        (format!("<mrow>{int}{int}</mrow><mi>f</mi>"), ""),
    ] {
        let parsed = mathema::from_mathml(&math(&content)).unwrap();
        let (omml, _) = parsed.to_omml_with_options(&dialects()[1]).unwrap();
        let last = omml.rsplit("<m:nary>").next().unwrap();
        let (scripts, body) = last.split_once("<m:e>").unwrap();
        assert!(!omml.contains("<m:sSub>"), "{omml}");
        assert_eq!(scripts.contains("<m:t>D</m:t>"), sub == "D", "{omml}");
        assert!(body.starts_with("<m:r><m:t>f</m:t></m:r></m:e>"), "{omml}");
    }
    // As scripts of the sign, not of a box around it.
    let omml = format!(
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:sSub><m:e><m:r><m:t>∑</m:t></m:r></m:e><m:sub><m:r><m:t>i</m:t></m:r></m:sub></m:sSub><m:r><m:t>{}</m:t></m:r></m:oMath>"#,
        "b=c"
    );
    let (word, _) = from_omml(&omml)
        .unwrap()
        .to_omml_with_options(&dialects()[1])
        .unwrap();
    assert!(word.contains(r#"<m:limLoc m:val="subSup"/>"#), "{word}");
    assert!(!word.contains("<m:sSub>"), "{word}");
}

/// What is written reads back at every depth where signs in runs do.
#[test]
fn deep_operators_read_back() {
    for (before, after, deepest) in [
        (r"\idotsint_{", "}", 126),
        (r"\idotsint\sqrt{", "}", 64),
        (r"\idotsint\frac{a}{", "}", 64),
        (r"\int_{", "}", 126),
    ] {
        for depth in 1..=deepest {
            let latex = format!("{}x{}", before.repeat(depth), after.repeat(depth));
            let parsed = from_latex(&latex).unwrap();
            for options in &dialects()[1..] {
                let (omml, _) = parsed.to_omml_with_options(options).unwrap();
                from_omml(&omml)
                    .and_then(|read| read.to_latex())
                    .unwrap_or_else(|error| panic!("{before} {depth}: {error}"));
            }
        }
    }
}

/// Signs without an operand read back in one another, so that a chain of them
/// in each level is as deep as it is long. What the plain dialect writes can be
/// read and written again, and so can what is written for Word.
#[test]
fn deep_chains_of_signs_read_back() {
    const SUM: &str = "<mo>∑</mo>";
    const RED: &str = r#"<mo mathcolor="red">∑</mo>"#;
    // What is before the signs of a level, the sign, what is after them, and
    // the end of the level.
    let levels = [
        ("", SUM, "<msqrt>", "</msqrt>"),
        ("", RED, "<msqrt>", "</msqrt>"),
        ("", SUM, "<msqrt><mo>+</mo>", "</msqrt>"),
        ("", SUM, "<msqrt><mi>a</mi><mo>=</mo>", "</msqrt>"),
        ("", SUM, "<mi>sin</mi><msqrt>", "</msqrt>"),
        (
            "",
            SUM,
            "<mfrac><mi>a</mi><mrow><mi>b</mi><mo>,</mo>",
            "</mrow></mfrac>",
        ),
        (
            "",
            SUM,
            "<msup><mi>a</mi><mrow><mo>+</mo>",
            "</mrow></msup>",
        ),
        (
            "<mi>a</mi><mo>+</mo>",
            SUM,
            "<msub><mi>a</mi><mrow>",
            "</mrow></msub>",
        ),
        (
            r#"<mstyle mathcolor="red">"#,
            SUM,
            "<msqrt>",
            "</msqrt></mstyle>",
        ),
        (
            r#"<mstyle mathcolor="red">"#,
            SUM,
            "</mstyle><msqrt>",
            "</msqrt>",
        ),
        (
            "",
            "<msub><mo>∑</mo><mi>i</mi></msub>",
            "<msqrt>",
            "</msqrt>",
        ),
        (
            "",
            "<mo>∑</mo><munder><mo>∑</mo><mi>i</mi></munder>",
            "<msqrt>",
            "</msqrt>",
        ),
        ("", SUM, "<mrow><mo>(</mo><mo>+</mo>", "<mo>)</mo></mrow>"),
        ("<mfenced><mrow>", SUM, "", "</mrow></mfenced>"),
        ("<mfenced>", SUM, "", "</mfenced>"),
        (
            "<mtable><mtr><mtd>",
            SUM,
            "</mtd><mtd>",
            "</mtd></mtr></mtable>",
        ),
    ];
    let word = &dialects()[1];
    std::thread::scope(|scope| {
        for (before, sign, after, end) in levels {
            scope.spawn(move || {
                for signs in [1, 2, 3, 6, 8, 12, 16, 24, 30] {
                    for depth in (1..=33).step_by(if signs < 6 { 4 } else { 1 }) {
                        let open = format!("{before}{}{after}", sign.repeat(signs));
                        let mathml = format!(
                            r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{}<mi>x</mi>{}</math>"#,
                            open.repeat(depth),
                            end.repeat(depth)
                        );
                        // The reader has a limit, too.
                        let Ok(parsed) = mathema::from_mathml(&mathml) else { continue };
                        let plain = parsed.to_omml().and_then(|omml| from_omml(&omml));
                        let office = parsed
                            .to_omml_with_options(word)
                            .and_then(|(omml, _)| from_omml(&omml));
                        let case = format!("{signs} of {open:.60} in {depth} levels");
                        let Ok(plain) = plain else { continue };
                        let office = office.unwrap_or_else(|error| panic!("{case}: {error}"));
                        assert!(office.to_latex().is_ok() || plain.to_latex().is_err(), "{case}");
                        assert!(office.to_mathml().is_ok() || plain.to_mathml().is_err(), "{case}");
                        assert!(
                            office.to_omml_with_options(word).is_ok() || plain.to_omml().is_err(),
                            "{case}"
                        );
                    }
                }
            });
        }
    });
}

/// The colors of drawn parts are levels of what is read, too. A formula that is
/// too deep for them, or has too many signs in one another, has none of them.
#[test]
fn deep_colored_signs_read_back() {
    let keep = dialects()[1].with_atom_boxes(OmmlAtomBoxes::Keep);
    for options in dialects()[1..].iter().chain([&keep]) {
        for (signs, after, depth) in [
            (8, "<msqrt>", 16),
            (8, "<msqrt>", 22),
            (8, "<msqrt>", 33),
            (3, "<msqrt>", 33),
            (8, "<msqrt><mi>a</mi><mo>+</mo>", 17),
        ] {
            let open = format!(
                r#"<mstyle mathcolor="red">{}{after}"#,
                "<mo>∑</mo>".repeat(signs)
            );
            let mathml = format!(
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{}<mi>x</mi>{}</math>"#,
                open.repeat(depth),
                "</msqrt></mstyle>".repeat(depth)
            );
            let (omml, _) = mathema::from_mathml(&mathml)
                .unwrap()
                .to_omml_with_options(options)
                .unwrap();
            let read = from_omml(&omml).unwrap();
            let case = format!("{signs} of {after} in {depth} levels");
            assert!(read.to_latex().is_ok(), "{case}");
            assert!(read.to_mathml().is_ok(), "{case}");
            assert!(read.to_omml_with_options(options).is_ok(), "{case}");
        }
    }
}

/// The signs of every list are in one another, and the box of an operator is
/// a level, too.
#[test]
fn deep_fences_and_boxes_read_back() {
    let omit = OmmlOptions::default().with_atom_boxes(OmmlAtomBoxes::Omit);
    for options in dialects()[1..].iter().chain([&omit]) {
        let check = |case: &str, parsed: mathema::ConvertResult| {
            let (omml, _) = parsed.to_omml_with_options(options).unwrap();
            let read = from_omml(&omml).unwrap_or_else(|error| panic!("{case}: {error}"));
            assert!(read.to_latex().is_ok(), "{case}");
            assert!(read.to_mathml().is_ok(), "{case}");
            assert!(read.to_omml_with_options(options).is_ok(), "{case}");
        };
        for (signs, depth) in [(8, 15), (24, 6), (60, 4)] {
            let mathml = format!(
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{}<mi>x</mi>{}</math>"#,
                format!("<mfenced><mrow>{}", "<mo>∑</mo>".repeat(signs)).repeat(depth),
                "</mrow></mfenced>".repeat(depth)
            );
            check(
                &format!("{signs} in {depth} fences"),
                mathema::from_mathml(&mathml).unwrap(),
            );
        }
        let chain = format!(
            "<mi>a</mi><mo>+</mo>{}<mi>sin</mi><mrow>",
            "<mo>∑</mo>".repeat(4)
        );
        let mathml = format!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{}<mi>x</mi>{}</math>"#,
            chain.repeat(36),
            "</mrow>".repeat(36)
        );
        check(
            "a sum in each argument",
            mathema::from_mathml(&mathml).unwrap(),
        );
        let level = format!(
            r#"<m:nary><m:naryPr><m:chr m:val="∑"/></m:naryPr><m:sub/><m:sup/><m:e>{}</m:e></m:nary><m:rad><m:deg/><m:e>"#,
            "<m:r><m:t>∑</m:t></m:r>".repeat(4)
        );
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{}<m:r><m:t>x</m:t></m:r>{}</m:oMath>"#,
            level.repeat(20),
            "</m:e></m:rad>".repeat(20)
        );
        check("signs in the body of a sum", from_omml(&omml).unwrap());
        for (open, depth) in [
            (r"\sum\sum\sum\mathrel{", 28),
            (r"\sin\sum\sum\sum\mathrel{", 22),
            (r"\sum\sum\sum\sum\sum\sum\sum\sum\mathrel{", 14),
            (r"\char`∑ \char`∑ \char`∑ \char`∑ \mathbin{", 28),
        ] {
            let latex = format!("{}x{}", open.repeat(depth), "}".repeat(depth));
            check(&format!("{depth} of {open}"), from_latex(&latex).unwrap());
        }
    }
}

/// The colors of drawn parts do not depend on the boxes of atoms.
#[test]
fn atom_boxes_keep_colors() {
    let keep = dialects()[1].with_atom_boxes(OmmlAtomBoxes::Keep);
    let (omml, _) = from_latex(r"\textcolor{red}{\frac{a}{b}}")
        .unwrap()
        .to_omml_with_options(&keep)
        .unwrap();
    assert!(omml.contains("<m:ctrlPr>"), "{omml}");
}

/// What is written of a formula with too many signs in one another.
#[test]
fn crowded_formulas_have_no_colored_parts() {
    let word = &dialects()[1];
    let chain = "<mo>∑</mo>".repeat(26);
    for part in [
        "<mfrac><mi>a</mi><mi>b</mi></mfrac>",
        "<msqrt><mi>a</mi></msqrt>",
        r#"<mrow><mo fence="true">(</mo><mi>a</mi><mo fence="true">)</mo></mrow>"#,
        r#"<menclose notation="box"><mi>a</mi></menclose>"#,
    ] {
        for (signs, colored) in [("", true), (chain.as_str(), false)] {
            let mathml = format!(
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{signs}<mstyle mathcolor="red">{part}</mstyle></math>"#
            );
            let (omml, diagnostics) = mathema::from_mathml(&mathml)
                .unwrap()
                .to_omml_with_options(word)
                .unwrap();
            check_schema(&omml);
            assert_eq!(omml.contains("<m:ctrlPr>"), colored, "{omml}");
            assert!(!omml.contains("<m:fPr></m:fPr>"), "{omml}");
            let lost = diagnostics
                .iter()
                .any(|d| d.message.contains("OMML output colors text runs only"));
            assert_eq!(lost, !colored, "{omml}");
            assert!(omml.contains(r#"<w:color w:val="FF0000"/>"#), "{omml}");
        }
    }
    // The color of a frame alone is lost with a warning, too.
    for (depth, lost) in [(1, false), (66, true)] {
        let latex = format!(
            r"{}\fcolorbox{{red}}{{white}}{{$a$}}{}",
            r"\sqrt{".repeat(depth),
            "}".repeat(depth)
        );
        let (omml, diagnostics) = from_latex(&latex)
            .unwrap()
            .to_omml_with_options(word)
            .unwrap();
        assert_eq!(omml.contains("FF0000"), !lost, "{omml}");
        let warned = diagnostics
            .iter()
            .any(|d| d.message.contains("no background or border color"));
        assert_eq!(warned, lost, "{diagnostics:?}");
    }
    // A name after an atom has no thin space of its own.
    for (signs, spaces) in [("", 1), (chain.as_str(), 0)] {
        let mathml = format!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{signs}<mi>a</mi><mi>sin</mi></math>"#
        );
        let (omml, _) = mathema::from_mathml(&mathml)
            .unwrap()
            .to_omml_with_options(word)
            .unwrap();
        assert_eq!(omml.matches('\u{2009}').count(), spaces, "{omml}");
    }
    // LaTeX has its signs with their operands, which are no chain of symbols.
    let latex = format!(r"\sin x + {} x", r"\sum ".repeat(26));
    let (omml, _) = from_latex(&latex)
        .unwrap()
        .to_omml_with_options(word)
        .unwrap();
    assert!(omml.contains("<m:func>"), "{omml}");
}

/// Signs are large up to 24 in one another, whatever has them; what ends an
/// operand ends the count in its own list only.
#[test]
fn signs_in_one_another_are_counted() {
    let large = |content: &str| {
        let mathml =
            format!(r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{content}</math>"#);
        let parsed = mathema::from_mathml(&mathml).unwrap();
        let (omml, _) = parsed.to_omml_with_options(&dialects()[1]).unwrap();
        check_schema(&omml);
        omml.matches("<m:nary>").count()
    };
    let sums = |count: usize| "<mo>∑</mo>".repeat(count);
    let joined = |by: &str| ["<mo>∑</mo><mi>a</mi>"; 60].join(by);
    assert_eq!(large(&format!("{}<mi>a</mi>", sums(24))), 24);
    assert_eq!(large(&format!("{}<mi>a</mi>", sums(25))), 0);
    assert_eq!(large(&joined("<mo>+</mo>")), 60);
    assert_eq!(large(&joined("<mo>=</mo>")), 60);
    assert_eq!(large(&joined("<mo>,</mo>")), 60);
    let inner = format!("<msqrt><mi>b</mi><mo>+</mo>{}<mi>a</mi></msqrt>", sums(12));
    assert_eq!(large(&format!("{}{inner}", sums(12))), 24);
    assert_eq!(large(&format!("{}{inner}", sums(13))), 0);
    let red = format!(r#"<mstyle mathcolor="red">{}</mstyle>"#, sums(13));
    assert_eq!(large(&format!("{red}{inner}")), 0);
    // An `m:nary` that the input has counts, too.
    let nary = r#"<m:nary><m:naryPr><m:chr m:val="∑"/></m:naryPr><m:sub/><m:sup/><m:e>"#;
    let nested = |count: usize| {
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{}<m:rad><m:deg/><m:e><m:r><m:t>∑</m:t></m:r><m:r><m:t>a</m:t></m:r></m:e></m:rad>{}</m:oMath>"#,
            nary.repeat(count),
            "</m:e></m:nary>".repeat(count)
        );
        let (omml, _) = from_omml(&omml)
            .unwrap()
            .to_omml_with_options(&dialects()[1])
            .unwrap();
        omml.matches("<m:nary>").count()
    };
    assert_eq!(nested(23), 24);
    assert_eq!(nested(24), 24);
    // So does a sign that is the base of a script.
    let scripted = |count: usize| {
        let sign = "<m:sSub><m:e><m:r><m:t>∑</m:t></m:r></m:e><m:sub><m:r><m:t>i</m:t></m:r></m:sub></m:sSub>";
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{}<m:r><m:t>a</m:t></m:r></m:oMath>"#,
            sign.repeat(count)
        );
        let (omml, _) = from_omml(&omml)
            .unwrap()
            .to_omml_with_options(&dialects()[1])
            .unwrap();
        omml.matches("<m:nary>").count()
    };
    assert_eq!(scripted(24), 24);
    assert_eq!(scripted(25), 0);
}

/// U+2061 that starts a row applies what is before it, which takes no operand.
#[test]
fn a_row_that_starts_with_apply_is_no_operand() {
    let mathml = r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><mo>⨀</mo><mrow><mo>&#x2061;</mo><mi>g</mi><mo>⨌</mo></mrow></math>"#;
    let (omml, _) = mathema::from_mathml(mathml)
        .unwrap()
        .to_omml_with_options(&dialects()[1])
        .unwrap();
    check_schema(&omml);
    assert!(!omml.contains('\u{2061}'), "{omml}");
}

/// A sign with a size or a weight keeps it, and gives it to nothing else.
#[test]
fn sizes_and_weights_of_signs_are_their_own() {
    let word = |content: &str| {
        let mathml = format!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">{content}</math>"#
        );
        let parsed = mathema::from_mathml(&mathml).unwrap();
        let (omml, _) = parsed.to_omml_with_options(&dialects()[1]).unwrap();
        check_schema(&omml);
        omml
    };
    let size = r#"<w:sz w:val="36"/>"#;
    for (content, sized) in [
        (r#"<mo mathsize="18pt">∫</mo><mi>b</mi><mi>c</mi>"#, 1),
        (
            // The sign, its script, and what fills its empty limit and body.
            r#"<msub mathsize="18pt"><mo>∑</mo><mi>i</mi></msub><mi>b</mi>"#,
            4,
        ),
        (
            r#"<mrow mathsize="18pt"><mo>∫</mo><mo>⋯</mo><mo>∫</mo></mrow><mi>b</mi>"#,
            3,
        ),
    ] {
        let omml = word(content);
        assert_eq!(omml.matches(size).count(), sized, "{content}: {omml}");
        let last = omml.rsplit("<m:r>").next().unwrap();
        assert!(!last.contains(size), "{content}: {omml}");
    }
    // Italic and upright do not show on a sign, and signs have one size.
    let italic =
        word(r#"<mstyle mathvariant="italic"><mo>∑</mo><mi>a</mi></mstyle><mo>∫</mo><mi>b</mi>"#);
    assert_eq!(italic.matches("<m:nary>").count(), 2, "{italic}");
    for content in [
        r#"<mstyle mathvariant="bold"><mo>∑</mo><mi>a</mi></mstyle><mo>∫</mo><mi>b</mi>"#,
        r#"<mo mathsize="18pt">∑</mo><mi>a</mi><mo>∫</mo><mi>b</mi>"#,
    ] {
        assert!(!word(content).contains("m:nary"), "{content}");
    }
    let bold = word(r#"<mstyle mathvariant="bold"><mo>∑</mo></mstyle><mi>b</mi>"#);
    assert!(
        bold.contains(r#"<m:sty m:val="b"/></m:rPr><m:t>∑"#),
        "{bold}"
    );
}

#[test]
fn dots_integrals_have_one_operand_and_one_color() {
    let word = |latex: &str| {
        let parsed = from_latex(latex).unwrap();
        parsed.to_omml_with_options(&dialects()[1]).unwrap().0
    };
    for latex in [r"\idotsint\int x", r"\idotsint_{\int} x"] {
        assert_eq!(word(latex).matches("<m:t>x</m:t>").count(), 1, "{latex}");
    }
    let red = word(r"\textcolor{red}{\idotsint x}");
    assert_eq!(red.matches("<m:nary>").count(), 2, "{red}");
    assert_eq!(
        red.matches(r#"<w:color w:val="FF0000"/>"#).count(),
        4,
        "{red}"
    );
}

/// Parts of a name in different sizes are not one name.
#[test]
fn name_parts_of_different_sizes_stay_apart() {
    let part = |t: &str, size: u32| {
        format!(
            r#"<m:r><m:rPr><m:sty m:val="p"/></m:rPr><w:rPr><w:color w:val="FF0000"/><w:sz w:val="{size}"/></w:rPr><m:t>{t}</m:t></m:r>"#
        )
    };
    let read = |first: u32, second: u32| {
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:func><m:fName>{}{}</m:fName><m:e><m:r><m:t>x</m:t></m:r></m:e></m:func></m:oMath>"#,
            part("si", first),
            part("n", second)
        );
        from_omml(&omml).unwrap().to_latex().unwrap()
    };
    assert!(read(20, 20).contains(r"\sin"), "{}", read(20, 20));
    assert!(!read(40, 20).contains(r"\sin"), "{}", read(40, 20));
}

/// The scripts of a sign in a run are kept, and the operand is in its body.
#[test]
fn large_signs_keep_their_scripts_and_operand() {
    let read = |content: &str| {
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{content}</m:oMath>"#
        );
        let parsed = from_omml(&omml).unwrap();
        parsed.to_omml_with_options(&dialects()[1]).unwrap().0
    };
    let run = |t: &str| format!("<m:r><m:t>{t}</m:t></m:r>");
    let sup = read(&format!(
        "<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>{}",
        run("∑"),
        run("j"),
        run("b")
    ));
    assert!(
        sup.contains(&format!(
            "<m:sup>{}</m:sup><m:e>{}</m:e>",
            run("j"),
            run("b")
        )),
        "{sup}"
    );
    let bare = read(&(run("∑") + &run("b")));
    assert!(
        bare.contains(&format!("<m:e>{}</m:e></m:nary>", run("b"))),
        "{bare}"
    );
    // One in a color of its own does not color the operand.
    let parsed = mathema::from_mathml(
        r#"<math><mstyle mathcolor="red"><mo>∑</mo></mstyle><mi>b</mi></math>"#,
    )
    .unwrap();
    let (colored, _) = parsed.to_omml_with_options(&dialects()[1]).unwrap();
    assert!(!colored.contains("m:func"), "{colored}");
    assert!(
        colored.ends_with(&format!("</m:nary>{}</m:oMath>", run("b"))),
        "{colored}"
    );
}

/// What is a group of large signs, which has its scripts on the last one.
#[test]
fn groups_of_large_signs() {
    let word = |base: &str| {
        let mathml = format!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><msub><mrow>{base}</mrow><mi>V</mi></msub><mi>f</mi></math>"#
        );
        let parsed = mathema::from_mathml(&mathml).unwrap();
        let (omml, _) = parsed.to_omml_with_options(&dialects()[1]).unwrap();
        check_schema(&omml);
        assert_eq!(omml.matches("<m:t>V</m:t>").count(), 1, "{omml}");
        assert_eq!(omml.matches("<m:t>f</m:t>").count(), 1, "{omml}");
        omml
    };
    for base in [
        "<mo>∑</mo><mo>∑</mo>",
        "<mo>∫</mo><mo>…</mo><mo>∫</mo>",
        "<mo>∫</mo><mo>⋯</mo><mo>∫</mo>",
        "<mo>∑</mo><mo>∫</mo>",
    ] {
        let omml = word(base);
        assert!(!omml.contains("<m:sSub>"), "{base}: {omml}");
        assert_eq!(
            omml.matches(r#"<m:limLoc m:val="subSup"/>"#).count(),
            1,
            "{base}: {omml}"
        );
    }
    for base in [
        "<mo>⋯</mo><mo>∫</mo>",
        r#"<mo>∫</mo><mo mathsize="18pt">∫</mo>"#,
        "<mi>a</mi><mo>∫</mo>",
    ] {
        let omml = word(base);
        assert!(omml.contains("<m:sSub>"), "{base}: {omml}");
    }
}

/// Word for Windows 2019 (#30) draws the content of an `m:box` with
/// `m:opEmu` and the base of an `m:groupChr` smaller, sets the body of an
/// n-ary operator with a hidden limit apart from the sign, and draws a
/// placeholder for an empty name of a function. None of these is written for
/// Word, and what is written reads back as what was meant.
#[test]
fn word_2019_draws_every_part_at_its_size() {
    let run = |text: &str| format!("<m:r><m:t>{text}</m:t></m:r>");
    for options in &dialects()[1..] {
        let omml = |latex: &str| {
            let parsed = from_latex(latex).unwrap();
            let (omml, _) = parsed.to_omml_with_options(options).unwrap();
            check_schema(&omml);
            omml
        };
        // An operator Word does not space, beside every kind of atom.
        for latex in [
            r"(a \cdot b) \mathbin{\mathrm{mod}} 257",
            r"a \bigcirc b",
            r"A \mathrel{\mathop{:}}= B",
            r"a \mathrel{\text{is}} b",
            r"a, \mathrel{R} (b)",
            r"\sum \mathrel{R} b",
            r"x^{a \mathbin{x} b}",
            r"\sin x \mathbin{\mathrm{mod}} \log y",
        ] {
            let omml = omml(latex);
            assert!(!omml.contains("m:opEmu"), "{latex}: {omml}");
        }
        assert!(
            omml(r"a \bigcirc b").contains(&format!(
                "{}{}{}",
                run("\u{205F}"),
                run("\u{25EF}"),
                run("\u{205F}")
            )),
            "{}",
            omml(r"a \bigcirc b")
        );
        assert!(omml(r"A \mathrel{\mathop{:}}= B").contains(&(run("\u{2236}") + &run("="))));
        // The colon keeps its style and color.
        for (latex, sign) in [
            (
                r"{\bf a:b}",
                "<m:rPr><m:sty m:val=\"b\"/></m:rPr><m:t>\u{2236}</m:t>",
            ),
            (
                r"\mathtt{a:b}",
                "<m:rPr><m:scr m:val=\"monospace\"/><m:sty m:val=\"p\"/></m:rPr><m:t>\u{2236}</m:t>",
            ),
            (r"a \mathrel{\textcolor{red}{:}}= b", "\"FF0000\"/>"),
        ] {
            let omml = omml(latex);
            // The run of U+2236 has the properties.
            let run = omml.split("\u{2236}</m:t>").next().unwrap();
            let run = run.rsplit("<m:r>").next().unwrap();
            assert!(
                (run.to_owned() + "\u{2236}</m:t>").ends_with(sign) || run.contains(sign),
                "{latex}: {omml}"
            );
        }
        // A sign Word spaces as no operator, in a class atom, inside an
        // argument and after a binary operator that TeX takes for an ordinary
        // atom (#30 review).
        let m = run("\u{205F}");
        let t = run("\u{2005}");
        for (latex, expected) in [
            (
                r"a \mathrel{\bigcirc} b",
                format!("{t}{}{t}", run("\u{25EF}")),
            ),
            (
                r"a \mathbin{\bigcirc} b",
                format!("{m}{}{m}", run("\u{25EF}")),
            ),
            (r"a \mathbin{:} b", format!("{m}{}{m}", run(":"))),
            (
                r"a \bigcirc \mathrel{R} b",
                format!("{}{t}{}{t}", run("\u{25EF}"), run("R")),
            ),
        ] {
            let omml = omml(latex);
            assert!(omml.contains(&expected), "{latex}: {omml}");
        }
        for latex in [
            r"x^{\int \mathrel{R}} y",
            r"\frac{\int\mathrel{R}}{2} y",
            r"\sqrt{\int\mathrel{R}} y",
        ] {
            let omml = omml(latex);
            assert!(
                omml.ends_with(&(run("y") + "</m:oMath>")),
                "{latex}: {omml}"
            );
            assert!(!omml.contains(&(t.clone() + &run("y"))), "{latex}: {omml}");
        }
        // A bracket over its base is an accent; an arrow stays a group
        // character, which Word draws through the base of an accent.
        for latex in [
            r"\overgroup{AB}",
            r"\overlinesegment{AB}",
            r"\overbracket{AB}",
            r"\overbrace{AB}^{n}",
        ] {
            let omml = omml(latex);
            assert!(
                omml.contains("<m:acc>") && !omml.contains("groupChr"),
                "{latex}: {omml}"
            );
        }
        assert!(omml(r"\Overrightarrow{AB}").contains("<m:groupChr>"));
        // An empty name of a function.
        let empty = omml(r"a + \operatorname{}x");
        assert!(
            empty.contains("<m:fName><m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>\u{200B}</m:t></m:r></m:fName>"),
            "{empty}"
        );
        assert!(!empty.contains("<m:t></m:t>"), "{empty}");
        // Limits an n-ary operator does not have; its operand is its body.
        for (latex, back) in [
            (r"\int f(x)\,dx", r"\int {f(x)\,dx}"),
            (r"\int_V f\,dV", r"\int_V {f\,dV}"),
            (r"\sum^n a", r"\sum^n a"),
            // OMML has no style switch.
            (r"\displaystyle\int x", r"\int x"),
        ] {
            let omml = omml(latex);
            assert!(!omml.contains("Hide"), "{latex}: {omml}");
            let read = from_omml(&omml).unwrap();
            assert_eq!(
                read.to_mathml().unwrap(),
                from_latex(back).unwrap().to_mathml().unwrap(),
                "{latex}: {omml}"
            );
        }
        // A rule of no width is nothing: Word for Windows 2019 draws what a
        // hidden phantom of no width holds.
        assert_eq!(omml(r"a\strut b"), omml("ab"));
        assert!(omml(r"\frac{\strut}{b}").contains(&format!("<m:num>{}</m:num>", run("\u{200B}"))));
    }
    // Pure OMML keeps its boxes and hidden limits.
    let pure = from_latex(r"a\mathop{x}b\int x")
        .unwrap()
        .to_omml()
        .unwrap();
    assert!(
        pure.contains("<m:box>") && pure.contains("m:subHide"),
        "{pure}"
    );
}

/// A space the source has beside a sign Word spaces as no operator is kept
/// in every dialect: the reader cannot tell it from one the writer adds for
/// Word, so it keeps them all (#30 review).
#[test]
fn spaces_beside_a_circle_are_kept() {
    for options in dialects() {
        for (latex, back) in [
            (r"a\;\bigcirc b", r"a\;\bigcirc b"),
            (r"a\;\bigcirc b", r"a\;\bigcirc\:b"),
            (r"a\:\bigcirc\: b", r"a\:\bigcirc\:b"),
            // A thin space is less than the operator's own: Word gets the rest.
            (r"a\bigcirc\,b", r"a\:\bigcirc\mkern1mu \,b"),
        ] {
            let (omml, _) = from_latex(latex)
                .unwrap()
                .to_omml_with_options(&options)
                .unwrap();
            let read = from_omml(&omml).unwrap().to_latex().unwrap();
            // The space stands for the operator's own, so Word gets no
            // other beside it; on the side without one Word gets TeX's.
            let pure = options == OmmlOptions::default();
            if (latex == r"a\;\bigcirc b" && pure != (back == latex))
                || (latex == r"a\bigcirc\,b" && pure)
            {
                continue;
            }
            assert_eq!(read, back, "{options:?} {latex}: {omml}");
        }
        for latex in [
            r"a\bigcirc b",
            r"a\mathrel{\bigcirc}b",
            r"a\bigcirc\,b",
            r"a\mathbin{\mathrm{mod}}b",
            // A relation after an integral reads back as the integral's
            // operand, which is written in it from then on.
            r"\int\mathrel{R} y",
        ] {
            let mut omml = from_latex(latex)
                .unwrap()
                .to_omml_with_options(&options)
                .unwrap()
                .0;
            if latex.starts_with(r"\int") {
                omml = from_omml(&omml)
                    .unwrap()
                    .to_omml_with_options(&options)
                    .unwrap()
                    .0;
            }
            for _ in 0..2 {
                let again = from_omml(&omml)
                    .unwrap()
                    .to_omml_with_options(&options)
                    .unwrap()
                    .0;
                assert_eq!(again, omml, "{options:?} {latex}");
                omml = again;
            }
        }
        for latex in [r"(\bigcirc\;b)", r"\bigcirc\:b"] {
            let (omml, _) = from_latex(latex)
                .unwrap()
                .to_omml_with_options(&options)
                .unwrap();
            let read = from_omml(&omml).unwrap().to_latex().unwrap();
            assert_eq!(read, latex, "{options:?} {latex}: {omml}");
        }
    }
}

/// What the author of #30 saw in Word for Windows 2019 on 2026-12-22, for both
/// Office dialects. The spaces were measured in PDFs of Word 2024.
#[test]
fn numbers_fractions_and_frames_are_as_in_tex() {
    let run = |t: &str| format!("<m:r><m:t>{t}</m:t></m:r>");
    let text = |t: &str| format!("<m:r><m:rPr><m:nor/></m:rPr><m:t>{t}</m:t></m:r>");
    let z = run("\u{200B}");
    for (options, font) in dialects()[1..].iter().zip([
        r#"<w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/></w:rPr>"#,
        r#"<a:rPr><a:latin typeface="Cambria Math"/></a:rPr>"#,
    ]) {
        // Normal text in the font of mathematics.
        let math = |t: &str| text(t).replace("</m:rPr>", &format!("</m:rPr>{font}"));
        let omml = |latex: &str| {
            let (omml, _) = from_latex(latex)
                .unwrap()
                .to_omml_with_options(options)
                .unwrap();
            check_schema(&omml);
            let from = omml.find('>').unwrap() + 1;
            omml[from..omml.len() - "</m:oMath>".len()].to_owned()
        };
        let list = |parts: &[&str]| parts.iter().map(|part| run(part)).collect::<String>();
        for (latex, expected) in [
            // A comma in a number: Word sets no space in normal text.
            (r"0{,}5", run("0") + &math(",") + &run("5")),
            (
                r"1{,}000{,}000",
                run("1") + &math(",") + &run("000") + &math(",") + &run("000"),
            ),
            // A list: U+200B makes Word set the space.
            (r"\{0,1\}", list(&["{", "0", ",", "\u{200B}", "1", "}"])),
            (
                r"[1, 2, 3]",
                list(&["[", "1", ",", "\u{200B}", "2", ",", "\u{200B}", "3", "]"]),
            ),
            (r"(x),1", list(&["(", "x", ")", ",", "\u{200B}", "1"])),
            (r"\ldots,9", list(&["\u{2026}", ",", "\u{200B}", "9"])),
            (r"x{,}y", run("x") + &math(",") + &run("y")),
            (
                r"1{,}5,2",
                run("1") + &math(",") + &list(&["5", ",", "\u{200B}", "2"]),
            ),
            // Word sets it already, or TeX sets none.
            (r"(x,y)", list(&["(", "x", ",", "y", ")"])),
            (r"x,1", list(&["x", ",", "1"])),
            (r"1,x", list(&["1", ",", "x"])),
            (r"1,\,2", list(&["1", ",", "\u{2009}", "2"])),
            // Before a text Word never sets it.
            (r"x,\text{if}", list(&["x", ","]) + &z + &text("if")),
            (r"x\colon\text{if}", list(&["x", ":"]) + &z + &text("if")),
            // A point that starts a number is no punctuation mark.
            (r".5", math(".5")),
            (r"x,.5", list(&["x", ","]) + &z + &math(".5")),
        ] {
            assert_eq!(omml(latex), expected, "{latex}");
        }
        assert!(omml("x_{1,2}").contains(&format!("<m:sub>{}</m:sub>", list(&["1", ",", "2"]))));
        assert!(omml("x^{.5}").contains(&format!("<m:sup>{}</m:sup>", run(".5"))));
        // Read back, a list is a list and a number is a number.
        for latex in [
            r"\{0,1\}",
            r"[1,2,3]",
            r"0{,}5",
            r"1{,}000{,}000",
            r"0{,}5^2",
            r"x{,}y",
            r"\textcolor{#FF0000}{x}\textcolor{#FF0000}{\mathord{,}}y",
            r"x,\text{if}",
            r".5",
            r"x,.5",
            r"x\text{,}y",
            r"\text{.5}",
        ] {
            let (written, _) = from_latex(latex)
                .unwrap()
                .to_omml_with_options(options)
                .unwrap();
            let read = from_omml(&written).unwrap();
            assert_eq!(
                read.to_latex().unwrap(),
                from_latex(latex).unwrap().to_latex().unwrap()
            );
            assert_eq!(read.to_omml_with_options(options).unwrap().0, written);
        }
        // `\tfrac` is a fraction with a bar, not `1/2` on the line.
        let fraction = format!(
            "<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>",
            run("1"),
            run("2")
        );
        assert_eq!(omml(r"\tfrac{1}{2}"), fraction);
        // What is in it is spaced as in any other.
        for parts in [
            "{0,1}{2}",
            "{.5}{x{,}y}",
            r"{x,\text{if}}{2}",
            r"{a\bigcirc b}{c}",
        ] {
            assert_eq!(
                omml(&format!(r"\tfrac{parts}")),
                omml(&format!(r"\frac{parts}")),
            );
        }
        // Digits with a comma that Word has in one run stay as typed.
        let typed = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{}</m:oMath>"#,
            run("{0,1}")
        );
        assert_eq!(from_omml(&typed).unwrap().to_latex().unwrap(), r"\{0,1\}");
        // A linear fraction of OMML stays one.
        let linear = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{}</m:oMath>"#,
            fraction.replace("<m:num>", r#"<m:fPr><m:type m:val="lin"/></m:fPr><m:num>"#)
        );
        let read = from_omml(&linear).unwrap();
        assert_eq!(read.to_latex().unwrap(), r"\tfrac{1}{2}");
        assert!(
            read.to_omml_with_options(options)
                .unwrap()
                .0
                .contains(r#"<m:type m:val="lin"/>"#)
        );
        // Every switch of a frame is written.
        for (latex, switches) in [
            (r"\boxed{x}", "00000000"),
            (r"\cancel{x}", "11110010"),
            (r"\boxed{\cancel{x}}", "00000010"),
        ] {
            let frame: String = [
                "hideTop",
                "hideBot",
                "hideLeft",
                "hideRight",
                "strikeH",
                "strikeV",
                "strikeBLTR",
                "strikeTLBR",
            ]
            .iter()
            .zip(switches.chars())
            .map(|(name, on)| format!(r#"<m:{name} m:val="{on}"/>"#))
            .collect();
            assert!(
                omml(latex).contains(&format!("<m:borderBoxPr>{frame}</m:borderBoxPr>")),
                "{latex}: {}",
                omml(latex)
            );
        }
        // So is every one of a phantom, a root and a mark below.
        for (latex, properties) in [
            (
                r"\vphantom{x}",
                r#"<m:show m:val="0"/><m:zeroWid m:val="1"/><m:zeroAsc m:val="0"/><m:zeroDesc m:val="0"/><m:transp m:val="0"/></m:phantPr>"#,
            ),
            (
                r"\sqrt[3]{x}",
                r#"<m:radPr><m:degHide m:val="0"/></m:radPr>"#,
            ),
            (
                r"\underrightarrow{x}",
                r#"<m:pos m:val="bot"/><m:vertJc m:val="top"/></m:groupChrPr>"#,
            ),
        ] {
            assert!(omml(latex).contains(properties), "{latex}: {}", omml(latex));
        }
        // A brace, a bracket or a parenthesis below is an accent: Word for
        // Windows 2019 draws a group character over a smaller base, wherever
        // it belongs. Word draws these accents below.
        for (latex, mark, back) in [
            (r"\underbrace{AB}", '\u{23DF}', r"\underbrace{AB}"),
            (r"\underbrace{AB}_{n}", '\u{23DF}', r"\underbrace{AB}_n"),
            (
                r"\underlinesegment{AB}",
                '\u{23B5}',
                r"\underlinesegment{AB}",
            ),
            (r"\underbracket{AB}", '\u{23B5}', r"\underlinesegment{AB}"),
            (r"\undergroup{AB}", '\u{23DD}', r"\undergroup{AB}"),
            (r"\underparen{AB}", '\u{23DD}', r"\undergroup{AB}"),
        ] {
            let omml = omml(latex);
            assert!(
                omml.contains(&format!(
                    r#"<m:acc><m:accPr><m:chr m:val="{mark}"/></m:accPr>"#
                )) && !omml.contains("groupChr"),
                "{latex}: {omml}"
            );
            let whole = format!(
                r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{omml}</m:oMath>"#
            );
            assert_eq!(from_omml(&whole).unwrap().to_latex().unwrap(), back);
        }
    }
    // Pure OMML keeps what tells the atoms apart.
    let pure = |latex: &str| from_latex(latex).unwrap().to_omml().unwrap();
    assert!(pure(r"\tfrac{1}{2}").contains(r#"<m:type m:val="lin"/>"#));
    assert!(pure("0,1").contains(&(run("0") + &run(",") + &run("1"))));
    assert!(pure(r"\boxed{x}").contains("<m:borderBox><m:e>"));
    assert!(pure(r"\underbrace{x}").contains("<m:groupChr>"));
}

/// Word draws these three marks of an `m:acc` below the base.
#[test]
fn an_accent_that_is_below_its_base_is_read_as_one() {
    for (mark, latex) in [
        ('\u{23DF}', r"\underbrace{x}"),
        ('\u{23B5}', r"\underlinesegment{x}"),
        ('\u{23DD}', r"\undergroup{x}"),
    ] {
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:acc><m:accPr><m:chr m:val="{mark}"/></m:accPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:acc></m:oMath>"#
        );
        assert_eq!(from_omml(&omml).unwrap().to_latex().unwrap(), latex);
    }
}

/// A brace that belongs below, over a base, is a group character: Word draws
/// an accent of it below. A wide mark below that is no bracket reads back.
#[test]
fn a_mark_that_belongs_below_keeps_its_side() {
    for options in &dialects()[1..] {
        let write = |parsed: mathema::ConvertResult| {
            let (omml, diagnostics) = parsed.to_omml_with_options(options).unwrap();
            check_schema(&omml);
            (omml, format!("{diagnostics:?}"))
        };
        for mark in ['\u{23B5}', '\u{23DD}', '\u{23DF}'] {
            let over = format!(
                r#"<math><mover accent="true"><mi>x</mi><mo stretchy="false">{mark}</mo></mover></math>"#
            );
            let (omml, _) = write(mathema::from_mathml(&over).unwrap());
            assert!(!omml.contains("<m:acc>"), "{omml}");
        }
        let under = "<math><munder accentunder=\"true\"><mi>x</mi><mo stretchy=\"true\">\u{23DD}</mo></munder></math>";
        let (omml, diagnostics) = write(mathema::from_mathml(under).unwrap());
        assert!(!diagnostics.contains("line segment"), "{diagnostics}");
        assert_eq!(
            from_omml(&omml).unwrap().to_latex().unwrap(),
            r"\undergroup{x}"
        );
        let (_, diagnostics) = write(from_latex(r"\underbracket{x}").unwrap());
        assert!(diagnostics.contains("line segment"), "{diagnostics}");
    }
}

/// Word draws a mark below in an accent higher the taller the base is, and
/// takes the dots of `i` and `j` away: only a flat base has one.
#[test]
fn a_mark_below_is_an_accent_only_under_a_flat_base() {
    let flat = [
        "x+y",
        "AB",
        r"1+\cdots+1",
        r"\alpha\in\mathbb{R}",
        r"\textcolor{red}{x}\,y",
        r"\mathbf{A}-\mathrm{d}t",
        r"\text{big gap}",
        r"\log n",
        "{{a}b}",
    ];
    let tall = [
        r"\frac{a}{b}+x",
        "x_1+x_2",
        "x^2",
        "x'",
        r"\hat{x}",
        r"\sqrt{x}",
        "(x)",
        r"\left(x\right)",
        "[x]",
        "|x|",
        "x/y",
        r"A\setminus B",
        r"\vdots",
        r"\ddots",
        r"\text{总和}",
        r"\sum_i x",
        r"\int",
        r"\begin{pmatrix}a\\b\end{pmatrix}",
        r"\overbrace{p+q}^{n}+r",
        r"\underbrace{p+q}_{n}",
        r"\text{É}",
        "i+1",
        r"\mathrm{j}",
        r"\sin x",
        r"\min",
        r"\textcolor{red}{{x^2}}",
    ];
    for options in &dialects()[1..] {
        for (command, mark) in [
            ("underbrace", '\u{23DF}'),
            ("underbracket", '\u{23B5}'),
            ("underlinesegment", '\u{23B5}'),
            ("undergroup", '\u{23DD}'),
        ] {
            let write = |base: &str| {
                let latex = format!(r"\{command}{{{base}}}");
                let parsed = from_latex(&latex).unwrap();
                let (omml, _) = parsed.to_omml_with_options(options).unwrap();
                check_schema(&omml);
                omml
            };
            let accent = format!(r#"<m:accPr><m:chr m:val="{mark}"/>"#);
            let group = format!(
                r#"<m:groupChrPr><m:chr m:val="{mark}"/><m:pos m:val="bot"/><m:vertJc m:val="top"/>"#
            );
            for base in flat {
                let omml = write(base);
                assert!(omml.contains(&accent), "\\{command} {base}: {omml}");
                assert!(!omml.contains(&group), "\\{command} {base}: {omml}");
            }
            for base in tall {
                let omml = write(base);
                assert!(omml.contains(&group), "\\{command} {base}: {omml}");
            }
        }
    }
    // So does a mark that is a fixed script.
    let script = |base: &str| {
        let parsed = from_latex(&format!("\\underset{{\u{23DF}}}{{{base}}}")).unwrap();
        parsed.to_omml_with_options(&dialects()[1]).unwrap().0
    };
    assert!(script("x").contains("<m:acc>"));
    assert!(script(r"\frac{a}{b}").contains("<m:groupChr>"));
}

/// Every form here was drawn by Word and compared with pdfLaTeX.
#[test]
fn signs_and_text_are_as_in_tex() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    let math_text = |text: &str| {
        format!(
            "<m:r><m:rPr><m:nor/></m:rPr><w:rPr><w:rFonts w:ascii=\"Cambria Math\" w:hAnsi=\"Cambria Math\"/></w:rPr><m:t>{text}</m:t></m:r>"
        )
    };
    let upright =
        |text: &str| format!("<m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>{text}</m:t></m:r>");
    let bold =
        |text: &str| format!("<m:r><m:rPr><m:sty m:val=\"b\"/></m:rPr><m:t>{text}</m:t></m:r>");
    for (source, part) in [
        (r"a\bullet b", "<m:r><m:t>•</m:t></m:r>".to_owned()),
        (r"\blacksquare", "<m:r><m:t>■</m:t></m:r>".to_owned()),
        (r"\diamondsuit", "<m:r><m:t>♢</m:t></m:r>".to_owned()),
        (r"\heartsuit", "<m:r><m:t>♡</m:t></m:r>".to_owned()),
        (r"\bigstar", math_text("★")),
        (r"\nabla f", upright("∇")),
        (r"\sharp", upright("♯")),
        (r"\checkmark", upright("✓")),
        (r"\mathbf{\nabla}", bold("∇")),
        (
            r"\boldsymbol{\nabla}",
            "<m:r><m:rPr><m:sty m:val=\"b\"/></m:rPr><w:rPr><w:b/></w:rPr><m:t>∇</m:t></m:r>"
                .to_owned(),
        ),
        (r"\boldsymbol{\Gamma}", bold("Γ")),
        (r"a{+}b", math_text("+")),
        (r"\ce{C-C}", math_text("−")),
        (r"\lvert -x\rvert", math_text("−")),
        (r"\xrightarrow{abcd}", math_text("⎯⎯→")),
        (r"\xleftarrow[abcd]{}", math_text("←⎯⎯")),
        (r"\xRightarrow{abcd}", math_text("⟹")),
        (r"\xrightarrow{f}", "<m:r><m:t>→</m:t></m:r>".to_owned()),
        (
            r"\texttt{ab}",
            "<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/></w:rPr><m:t>ab</m:t>".to_owned(),
        ),
    ] {
        let parsed = from_latex(source).unwrap();
        let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
        assert!(omml.contains(&part), "{source}: {omml}");
        check_schema(&omml);
        // Reading it back and writing it again changes nothing.
        let back = from_omml(&omml).unwrap();
        assert!(back.diagnostics().is_empty(), "{source}: {omml}");
        let (again, _) = back.to_omml_with_options(&word).unwrap();
        assert_eq!(again, omml, "{source}");
    }
    // Scripts have no space around an operator, and no long arrow.
    let (omml, _) = from_latex(r"x^{a{+}b\xrightarrow{abcd}c}")
        .unwrap()
        .to_omml_with_options(&word)
        .unwrap();
    assert!(!omml.contains("m:nor"), "{omml}");
}

/// The read-back of the forms that only Word needs is the source.
#[test]
fn signs_and_text_read_back() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    for source in [
        r"a\bullet b",
        r"\bigstar",
        r"\nabla",
        r"\boldsymbol{\nabla}",
        r"\texttt{ab}",
        r"a\mathord{+}b",
        r"\overset{abcd}{\rightarrow}",
        r"\underset{abcd}{\leftrightarrow}",
        r"\overset{abcd}{\Rightarrow}",
        r"a\mathord{\Longrightarrow}b",
        r"a\mathord{\longmapsto}b",
        r"\mathbf{\nabla}",
        r"\boldsymbol{\sharp}",
        r"\boldsymbol{\bigstar}",
        r"\text{★}",
        r"\textbf{★}",
    ] {
        let parsed = from_latex(source).unwrap();
        let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
        let back = from_omml(&omml).unwrap();
        assert_eq!(
            back.to_latex().unwrap(),
            parsed.to_latex().unwrap(),
            "{omml}"
        );
    }
}

/// Word gives the background of the first run to the whole formula.
#[test]
fn boxes_are_shaded_in_word() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    let write = |source: &str| {
        let (omml, diagnostics) = from_latex(source)
            .unwrap()
            .to_omml_with_options(&word)
            .unwrap();
        check_schema(&omml);
        assert!(
            diagnostics.iter().any(|d| d.message.contains("was shaded")),
            "{source}: {diagnostics:?}"
        );
        omml
    };
    const SHADE: &str = "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFFF00\"/>";
    const EMPTY: &str = "<m:r><m:t>\u{200B}</m:t></m:r>";
    let alone = write(r"\colorbox{yellow}{$x$}");
    assert_eq!(alone.matches(SHADE).count(), 1, "{alone}");
    assert!(
        !alone.contains(EMPTY) && !alone.contains("m:borderBox"),
        "{alone}"
    );
    let first = write(r"\colorbox{yellow}{$-x$}+a");
    assert!(
        first.contains(&format!("{EMPTY}<m:r><m:rPr><m:nor/>")),
        "{first}"
    );
    assert_eq!(
        from_omml(&first).unwrap().to_latex().unwrap(),
        from_latex("{-}x+a").unwrap().to_latex().unwrap()
    );
    // A box that holds nothing shades nothing.
    let (omml, _) = from_latex(r"\colorbox{yellow}{}+a")
        .unwrap()
        .to_omml_with_options(&word)
        .unwrap();
    assert!(!omml.contains('\u{200B}'), "{omml}");
    // The parts of an array between its cells are on the background, too.
    let rows = write(r"\colorbox{yellow}{$\begin{aligned}a&=b&c&=d\end{aligned}$}");
    assert_eq!(rows.matches("<m:r>").count(), rows.matches(SHADE).count());
    let later = write(r"a+\colorbox{yellow}{$x$}");
    assert!(!later.contains(EMPTY), "{later}");
    // The signs of objects are on the background, too.
    let sign = write(r"\colorbox{yellow}{$\sqrt{x}$}");
    assert!(
        sign.contains(&format!("<m:ctrlPr><w:rPr>{SHADE}</w:rPr></m:ctrlPr>")),
        "{sign}"
    );
    let frame = write(r"\fcolorbox{red}{yellow}{$x$}");
    assert!(
        frame.contains("m:borderBox") && frame.contains(SHADE),
        "{frame}"
    );
}

#[test]
fn columns_are_apart_as_in_tex() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    let source = r"\begin{aligned}a&=b&c&=d\\e&=f&g&=h\end{aligned}";
    let parsed = from_latex(source).unwrap();
    let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
    assert_eq!(
        omml.matches("<m:t>\u{2003}</m:t></m:r><m:r><m:t>&amp;</m:t></m:r>")
            .count(),
        2,
        "{omml}"
    );
    assert!(!parsed.to_omml().unwrap().contains('\u{2003}'));
    let back = from_omml(&omml).unwrap().to_latex().unwrap();
    assert!(back.contains("a & = b & c & = d"), "{back}");
    // The source's own space is kept in every dialect.
    let parsed = from_latex(r"\begin{aligned}a&=b\quad&c&=d\end{aligned}").unwrap();
    for options in [&word, &OmmlOptions::default()] {
        let (omml, _) = parsed.to_omml_with_options(options).unwrap();
        let back = from_omml(&omml).unwrap().to_latex().unwrap();
        assert_eq!(back.matches(r"\quad").count(), 1, "{back}");
    }
    // `cases` with one column has no empty second one beside its brace.
    let (omml, _) = from_latex(r"\begin{rcases}a\\b\end{rcases}")
        .unwrap()
        .to_omml_with_options(&word)
        .unwrap();
    assert!(omml.contains("<m:count m:val=\"1\"/>"), "{omml}");
    assert_eq!(omml.matches("<m:e>").count(), 3, "{omml}");
}

/// The space of a long arrow and its length are the same each time it is
/// written, beside a large operator and with labels on both sides, too.
#[test]
fn long_arrows_settle_at_once() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    for source in [
        r"\int \xrightarrow{abcd}",
        r"\int_a^b \xrightarrow{abcd} x",
        r"\sum\xrightarrow{abcd}x",
        r"\xrightarrow{abcd}\sum x",
        r"a\xrightarrow[k]{abcdef}b",
        r"a\xrightarrow[abcdef]{k}b",
        r"\ce{A ->[heating][x] B}",
        r"\int\xrightarrow{abcd}\sum x",
        r"a\textcolor{red}{\xrightarrow{abcd}}b",
        r"a\textcolor{red}{\xrightarrow[k]{abcd}}b",
    ] {
        let write = |parsed: &mathema::ConvertResult| parsed.to_omml_with_options(&word).unwrap().0;
        let first = write(&from_latex(source).unwrap());
        assert!(first.contains('⎯'), "{source}: {first}");
        let back = from_omml(&first).unwrap();
        assert_eq!(write(&back), first, "{source}");
        let latex = back.to_latex().unwrap();
        assert_eq!(
            write(&from_latex(&latex).unwrap()),
            first,
            "{source}: {latex}"
        );
    }
}

/// A mark over an arrow is no label, which would make it longer.
#[test]
fn marks_over_arrows_are_no_labels() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    for source in [
        r"\overline{\rightarrow}",
        r"\underline{\rightarrow}",
        r"\overbrace{\rightarrow}^{n}",
        r"\overset{abcdef}{\underline{\rightarrow}}",
    ] {
        let (omml, _) = from_latex(source)
            .unwrap()
            .to_omml_with_options(&word)
            .unwrap();
        assert!(!omml.contains('⎯'), "{source}: {omml}");
        assert!(
            omml.contains("m:bar") || omml.contains("m:acc"),
            "{source}: {omml}"
        );
    }
}
