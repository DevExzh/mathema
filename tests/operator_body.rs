//! A large operator without a body before another atom. The LaTeX reader
//! takes the atom after an operator as its body (`\sum_{1}a`), and TeX sets
//! the two alike whether it is the body or not (`\sum_{1}\relax a` is as
//! wide). MathML keeps the body as the next sibling. Normalization gives
//! such an operator the next node as its body, and the writer writes the
//! pair as the reader reads it, so the trees of all routes agree and no
//! separator is written: MathJax knows no `\relax`.

use mathema::ast::normalize::normalize_compact_expr;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use mathema::{Config, Format, LatexProfile, convert, convert_with};

/// The tree of `latex` and its LaTeX, through the raw reader and writer.
fn read_and_write(latex: &str) -> Option<(String, String)> {
    let config = Config::default();
    let mut read = LatexReader::parse_compact(latex, &config).ok()?;
    normalize_compact_expr(&mut read.expr).ok()?;
    let tree = format!("{:?}", read.expr.to_math_expr().unwrap().nodes);
    let written = LatexWriter::write_compact(&read.expr, &config).ok()?;
    Some((tree, written))
}

/// Asserts that `latex` is written as `expected` on both routes, that this
/// reads back as the input's tree and is written the same way again.
fn assert_written(latex: &str, expected: &str) {
    let (tree, once) = read_and_write(latex).unwrap();
    assert_eq!(once, expected, "{latex}");
    assert!(!once.contains(r"\relax"), "{latex} -> {once}");
    let (tree_once, twice) = read_and_write(&once).unwrap();
    assert_eq!(twice, once, "{latex}");
    assert_eq!(tree_once, tree, "{latex} -> {once}");

    let converted = convert(latex, Format::LaTeX, Format::LaTeX).unwrap();
    assert_eq!(converted, expected, "convert {latex}");
    assert_eq!(
        convert(&converted, Format::LaTeX, Format::LaTeX).unwrap(),
        converted,
        "convert {latex}"
    );
}

/// LaTeX through MathML and back.
fn via_mathml(latex: &str) -> String {
    let mathml = convert(latex, Format::LaTeX, Format::MathML).unwrap();
    convert(&mathml, Format::MathML, Format::LaTeX).unwrap()
}

#[test]
fn an_operator_without_a_body_takes_the_next_atom() {
    for (latex, expected) in [
        (r"\int\relax{}", r"\int{}"),
        (r"\iint\relax{}", r"\iint{}"),
        (r"\int\relax{}{}", r"\int{}{}"),
        (r"\int\relax{}a", r"\int{}a"),
        (r"\sum^x\relax{}a", r"\sum^x{}a"),
        (r"\sum_1\relax a", r"\sum_{1} a"),
        (r"\sum^x\relax a", r"\sum^x a"),
        (r"\sum\relax a", r"\sum a"),
        (r"\int\relax 2", r"\int {2}"),
        (r"\int\relax(x", r"\int (x"),
        (r"\sum_1\relax{a2}", r"\sum_{1} a2"),
        (r"\sum_1\relax\sum_2\relax x", r"\sum_{1} \sum_{2} x"),
        (r"\sum\relax{}_1", r"\sum {{}_{1}}"),
        (r"\color{red}\int\relax{}", r"\textcolor{red}{\int{}}"),
    ] {
        assert_written(latex, expected);
        // As the operator with that body is read.
        assert_eq!(
            read_and_write(latex).unwrap().0,
            read_and_write(expected).unwrap().0,
            "{latex}"
        );
    }
}

#[test]
fn what_cannot_be_a_body_ends_it() {
    for (latex, expected) in [
        (r"\sum_1\relax\\ x", r"\sum_{1}\\ x"),
        (r"\sum_i\relax\displaystyle x", r"\sum_i\displaystyle x"),
        (r"\left(\sum_1\relax\right)", r"\left( \sum_{1} \right)"),
        (
            r"\left\langle\int\middle| x\right\rangle",
            r"\left\langle \int \middle| x \right\rangle",
        ),
        (
            r"\begin{matrix}\sum_1\relax&x\end{matrix}",
            r"\begin{matrix} \sum_{1} & x \end{matrix}",
        ),
    ] {
        assert_written(latex, expected);
    }
}

#[test]
fn an_empty_closing_atom_ends_a_body_before_a_closing_delimiter() {
    // A literal closing delimiter of a fence, and the escaped brace of an
    // undefined command, would be read as the body. An empty closing atom
    // spaces as the delimiter does after the operator.
    for latex in [r"\left(\sum\right\~", r"\foo{\sum_a}"] {
        let once = convert(latex, Format::LaTeX, Format::LaTeX).unwrap();
        assert!(once.contains(r" \mathclose{}"), "{latex} -> {once}");
        assert!(!once.contains(r"\relax"), "{latex} -> {once}");
        assert_eq!(
            convert(&once, Format::LaTeX, Format::LaTeX).unwrap(),
            once,
            "{latex}"
        );
    }
}

#[test]
fn a_group_of_an_operator_and_its_body_stays_an_atom() {
    // `{\int\relax{}}` is the ordinary atom `{\int{}}` is.
    for (latex, expected) in [
        (r"a{b{\int\relax{}}}", r"ab{\int{}}"),
        (r"a{b{\int\relax a}}", r"ab{\int a}"),
        (r"a{\int\relax{}}b", r"a{\int{}}b"),
        (r"a{\sum^x\relax{}}b", r"a{\sum^x{}}b"),
        (
            r"\left(a{b{\int\relax{}}}\right)",
            r"\left( ab{\int{}} \right)",
        ),
    ] {
        assert_written(latex, expected);
        let braced = latex.replace(r"\relax", "");
        assert_eq!(
            read_and_write(latex).unwrap().0,
            read_and_write(&braced).unwrap().0,
            "{latex}"
        );
    }
    // A group alone opens, as one of the operator alone does.
    assert_written(r"{\int\relax a}", r"\int a");
}

#[test]
fn mathml_gives_an_operator_its_body() {
    for (mathml, latex) in [
        (
            "<math><munderover><mo>∑</mo><mn>10</mn><mn>20</mn></munderover><mi>k</mi></math>",
            r"\sum_{10}^{20} k",
        ),
        (
            "<math><munder><mo>∑</mo><mn>1</mn></munder><mi>a</mi></math>",
            r"\sum_{1} a",
        ),
        (
            "<math><mi>C</mi><munderover><mo>∑</mo><mi>i</mi><mi>l</mi></munderover><msub><mi>ξ</mi><mi>i</mi></msub></math>",
            r"C\sum_i^l {\xi_i}",
        ),
        (
            "<math><mo>(</mo><munder><mo>∑</mo><mn>1</mn></munder><mo>)</mo></math>",
            r"(\sum_{1} )",
        ),
    ] {
        let once = convert(mathml, Format::MathML, Format::LaTeX).unwrap();
        assert_eq!(once, latex, "{mathml}");
        let again = convert(&once, Format::LaTeX, Format::MathML).unwrap();
        assert_eq!(
            again,
            convert(mathml, Format::MathML, Format::MathML).unwrap(),
            "{mathml}"
        );
        assert_eq!(
            convert(&again, Format::MathML, Format::LaTeX).unwrap(),
            once
        );
    }
}

#[test]
fn one_trip_through_mathml_settles() {
    for (latex, once) in [
        (r"\sum_1a", r"\sum_{1} a"),
        (r"\sum^xa", r"\sum^x a"),
        (r"\int'a", r"\int\nolimits^{\prime} a"),
        (r"\sum_{10}^{20}k", r"\sum_{10}^{20} k"),
        (r"\int\relax{}", r"\int{}"),
        (r"\sum^x\relax{}a", r"\sum^x{}a"),
        (r"\sum_{1}{}{}a", r"\sum_{1}{}{}a"),
    ] {
        assert_eq!(via_mathml(latex), once, "{latex}");
        assert_eq!(via_mathml(once), once, "{latex}");
        assert_eq!(
            convert(once, Format::LaTeX, Format::MathML).unwrap(),
            convert(latex, Format::LaTeX, Format::MathML).unwrap(),
            "{latex} -> {once}"
        );
    }
    // LaTeX drops the empty script MathML keeps (`<mover>` of an empty row).
    for latex in [r"\sum^{}{}", r"\sum_{}{}", r"a{\coprod_{}}b"] {
        let once = via_mathml(latex);
        assert_eq!(via_mathml(&once), once, "{latex}");
    }
}

#[test]
fn a_group_of_an_operator_and_empty_atoms_is_an_ord_row() {
    // As a plain row MathML would take it for the operator embellished by
    // the empty atom.
    for (latex, once) in [
        (r"{\sum'{}}", r"{\sum^{\prime}{}}"),
        (r"a{\sum^x\relax{}}b", r"a{\sum^x{}}b"),
        (r"a\mathord{\sum^x\relax{}}b", r"a{\sum^x{}}b"),
    ] {
        let mathml = convert(latex, Format::LaTeX, Format::MathML).unwrap();
        assert!(
            mathml.contains(r#"<mrow data-mjx-texclass="ORD"><m"#),
            "{mathml}"
        );
        assert_eq!(via_mathml(latex), once, "{latex}");
        assert_eq!(via_mathml(once), once, "{latex}");
        assert_eq!(
            convert(once, Format::LaTeX, Format::MathML).unwrap(),
            mathml,
            "{latex}"
        );
    }
}

#[test]
fn a_list_holding_an_ord_row_is_one() {
    // The reader would open a plain row of ordinary atoms, the ORD row one
    // of them, and lose the outer atom on the next trip.
    let mathml = concat!(
        r#"<math display="block"><mrow data-mjx-texclass="ORD">"#,
        r#"<mrow data-mjx-texclass="ORD"><msub><mo movablelimits="false">∑</mo>"#,
        r#"<mi>k</mi></msub><mo>⁡</mo></mrow><mn>1</mn></mrow>"#,
        r#"<mspace width="0.167em"/></math>"#,
    );
    let latex = convert(mathml, Format::MathML, Format::LaTeX).unwrap();
    let once = convert(&latex, Format::LaTeX, Format::MathML).unwrap();
    assert!(
        once.contains(r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mrow data-mjx-texclass="ORD"><mrow data-mjx-texclass="ORD">"#),
        "{once}"
    );
    let latex_again = convert(&once, Format::MathML, Format::LaTeX).unwrap();
    assert_eq!(latex_again, latex);
    assert_eq!(
        convert(&latex_again, Format::LaTeX, Format::MathML).unwrap(),
        once
    );
}

#[test]
fn the_pdflatex_profile_writes_the_same_bodies() {
    let config = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    for (latex, expected) in [
        (r"\int\relax{}", r"\int{}"),
        (r"a{b{\int\relax{}}}", r"ab{\int{}}"),
        (r"\sum_1\relax a", r"\sum_{1} a"),
    ] {
        let once = convert_with(latex, Format::LaTeX, Format::LaTeX, &config).unwrap();
        assert_eq!(once, expected, "{latex}");
        assert_eq!(
            convert_with(&once, Format::LaTeX, Format::LaTeX, &config).unwrap(),
            once
        );
    }
}

#[test]
fn a_long_run_of_operators_stays_readable() {
    // Operators nested as bodies past the limit start a new run after an
    // empty atom.
    for latex in [r"\sum_1\relax".repeat(80) + "x", r"\sum".repeat(80) + "x"] {
        for route in [Format::LaTeX, Format::MathML] {
            let source = convert(&latex, Format::LaTeX, route).unwrap();
            let once = convert(&source, route, Format::LaTeX).unwrap();
            assert!(!once.contains(r"\relax"), "{once}");
            assert_eq!(
                convert(&once, Format::LaTeX, Format::LaTeX).unwrap(),
                once,
                "{route:?}"
            );
        }
    }
}

/// A fixed-seed xorshift generator, so that a failure reproduces.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Empty scripts (`{\int_{}}`) and empty colours (`{}\color{}\color{}^x\sum`)
/// are left out: an operator they leave alone in a group is written
/// unstably, which its body does not cause.
const ATOMS: &[&str] = &[
    r"\int",
    r"\iint",
    r"\oint",
    r"\sum",
    r"\prod",
    r"\lim",
    r"\relax",
    r"\relax",
    "{}",
    "{}",
    "a",
    "b",
    "+",
    "(",
    ")",
    "_1",
    "^x",
    "^{a}",
    r"\color{red}",
    r"\nolimits",
    r"\limits",
    r"\mathord{}",
    r"\,",
    " ",
];

/// A random list of operators, `\relax`, empty and nested groups, colour
/// switches, scripts and ordinary atoms.
fn generate(rng: &mut Rng, out: &mut String, depth: usize) {
    for _ in 0..1 + rng.below(6) {
        match rng.below(8) {
            0 if depth < 3 => {
                out.push('{');
                generate(rng, out, depth + 1);
                out.push('}');
            },
            1 if depth < 3 => {
                out.push_str(r"\textcolor{blue}{");
                generate(rng, out, depth + 1);
                out.push('}');
            },
            _ => out.push_str(ATOMS[rng.below(ATOMS.len())]),
        }
    }
}

/// Inputs written with `\relax`, or whose first write is not their second,
/// on either route.
fn unstable(seed: u64, cases: usize) -> Vec<String> {
    let mut rng = Rng(seed);
    let mut failures = Vec::new();
    let mut input = String::new();
    for _ in 0..cases {
        input.clear();
        generate(&mut rng, &mut input, 0);
        let Some((_, once)) = read_and_write(&input) else {
            continue;
        };
        let twice = read_and_write(&once).map(|(_, written)| written);
        let converted = convert(&input, Format::LaTeX, Format::LaTeX).ok();
        let converted_twice = converted
            .as_deref()
            .map(|latex| convert(latex, Format::LaTeX, Format::LaTeX).ok());
        if once.contains(r"\relax")
            || twice.as_deref() != Some(once.as_str())
            || converted_twice.is_some_and(|again| again != converted)
        {
            failures.push(format!("{input:?} -> {once:?} -> {twice:?}"));
        }
    }
    failures
}

/// `MATHEMA_OPERATOR_BODY_CASES` runs more inputs (and `MATHEMA_OPERATOR_BODY_SEED`
/// another seed).
#[test]
fn generated_operator_bodies_are_stable() {
    let env = |name: &str, default: u64| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    };
    let cases = env("MATHEMA_OPERATOR_BODY_CASES", 5_000) as usize;
    let seed = env("MATHEMA_OPERATOR_BODY_SEED", 0x9E37_79B9_7F4A_7C15);
    let failures = unstable(seed, cases);
    assert!(
        failures.is_empty(),
        "{} of {cases} unstable:\n{}",
        failures.len(),
        failures[..failures.len().min(40)].join("\n")
    );
}

/// MathML has no group around a body: shapes it reads as a body the LaTeX
/// writer writes as the reader reads them, so one trip settles. Bare
/// operators nest their bodies bare (`\int \int x`), an operator ends a body
/// alone in a group (`{}_{(}\int {\sum_{}}`, with its empty limit), the bodies of an ordinary row are
/// an atom of the operator (`{\prod a}`), tokens after a body join it as
/// MathML joins them (`\sum 11`), and a binary atom is a body as written.
#[test]
fn mathml_bodies_settle_in_one_trip() {
    for (mathml, latex) in [
        (
            "<math><mo>∫</mo><mo>∫</mo><mi>x</mi></math>",
            r"\int \int x",
        ),
        (
            "<math><mo>∏</mo><mo>∑</mo><mi>x</mi></math>",
            r"\prod \sum x",
        ),
        (
            "<math><mo>∫</mo><mo>∑</mo><msup><mrow/><mi>a</mi></msup></math>",
            r"\int \sum {{}^{a}}",
        ),
        (
            "<math><mmultiscripts><mo>∫</mo><mprescripts/><mo>(</mo><none/></mmultiscripts>\
             <munder><mo>∑</mo><mrow/></munder></math>",
            r"{}_{(}\int {\sum_{}}",
        ),
        (
            r#"<math><mrow data-mjx-texclass="ORD"><mo>∏</mo><mi>a</mi></mrow><mo>)</mo></math>"#,
            r"{\prod a})",
        ),
        (
            "<math><mrow><munder><mo>∏</mo><mrow/></munder><mi>a</mi></mrow><mo>)</mo></math>",
            r"{\prod_{} a})",
        ),
        (
            "<math><msup><mo>∑</mo><mn>1</mn></msup><mrow><mn>1</mn></mrow><mn>1</mn></math>",
            r"\sum\nolimits^{1} {11}",
        ),
        (
            r#"<math><mover><mo>⋃</mo><mi>i</mi></mover><mrow data-mjx-texclass="BIN"><mo>=</mo></mrow></math>"#,
            r"\bigcup^i \mathbin{=}",
        ),
        (
            "<math><mo>∏</mo><msup><mo>∫</mo><mn>1</mn></msup><mtext>a</mtext><mo>∬</mo></math>",
            r"\prod \int\nolimits^{1} {\text{a}}\iint",
        ),
    ] {
        let once = convert(mathml, Format::MathML, Format::LaTeX).unwrap();
        assert_eq!(once, latex, "{mathml}");
        assert!(!once.contains(r"\relax"), "{mathml}");
        assert_eq!(via_mathml(&once), once, "{mathml}");
        assert_eq!(
            convert(&once, Format::LaTeX, Format::LaTeX).unwrap(),
            once,
            "{mathml}"
        );
        let again = convert(&once, Format::LaTeX, Format::MathML).unwrap();
        assert_eq!(
            convert(&again, Format::MathML, Format::MathML).unwrap(),
            again,
            "{mathml}"
        );
    }
}

/// Digits or text after a body join it, as they join in a list and as
/// MathML, which has no group around the body, reads them; TeX sets both
/// alike.
#[test]
fn tokens_after_a_body_join_it() {
    for (latex, expected) in [
        (r"\sum {1}1", r"\sum {11}"),
        (r"\sum {\text{a}}\text{b}", r"\sum {\text{ab}}"),
        (r"\int\int x", r"\int \int x"),
    ] {
        assert_written(latex, expected);
    }
}

/// Leading scripts on an atom of another class after an operator without a
/// body: the scripts on nothing are the body and the atom follows it bare,
/// as `\sum{}_2=x` is read, so it keeps its class (TeX would make
/// `{{}_{2}=}` an ordinary atom, 2.8pt narrower).
#[test]
fn leading_scripts_on_a_sign_leave_it_outside_the_body() {
    for (sign, written, mathml) in [
        ("=", "= ", "<mo>=</mo>"),
        ("+", "+ ", "<mo>+</mo>"),
        (r"\leq ", r"\leq ", "<mo>≤</mo>"),
        (",", ",", "<mo>,</mo>"),
        ("(", "(", "<mo>(</mo>"),
        (r"\mathrel{y}", r"\mathrel{y} ", ""),
    ] {
        let expected = format!(r"\sum_{{1}} {{{{}}_{{2}}}}{written}x");
        assert_written(&format!(r"\sum_1\relax{{}}_2{sign}x"), &expected);
        assert_written(&format!(r"\sum_1{{}}_2{sign}x"), &expected);
        if !mathml.is_empty() {
            let source = format!(
                "<math><munder><mo>∑</mo><mn>1</mn></munder><mmultiscripts>{mathml}\
                 <mprescripts/><mn>2</mn><none/></mmultiscripts><mi>x</mi></math>"
            );
            let once = convert(&source, Format::MathML, Format::LaTeX).unwrap();
            assert_eq!(once.replace(r"\limits", ""), expected, "{source}");
            let bare = source.replace("<munder><mo>∑</mo><mn>1</mn></munder>", "<mo>∑</mo>");
            assert_eq!(
                convert(&bare, Format::MathML, Format::LaTeX).unwrap(),
                format!(r"\sum {{{{}}_{{2}}}}{written}x"),
                "{bare}"
            );
        }
    }
}

#[test]
fn dotted_integral_limits_keep_their_placement() {
    for (latex, expected) in [
        (r"\idotsint\limits_a^b x", r"\idotsint\limits_a^bx"),
        (r"\idotsint\nolimits_a^b x", r"\idotsint_a^bx"),
        (r"\idotsint_{}", r"\idotsint_{}"),
        (r"\idotsint\limits^{}", r"\idotsint\limits^{}"),
    ] {
        assert_written(latex, expected);
        assert_eq!(via_mathml(latex), expected);
    }
    let pdf = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    for prefix in ["", r"\scriptstyle "] {
        let latex = format!(r"{prefix}\idotsint\displaylimits_a");
        let mathml = convert(&latex, Format::LaTeX, Format::MathML).unwrap();
        assert!(
            mathml.contains("data-mathema-limits=\"movable\""),
            "{mathml}"
        );
        let back = convert_with(&mathml, Format::MathML, Format::LaTeX, &pdf).unwrap();
        assert!(back.contains(r"\idotsint\displaylimits_a"), "{back}");
    }
}

/// `\idotsint` after an operator is its body and an operator in TeX; a
/// group makes it an ordinary atom (1.4pt narrower before `+`), and the two
/// spellings stay apart.
#[test]
fn an_idotsint_body_is_written_bare() {
    for (source, expected) in [
        (r"\int\relax\idotsint+", r"\int \idotsint+"),
        (r"\int\idotsint x", r"\int \idotsint x"),
        // A group makes it an ordinary atom, and the tree keeps that.
        (r"\int {\idotsint}+", r"\int {\idotsint}+"),
        (r"\iint\relax\idotsint x", r"\iint \idotsint x"),
    ] {
        assert_written(source, expected);
    }
    let source = "<math><mo>∫</mo><mo>∫</mo><mo>⋯</mo><mo>∫</mo><mo>+</mo></math>";
    let once = convert(source, Format::MathML, Format::LaTeX).unwrap();
    assert_eq!(once, r"\int \idotsint+");
    assert_written(&once, &once);
    for latex in [r"\int \idotsint+", r"\int {\idotsint}+"] {
        let mathml = convert(latex, Format::LaTeX, Format::MathML).unwrap();
        assert_eq!(
            convert(&mathml, Format::MathML, Format::LaTeX).unwrap(),
            latex,
            "{mathml}"
        );
    }
}

/// A group that is one operator with its body only once bodies are attached
/// or what follows the body is joined to it is still a group, an ordinary
/// atom in TeX: without it the operator would space as one (1.67pt wider).
#[test]
fn a_group_that_becomes_an_operator_with_its_body_keeps_its_braces() {
    for (source, expected) in [
        (r"x{\oint\text{a}\text{}}y", r"x{\oint {\text{a}}}y"),
        (
            r"\left(x{\oint\nolimits\text{a}\text{}}\right)",
            r"\left( x{\oint\nolimits {\text{a}}} \right)",
        ),
        (r"\iint{\oint\relax\prod\,}x", r"\iint {\oint \prod \,}x"),
        (r"x{\oint {1}1}y", r"x{\oint {11}}y"),
        (r"\iint{\oint\relax a}x", r"\iint {\oint a}x"),
    ] {
        assert_written(source, expected);
        // MathML keeps no `\nolimits` on an operator without scripts.
        let mathml = convert(expected, Format::LaTeX, Format::MathML).unwrap();
        assert_eq!(
            convert(&mathml, Format::MathML, Format::LaTeX).unwrap(),
            expected.replace(r"\nolimits", ""),
            "{mathml}"
        );
    }
}

/// A group that ends with an operator without a body is boxed in OMML: its
/// children written in line would give the operator the next node as its
/// body on reading, and the first write would not be read back as written.
#[test]
fn omml_boxes_a_group_ending_with_an_operator_without_body() {
    for latex in [r"{\lim\iint}\prod", r"a{b\iint}c"] {
        let once = convert(latex, Format::LaTeX, Format::Omml).unwrap();
        assert!(once.contains("<m:box>"), "{latex}: {once}");
        assert_eq!(
            convert(&once, Format::Omml, Format::Omml).unwrap(),
            once,
            "{latex}"
        );
    }
}
