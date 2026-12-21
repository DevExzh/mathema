//! Issues #29 and #30: the OMML written for Word has TeX's space between every
//! two kinds of atom.
//!
//! Word chooses the space itself, from the objects and the characters of an
//! equation. [`gaps`] is what Word 2024 was measured to do (from the glyph
//! positions of a PDF it exported), so a change that writes an operator in a
//! form which Word sets close to its neighbours fails here and needs no Word.

use mathema::from_latex;
use quick_xml::events::Event;

#[path = "support/omml_schema.rs"]
mod omml_schema;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
}
use Class::{Bin, Close, Op, Open, Ord, Punct, Rel};

/// Forms of atoms, with their class and the number of characters that Word
/// shows of them.
const ATOMS: &[(&str, Class, usize)] = &[
    ("a", Ord, 1),
    (r"\delta", Ord, 1),
    (r"\mathrm{b}", Ord, 1),
    (r"\hat{z}", Ord, 1),
    (r"\sin", Op, 3),
    (r"\operatorname{foo}", Op, 3),
    (r"\sum", Op, 1),
    (r"\smallint", Op, 1),
    (r"\mathop{+}", Op, 1),
    (r"\mathop{:}", Op, 1),
    (r"\mathop{\delta}", Op, 1),
    (r"\mathop{\textrm{and}}", Op, 3),
    (r"\mathop{\overline{\mathrm{lim}}}", Op, 3),
    ("+", Bin, 1),
    (r"\cdot", Bin, 1),
    (r"\bigcirc", Bin, 1),
    (r"\mathbin{x}", Bin, 1),
    (r"\mathbin{\mathrm{mod}}", Bin, 3),
    (r"\mathbin{\overline{+}}", Bin, 1),
    ("=", Rel, 1),
    (":", Rel, 1),
    (r"\to", Rel, 1),
    (r"\mathrel{R}", Rel, 1),
    (r"\mathrel{\mathop{:}}", Rel, 1),
    (r"\mathrel{\text{is}}", Rel, 2),
    (r"\mathrel{\overline{=}}", Rel, 1),
    ("(", Open, 1),
    (")", Close, 1),
    (",", Punct, 1),
];

/// Whether TeX sets space between two classes in a formula (The TeXbook,
/// chapter 18), and whether the pair can occur: a binary operator next to one
/// of some classes is an ordinary atom.
fn tex(left: Class, right: Class) -> Option<bool> {
    Some(match (left, right) {
        (Bin, Bin | Rel | Close | Punct) | (Op | Rel | Open | Punct, Bin) => return None,
        (Ord | Close, Op | Bin | Rel) => true,
        (Op, Ord | Op | Rel) => true,
        (Bin, _) => true,
        (Rel, Rel | Close | Punct) => false,
        (Rel, _) => true,
        (Punct, _) => true,
        (Ord | Close | Op | Open, _) => false,
    })
}

/// What Word takes a part of an equation for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    /// So many characters of a class.
    Text(Class, usize),
    /// The edges of a function or an n-ary object, and of its argument.
    Edge,
    Argument,
    Space,
}

/// The parts of written OMML in order, limits and accents left out.
fn parts(omml: &str) -> Vec<Part> {
    let mut reader = quick_xml::Reader::from_str(omml);
    let mut path: Vec<String> = Vec::new();
    let mut parts = Vec::new();
    // The path length at which a box makes everything in it an operator, or
    // an object makes it ordinary.
    let mut fixed: Vec<(usize, Class, usize)> = Vec::new();
    let mut emulate = false;
    // Whether a run is normal text, which Word has no operators in.
    let mut upright = false;
    loop {
        match reader.read_event().unwrap() {
            Event::Start(tag) => {
                let name = tag.name().as_ref().to_owned();
                let parent = path.last().map_or("", String::as_str).to_owned();
                path.push(name.clone());
                match name.as_str() {
                    "m:func" | "m:nary" => parts.push(Part::Edge),
                    "m:e" if matches!(parent.as_str(), "m:func" | "m:nary") => {
                        parts.push(Part::Argument);
                    },
                    "m:e" if parent == "m:box" && emulate => {
                        fixed.push((path.len(), Bin, 0));
                    },
                    "m:acc" | "m:bar" => fixed.push((path.len(), Ord, 0)),
                    "m:box" => emulate = false,
                    "m:r" => upright = false,
                    _ => {},
                }
            },
            Event::Empty(tag) => match tag.name().as_ref() {
                "m:opEmu" => emulate = true,
                "m:nor" => upright = true,
                "m:chr" if path.last().is_some_and(|name| name == "m:naryPr") => {
                    parts.push(Part::Text(Ord, 1));
                },
                _ => {},
            },
            Event::Text(text) if path.last().is_some_and(|name| name == "m:t") => {
                let text: &str = &text;
                if path.iter().any(|name| name == "m:nary") && text.is_empty() {
                    continue;
                }
                let text = text.replace('\u{200B}', "");
                if path.iter().any(|name| name == "m:fName") && fixed.is_empty() {
                    parts.push(Part::Text(Op, text.chars().count()));
                    continue;
                }
                for ch in text.chars() {
                    if let Some((_, _, count)) = fixed.first_mut() {
                        *count += 1;
                        continue;
                    }
                    parts.push(match ch {
                        // The spaces TeX sets between atoms.
                        '\u{2009}' | '\u{205F}' | '\u{2005}' | '\u{2004}' => Part::Space,
                        // What tops up a space Word sets, as after a function.
                        '\u{200A}' => continue,
                        _ if upright => Part::Text(Ord, 1),
                        '(' => Part::Text(Open, 1),
                        ')' => Part::Text(Close, 1),
                        ',' | ':' => Part::Text(Punct, 1),
                        '+' | '⋅' => Part::Text(Bin, 1),
                        '=' | '→' | '\u{2236}' => Part::Text(Rel, 1),
                        _ => Part::Text(Ord, 1),
                    });
                }
            },
            Event::End(_) => {
                let name = path.pop().unwrap();
                if let Some(&(depth, class, count)) = fixed.last()
                    && depth == path.len() + 1
                {
                    fixed.pop();
                    if fixed.is_empty() {
                        parts.push(Part::Text(class, count));
                    }
                }
                if matches!(name.as_str(), "m:func" | "m:nary") {
                    parts.push(Part::Edge);
                }
            },
            Event::Eof => return parts,
            _ => {},
        }
    }
}

/// After how many characters Word sets space; twice where a space is written
/// beside one Word sets itself.
fn gaps(omml: &str) -> Vec<usize> {
    let parts = parts(omml);
    let mut gaps = Vec::new();
    let (mut seen, mut left) = (0, None);
    let mut between: Vec<Part> = Vec::new();
    for part in parts {
        let Part::Text(class, count) = part else {
            between.push(part);
            continue;
        };
        if let Some(left) = left {
            let operator = |class| matches!(class, Bin | Rel);
            let object = between
                .iter()
                .any(|part| matches!(part, Part::Edge | Part::Argument));
            let written = between.contains(&Part::Space);
            let own = match (left, class) {
                // Word sets none between a comma and a box.
                (Punct, right) => right != Bin,
                // A function next to a delimiter is close to it.
                (_, Close | Punct) | (Open, _) => false,
                (_, Open) => operator(left),
                _ if object => true,
                // Operators beside each other are.
                (left, right) => operator(left) != operator(right),
            };
            for _ in 0..u8::from(written) + u8::from(own) {
                gaps.push(seen);
            }
        }
        between.clear();
        seen += count;
        left = Some(class);
    }
    gaps
}

/// Relations of which Word spaces one and not the other.
fn word_spaces_relations(left: &str, right: &str) -> bool {
    const SPACED: [&str; 4] = ["=", ":", r"\to", r"\mathrel{\mathop{:}}"];
    const UNSPACED: [&str; 3] = [
        r"\mathrel{R}",
        r"\mathrel{\text{is}}",
        r"\mathrel{\overline{=}}",
    ];
    SPACED.contains(&left) && UNSPACED.contains(&right)
        || UNSPACED.contains(&left) && SPACED.contains(&right)
}

/// The OMML of the Word dialect, which that of PowerPoint has the structure of.
fn word(latex: &str) -> String {
    let parsed = from_latex(latex).unwrap();
    let [_, word, drawing] = omml_schema::dialects().map(|options| {
        let (omml, _) = parsed.to_omml_with_options(&options).unwrap();
        omml_schema::check_schema(&omml);
        omml
    });
    assert_eq!(gaps(&word), gaps(&drawing), "{latex}");
    word
}

#[test]
fn every_pair_of_atoms_has_the_space_of_tex() {
    let mut wrong = Vec::new();
    for &(left, left_class, left_len) in ATOMS {
        for &(right, right_class, right_len) in ATOMS {
            let Some(expected) = tex(left_class, right_class) else {
                continue;
            };
            // Atoms around the pair keep binary operators binary.
            let latex = format!("x {left} {right} y");
            let omml = word(&latex);
            let gaps = gaps(&omml);
            let mut check = |at, expected: bool, what: &str| {
                let count = gaps.iter().filter(|&&gap| gap == at).count();
                if count != usize::from(expected) {
                    wrong.push(format!(
                        "{latex}: {what}, {count} spaces, expected {expected}: {omml}"
                    ));
                }
            };
            // Word sets space between a relation it spaces and one it does
            // not, which only an `m:box` with `m:opEmu` would keep close, and
            // Word for Windows 2019 draws the content of that smaller.
            let expected = expected || word_spaces_relations(left, right);
            check(1 + left_len, expected, "between");
            if let Some(before) = tex(Ord, left_class) {
                check(1, before, "before");
            }
            if let Some(after) = tex(right_class, Ord) {
                check(1 + left_len + right_len, after, "after");
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} gaps:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
