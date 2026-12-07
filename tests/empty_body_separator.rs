//! A large operator with no body followed by another atom. The reader takes
//! what follows the operator as its body, `{}` included: TeX sets
//! `\int\relax{}`, `\int{}` and `\int{}{}` alike, and `\sum_{1}\relax a` like
//! `\sum_{1}{}a`, but `{}` would read back as one atom more or one less. The
//! writer therefore ends an empty body with `\relax`, so that every tree is
//! written one way that reads back as itself.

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
    let tree = format!("{:?}", read.expr.to_math_expr().nodes);
    let written = LatexWriter::write_compact(&read.expr, &config).ok()?;
    Some((tree, written))
}

/// Asserts that `latex` is written as `expected` on both routes, and that
/// what is written reads back as itself and is written the same way again.
/// With `keeps_tree`, what is written also reads back as the input's tree.
fn check_written(latex: &str, expected: &str, keeps_tree: bool) {
    let (tree, once) = read_and_write(latex).unwrap();
    assert_eq!(once, expected, "{latex}");
    let (tree_once, twice) = read_and_write(&once).unwrap();
    assert_eq!(twice, once, "{latex}");
    let (tree_twice, _) = read_and_write(&twice).unwrap();
    assert_eq!(tree_twice, tree_once, "{latex} -> {once}");
    if keeps_tree {
        assert_eq!(tree_once, tree, "{latex} -> {once}");
    }

    let converted = convert(latex, Format::LaTeX, Format::LaTeX).unwrap();
    assert_eq!(converted, expected, "convert {latex}");
    assert_eq!(
        convert(&converted, Format::LaTeX, Format::LaTeX).unwrap(),
        converted,
        "convert {latex}"
    );
}

fn assert_written(latex: &str, expected: &str) {
    check_written(latex, expected, false);
}

#[test]
fn an_empty_body_before_an_empty_atom_ends_with_relax() {
    // `\int{}` would be an integral of `{}`: one atom, where these have the
    // operator and the atom.
    for (latex, expected) in [
        (r"\int\relax{}", r"\int\relax{}"),
        (r"\iint\relax{}", r"\iint\relax{}"),
        (r"\oint\relax{}", r"\oint\relax{}"),
        (r"\int\relax{}{}", r"\int\relax{}{}"),
        (r"\int\relax{}a", r"\int\relax{}a"),
        (r"\sum^x\relax{}a", r"\sum^x\relax{}a"),
        (r"a{\int\relax{}}b", r"a{\int\relax{}}b"),
        (r"a{b{\int\relax{}}}", r"a{b{\int\relax{}}}"),
        (r"a{b{\iint\relax{}}}", r"a{b{\iint\relax{}}}"),
        (r"a{b{\oint\relax{}}}c", r"a{b{\oint\relax{}}}c"),
        (
            r"\left(a{b{\int\relax{}}}\right)",
            r"\left( a{b{\int\relax{}}} \right)",
        ),
        (r"\color{red}\int\relax{}", r"\textcolor{red}{\int\relax{}}"),
        (
            r"a{\color{red}b{\int\relax{}}}",
            r"a\textcolor{red}{b{\int\relax{}}}",
        ),
    ] {
        check_written(latex, expected, true);
    }
    // An empty colour is dropped; what it held is written as before.
    assert_written(r"\color{}\int\relax{}", r"\int\relax{}");
}

#[test]
fn an_operator_whose_body_is_an_empty_atom_keeps_it() {
    for (latex, expected) in [
        (r"\int{}", r"\int{}"),
        (r"\int{}{}", r"\int{}{}"),
        (r"{\int{}}", r"{\int{}}"),
        (r"a{b{\int{}}}", r"ab{\int{}}"),
        (r"a{b{\int{}{}}}", r"a{b{\int{}{}}}"),
        (r"\color{red}\int{}", r"\textcolor{red}{\int{}}"),
        (r"\sum^x{}a", r"\sum^x{}a"),
    ] {
        assert_written(latex, expected);
    }
}

#[test]
fn nearby_shapes_are_stable() {
    // A script on the empty atom makes the operator's body (`\sum{}_1` is
    // set alike), and a function name takes no body.
    for (latex, expected) in [
        (r"\sum\relax{}_1", r"\sum {{}_{1}}"),
        (r"a{b{\sum\relax{}_1}}", r"a{b\sum {{}_{1}}}"),
        (r"\lim\relax{}", r"\lim{}"),
        (r"\lim{}", r"\lim{}"),
        (r"a{b{\lim\relax{}}}", r"a{b{\lim{}}}"),
    ] {
        assert_written(latex, expected);
    }
}

#[test]
fn an_empty_body_before_an_ordinary_atom_ends_with_relax() {
    for (latex, expected) in [
        (r"\sum_1\relax a", r"\sum_{1}\relax a"),
        (r"\sum^x\relax a", r"\sum^x\relax a"),
        (r"\int_0\relax 2", r"\int_{0}\relax2"),
        (r"\sum_1\relax{a2}", r"\sum_{1}\relax a2"),
        (r"a{b{\sum_1\relax a}}", r"a{b{\sum_{1}\relax a}}"),
    ] {
        check_written(latex, expected, true);
    }
    // Without scripts, MathML would give the operator the atom as its body:
    // the empty atom `{}` keeps them apart, as TeX sets them alike.
    for (latex, expected) in [
        (r"\int\relax 2", r"\int{}2"),
        (r"\sum\relax a", r"\sum{}a"),
        (r"\sum\relax{a2}", r"\sum{}a2"),
    ] {
        assert_written(latex, expected);
        assert_eq!(via_mathml(expected), expected, "{latex}");
    }
}

/// LaTeX through MathML and back.
fn via_mathml(latex: &str) -> String {
    let mathml = convert(latex, Format::LaTeX, Format::MathML).unwrap();
    convert(&mathml, Format::MathML, Format::LaTeX).unwrap()
}

#[test]
fn one_trip_through_mathml_settles() {
    // MathML has an operator and the atom after it as siblings, which its
    // reader reads as an operator with no body and the atom. That is written
    // with `\relax`, which reads back as the same two atoms; `{}` would become
    // the body and gain an `<mrow/>` on the next trip.
    for (latex, once) in [
        (r"\sum_1a", r"\sum_{1}\relax a"),
        (r"\sum^xa", r"\sum^x\relax a"),
        (r"\int'a", r"\int\nolimits^{\prime}\relax a"),
        (r"\sum_{10}^{20}k", r"\sum_{10}^{20}\relax k"),
    ] {
        assert_eq!(via_mathml(latex), once, "{latex}");
        assert_eq!(via_mathml(once), once, "{latex}");
        assert_eq!(
            convert(once, Format::LaTeX, Format::MathML).unwrap(),
            convert(latex, Format::LaTeX, Format::MathML).unwrap(),
            "{latex} -> {once}"
        );
    }
    let mathml = "<math><munder><mo>∑</mo><mn>1</mn></munder><mi>a</mi></math>";
    let latex = convert(mathml, Format::MathML, Format::LaTeX).unwrap();
    assert_eq!(latex, r"\sum_{1}\relax a");
    let again = convert(&latex, Format::LaTeX, Format::MathML).unwrap();
    assert_eq!(
        again,
        convert(mathml, Format::MathML, Format::MathML).unwrap()
    );
    assert_eq!(
        convert(&again, Format::MathML, Format::LaTeX).unwrap(),
        latex
    );
}

#[test]
fn an_operator_with_empty_atoms_keeps_its_class_through_mathml() {
    // `\mathord{\sum^x\relax{}}` is an ORD row in MathML: as a plain row it
    // would be the operator embellished by the empty atom, and read back
    // without the class.
    for (latex, once) in [
        (r"{\sum'{}}", r"\mathord{\sum^{\prime}\relax{}}"),
        (r"{\int^x{}}", r"\mathord{\int\nolimits^x\relax{}}"),
        (r"a\mathord{\sum^x\relax{}}b", r"a\mathord{\sum^x\relax{}}b"),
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
fn empty_scripts_before_an_empty_atom_settle_through_mathml() {
    // LaTeX drops the empty script MathML keeps (`<mover>` of an empty
    // row): the operator is written as one without scripts, whose `{}`
    // MathML reads as its body.
    for latex in [r"\sum^{}{}", r"\sum_{}{}", r"a{\coprod_{}{}}"] {
        let once = via_mathml(latex);
        assert_eq!(via_mathml(&once), once, "{latex}");
    }
}

#[test]
fn the_pdflatex_profile_writes_the_same_separator() {
    let config = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    for (latex, expected) in [
        (r"\int\relax{}", r"\int\relax{}"),
        (r"a{b{\int\relax{}}}", r"a{b{\int\relax{}}}"),
        (r"\sum_1\relax a", r"\sum_{1}\relax a"),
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
fn mathml_adds_no_empty_atom() {
    // The empty atom after the operator stays one atom: no second `{}`.
    for latex in [
        r"\int{}",
        r"\int\relax{}",
        r"\int\relax{}a",
        r"\sum^x{}a",
        r"\sum^x\relax{}a",
        r"\sum_{1}{}{}a",
    ] {
        let once = via_mathml(latex);
        assert_eq!(via_mathml(&once), once, "{latex}");
        assert_eq!(once.matches("{}").count(), latex.matches("{}").count());
        assert_eq!(
            convert(&once, Format::LaTeX, Format::MathML).unwrap(),
            convert(latex, Format::LaTeX, Format::MathML).unwrap(),
            "{latex} -> {once}"
        );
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
/// unstably, which this separator does not cause.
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

/// Inputs whose first write is not their second, on either route.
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
        if twice.as_deref() != Some(once.as_str())
            || converted_twice.is_some_and(|again| again != converted)
        {
            failures.push(format!("{input:?} -> {once:?} -> {twice:?}"));
        }
    }
    failures
}

/// `MATHEMA_SEPARATOR_CASES` runs more inputs (and `MATHEMA_SEPARATOR_SEED`
/// another seed).
#[test]
fn generated_operator_separators_are_stable() {
    let env = |name: &str, default: u64| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    };
    let cases = env("MATHEMA_SEPARATOR_CASES", 5_000) as usize;
    let seed = env("MATHEMA_SEPARATOR_SEED", 0x9E37_79B9_7F4A_7C15);
    let failures = unstable(seed, cases);
    assert!(
        failures.is_empty(),
        "{} of {cases} unstable:\n{}",
        failures.len(),
        failures[..failures.len().min(40)].join("\n")
    );
}
