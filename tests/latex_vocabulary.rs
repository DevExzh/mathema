//! Issue #30: which commands of KaTeX and MathJax Mathema does not define is a
//! decision, not something a user finds out. A command or environment of
//! theirs that is neither defined nor listed, with a reason, in
//! `fixtures/vocabulary/unsupported.txt` fails here, and so does a listed one
//! that has been defined since.

use mathema::{Config, from_latex_with};
use std::collections::BTreeSet;

const KATEX: &str = include_str!("fixtures/vocabulary/katex-0.16.47.txt");
const MATHJAX: &str = include_str!("fixtures/vocabulary/mathjax-4.1.3.txt");
const ENVIRONMENTS: &str = include_str!("fixtures/vocabulary/environments.txt");
const UNSUPPORTED: &str = include_str!("fixtures/vocabulary/unsupported.txt");

/// Commands with arguments of their own form.
const EXAMPLES: &[&str] = &[
    r"a \abovewithdelims() 1pt b",
    r"a \atopwithdelims() b",
    r"a \overwithdelims() b",
    r"\begin{matrix}a\end{matrix}",
    r"\begingroup a\endgroup",
    r"\left(a\right)",
    r"\buildrel a\over b",
    r"\root 3\of x",
    r"\genfrac(){0pt}{}{a}{b}",
    r"\def\x{a}\x",
    r"\gdef\x{a}\x",
    r"\edef\x{a}\x",
    r"\xdef\x{a}\x",
    r"\global\def\x{a}\x",
    r"\long\def\x{a}\x",
    r"\let\x\alpha \x",
    r"\futurelet\x\relax a",
    r"\newcommand{\x}{a}\x",
    r"\newcommand{\x}{a}\renewcommand{\x}{b}\x",
    r"\providecommand{\x}{a}\x",
];

/// The command names in an input.
fn names(latex: &str) -> impl Iterator<Item = &str> {
    latex.split('\\').skip(1).map(|word| {
        let end = word.find(|c: char| !c.is_ascii_alphabetic());
        &word[..end.unwrap_or(word.len())]
    })
}

fn lines(text: &'static str) -> impl Iterator<Item = &'static str> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// Whether an input is read with every command in it known; `None` when its
/// arguments are wrong for the command, which says nothing.
fn is_known(latex: &str) -> Option<bool> {
    let unknown = [
        "undefined control",
        "misplaced control",
        "unknown LaTeX env",
    ];
    let is_unknown = |message: &str| unknown.iter().any(|text| message.contains(text));
    match from_latex_with(latex, &Config::default()) {
        Ok(result) => Some(!result.diagnostics().iter().any(|d| is_unknown(&d.message))),
        Err(error) => is_unknown(&error.to_string()).then_some(false),
    }
}

#[test]
fn the_vocabulary_of_katex_and_mathjax_is_known_or_listed() {
    let listed: BTreeSet<&str> = lines(UNSUPPORTED)
        .map(|line| {
            let (name, reason) = line.split_once(": ").expect("`name: reason`");
            assert!(!reason.trim().is_empty(), "{line}");
            name
        })
        .collect();
    let commands: BTreeSet<&str> = lines(KATEX).chain(lines(MATHJAX)).collect();
    assert!(commands.len() > 1000, "{}", commands.len());
    let mut shown = BTreeSet::new();
    for example in EXAMPLES {
        if is_known(example) == Some(true) {
            shown.extend(names(example));
        }
    }
    let mut unknown = BTreeSet::new();
    for command in commands {
        let forms = ["", "{a}", "{a}{b}", "{a}{b}{c}", "[a]{b}", " 1pt{a}"];
        let found: Vec<bool> = forms
            .iter()
            .filter_map(|arguments| is_known(&format!(r"\{command}{arguments}")))
            .collect();
        // One that no form can be read of is not shown to be known either.
        if !shown.contains(command) && (found.is_empty() || found.contains(&false)) {
            unknown.insert(command.to_owned());
        }
    }
    for environment in lines(ENVIRONMENTS) {
        let forms = ["", "{1}", "{l}"];
        if !forms.iter().any(|arguments| {
            is_known(&format!(
                r"\begin{{{environment}}}{arguments} a\end{{{environment}}}"
            )) == Some(true)
        }) {
            unknown.insert(format!("{{{environment}}}"));
        }
    }
    let unknown: BTreeSet<&str> = unknown.iter().map(String::as_str).collect();
    let missing: Vec<_> = unknown.difference(&listed).collect();
    let defined: Vec<_> = listed.difference(&unknown).collect();
    assert!(
        missing.is_empty(),
        "neither defined nor listed: {missing:?}"
    );
    assert!(defined.is_empty(), "listed but defined: {defined:?}");
}
