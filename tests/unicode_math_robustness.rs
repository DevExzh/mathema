//! UnicodeMath that `fuzz_unicode_math_roundtrip` found written so that it
//! read back otherwise: each input is checked as the fuzz target checks raw
//! UnicodeMath, its spelling through `convert()` is pinned, and it reads back
//! the same through LaTeX and MathML.

use mathema::{Format, convert, from_latex, from_mathml};

#[path = "support/unicode_math_roundtrip.rs"]
#[allow(dead_code)]
mod support;

/// `input` written as UnicodeMath, after checking that it reads back as it
/// was on every route.
fn settles(input: &str) -> String {
    if let Some((kind, what)) = support::check(input, Format::UnicodeMath) {
        panic!("{kind} of UnicodeMath {input}\n  {what}");
    }
    let mathml = |unicode: &str| {
        let mathml = convert(unicode, Format::UnicodeMath, Format::MathML).unwrap();
        support::structure(&convert(&mathml, Format::MathML, Format::MathML).unwrap())
    };
    let wanted = mathml(input);
    let written = convert(input, Format::UnicodeMath, Format::UnicodeMath).unwrap();
    assert_eq!(mathml(&written), wanted, "{input} written {written}");
    for via in [Format::LaTeX, Format::MathML] {
        let there = convert(&written, Format::UnicodeMath, via).unwrap();
        // What the writer reports lost is not expected back (MathML's
        // `<mover>` on a letter is a movable bound, `α^β`).
        let read = match via {
            Format::LaTeX => from_latex(&there),
            _ => from_mathml(&there),
        }
        .unwrap();
        let (back, losses) = read.to_unicode_math_with_diagnostics().unwrap();
        if !losses.is_empty() {
            continue;
        }
        assert_eq!(
            mathml(&back),
            wanted,
            "{input} through {via:?}: {there} / {back}"
        );
        // It settles, as the fuzz target asks: written again, it is written
        // the same.
        let again = convert(&back, Format::UnicodeMath, Format::UnicodeMath).unwrap();
        assert_eq!(
            convert(&again, Format::UnicodeMath, Format::UnicodeMath).unwrap(),
            again,
            "{input} through {via:?}: {back}"
        );
    }
    written
}

#[test]
fn an_accent_on_an_arrow_above_or_below_stays_on_the_arrow() {
    // An arrow first after `┴` or `┬` is a stretchy accent, and an accent
    // after it that accent's (`α┴→̂` is `\hat{\overrightarrow{α}}`): an arrow
    // with an accent above something is written in parentheses.
    for (input, written) in [
        ("α┴α┴→̂α┴α┴", "α┴(α┴(→̂)) \"α┴α┴\""),
        ("α┴(→̂)", "α┴(→̂)"),
        ("α┬(→̂)", "α┬(→̂)"),
        // A bare arrow is the accent, and one in parentheses the bound.
        ("α┴→̂", "〖α┴→〗̂"),
        ("α┴(→)", "α┴(→)"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
}

#[test]
fn a_number_after_a_number_stays_apart() {
    // The reader joins digits and a point after them into one number: a
    // number that starts with its point is set apart from a digit before it
    // where it keeps a script of its own.
    for (input, written) in [
        ("! 0 .100'", "!0 .100′"),
        ("0 .1^2", "0 .1^2"),
        ("2 .5_3", "2 .5_3"),
        ("x_1 .5", "x_1 .5"),
        ("1.5 .5", "1.5 .5"),
        // Unscripted, they are one number either way.
        ("0 .100", "0.100"),
        ("1. 5", "1.5"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
}

#[test]
fn an_invisible_group_is_a_tex_group() {
    // UTN #28 section 3.18: `〖…〗` delimits an arbitrary grouping, not
    // displayed, which is TeX's `{…}`: an ordinary atom, not an inner one.
    for (input, written, latex) in [
        ("x〖a+〗y", "x〖a+〗y", r"x\mathord{a+}y"),
        ("a〖+〗b", "a〖+〗b", r"a\mathord{+}b"),
        ("a〖∑ x〗b", "a〖∑ x〗b", r"a{\sum\limits x}b"),
        ("x〖a+b〗y", "x〖a+b〗y", r"x\mathord{a+ b}y"),
        // TeX's empty atom.
        ("a〖〗=b", "a\u{200B}=b", r"a{}= b"),
        // A group around an ordinary atom is that atom.
        ("x〖x/x〗y", "x x/x y", r"x\frac{x}{x}y"),
        ("x〖a〗y", "xay", r"xay"),
        // An empty group before function apply and a script is the
        // script's empty base, as before a script (UTN #28 section 3.5).
        ("〖〗\u{2061}₁∫", "(_1)∫ ", r"{}_{1}\int\nolimits"),
        // So is one before a script character in a script.
        ("1|_〖〗₁b", "1|_((_1)b)", r"1|_{{{}_{1}b}}"),
        // A group in a base or an n-aryand only groups.
        ("〖a+b〗^2", "〖a+b〗^2", r"{a+ b}^{2}"),
        ("∑〖a+b〗", "∑ 〖a+b〗", r"\sum\limits {a+ b}"),
    ] {
        assert_eq!(settles(input), written, "{input}");
        assert_eq!(
            convert(input, Format::UnicodeMath, Format::LaTeX).unwrap(),
            latex,
            "{input}"
        );
        assert!(!latex.contains("mathinner"));
    }
    // An inner atom is still written in a group, with a warning.
    let read = from_latex(r"x\mathinner{a+b}y").unwrap();
    let (written, losses) = read.to_unicode_math_with_diagnostics().unwrap();
    assert_eq!(written, "x〖a+b〗y");
    assert!(
        losses
            .iter()
            .any(|loss| loss.message.contains(r"\mathinner")),
        "{losses:?}"
    );
}

/// `input` in `from` written as UnicodeMath, after checking that it reads
/// back as it was.
fn settles_from(input: &str, from: Format) -> String {
    if let Some((kind, what)) = support::check(input, from) {
        panic!("{kind} of {from:?} {input}\n  {what}");
    }
    convert(input, from, Format::UnicodeMath).unwrap()
}

#[test]
fn text_is_a_factor_of_a_fraction() {
    // UTN #28 section 3.15 writes "rate"="distance"/"time": quoted text is
    // a factor of an operand, so a fraction bar after it takes it (and a
    // group around it) as the numerator, not as more text.
    for (input, written, latex) in [
        ("\"t\"/b", "\"t\"/b", r"\frac{\text{t}}{b}"),
        ("〖\"t\"〗/b", "\"t\"/b", r"\frac{\text{t}}{b}"),
        ("〖\"rate\"〗/2", "\"rate\"/2", r"\frac{\text{rate}}{2}"),
        ("v=〖\"d\"〗/t", "v=\"d\"/t", r"v= \frac{\text{d}}{t}"),
        (
            "〖\"distance\"〗/〖\"time\"〗",
            "\"distance\"/\"time\"",
            r"\frac{\text{distance}}{\text{time}}",
        ),
        ("x〖\"t\"〗/b", "(x \"t\")/b", r"\frac{x\text{t}}{b}"),
        ("\"t\"_2/b", "\"t\"_2/b", r"\frac{{\text{t}}_{2}}{b}"),
        ("a/\"t\"", "a/\"t\"", r"\frac{a}{\text{t}}"),
        // Nothing around it turns into text.
        (
            "■(b&(_√〖\"t\"〗^2/10))",
            "■(b&((_(√))\"t\"^2/10))",
            r"\begin{matrix} b & \left( \frac{{{}_{\surd}{\text{t}}^{2}}}{10} \right) \end{matrix}",
        ),
        (
            "〖b〗^((a)!〖\"t\"〗〖α+β〗/α∞)",
            "b^(((a)! \"t\"〖α+β〗)/α∞)",
            r"b^{\frac{\left( a \right)!\text{t}\mathord{\alpha+ \beta}}{\alpha}\infty}",
        ),
    ] {
        assert_eq!(settles(input), written, "{input}");
        assert_eq!(
            convert(input, Format::UnicodeMath, Format::LaTeX).unwrap(),
            latex,
            "{input}"
        );
    }
}

#[test]
fn leading_scripts_on_leading_scripts_stay_one_operand() {
    // A prescripted group is the base of a prescript before it: it is
    // written `(_c)〖…〗`, one operand, not `〖〗_c〖…〗`, two.
    for (input, written) in [
        ("(_a)(_c)〖xy〗", "(_a)(_c)〖xy〗"),
        ("(_a^b)(_c^d)〖xy〗", "(_a^b)(_c^d)〖xy〗"),
        ("(_a)〖(_c)〖xy〗〗", "(_a)(_c)〖xy〗"),
        ("(_c)〖xy〗", "(_c)〖xy〗"),
        ("a〖〗^2〖 〗b", "a(^2)〖〗b"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
    assert_eq!(
        settles_from(r"a{}^2{\quad}b", Format::LaTeX),
        "a(^2)〖\u{2003}〗b"
    );
}

#[test]
fn a_grouped_prime_takes_a_prime() {
    // A group around a symbol that takes no prime is TeX's group, which
    // does (`{'}'`): the prime after it is its superscript.
    assert_eq!(settles("〖′〗′"), "〖′〗′");
    assert_eq!(
        convert("〖′〗′", Format::UnicodeMath, Format::LaTeX).unwrap(),
        r"\mathord{\prime}^{\prime}"
    );
    assert_eq!(settles("′′"), "′′");
}

#[test]
fn numbers_written_next_to_each_other_stay_apart() {
    // Where the reader's number lexer would read one number across two
    // nodes, a space sets them apart.
    for (input, written) in [
        ("b.〖.5〗′", "b. .5′"),
        ("x.〖.5〗′", "x. .5′"),
        ("〖.5〗.(2)", ".5 .(2)"),
        // An ordinary point goes into the number as TeX reads it.
        ("x=.25", "x=.25"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
    // LaTeX writes `2.5^{\prime}`, which TeX sets the same and its reader
    // reads as one number, so only the UnicodeMath routes are checked.
    assert_eq!(settles_from("〖2.〗5′", Format::UnicodeMath), "2. 5′");
    assert_eq!(
        convert("〖2.〗5′", Format::UnicodeMath, Format::LaTeX).unwrap(),
        r"2.5^{\prime}"
    );
    for (input, from, written) in [
        ("b.{.5}'", Format::LaTeX, "b. .5′"),
        (
            "<math><mn>2.</mn><msup><mn>5</mn><mo>′</mo></msup></math>",
            Format::MathML,
            "2. 5′",
        ),
        (
            "<math><mi>b</mi><mo>.</mo><msup><mn>.5</mn><mo>′</mo></msup></math>",
            Format::MathML,
            "b. .5′",
        ),
        (
            "<math><mn>1</mn><mo>.</mo><mn>5</mn></math>",
            Format::MathML,
            "1〖.〗5",
        ),
    ] {
        assert_eq!(settles_from(input, from), written, "{input}");
    }
}

#[test]
fn an_empty_atom_with_a_script_is_not_a_leading_script() {
    // U+200B or `〖〗` before a script is the script's empty base, which
    // leads what follows: TeX's empty atom `{{}}` with a script is written
    // in a group.
    for (input, written) in [
        ("〖〖〗〗^f x", "〖〖〗〗^f x"),
        ("〖〖〗〗_a x", "〖〖〗〗_a x"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
    assert_eq!(settles_from("{{}}^f x", Format::LaTeX), "〖〖〗〗^f x");
    assert_eq!(settles_from("{{}}_a x", Format::LaTeX), "〖〖〗〗_a x");
}

/// An escaped backslash (`\\`) escapes nothing after it: the number that
/// follows is a number. Writing one before a math digit (`x\\𝟿\\`, four
/// bytes) took the second backslash as an escape, stepped one byte into the
/// digit and panicked; before an ASCII digit it joined the next number in
/// (`\\9 1′` read back as 91).
#[test]
fn a_number_after_an_escaped_backslash_is_a_number() {
    for input in [
        "x\\\\𝟿\\\\",
        "\\\\𝟿 𝟏′",
        "x\\\\𝟿\u{2061}𝟿",
        "\\\\𝟿〖𝟏〗′",
        "\\\\9 1′",
        "\\\\1 2′",
        "\\\\. 5′",
    ] {
        settles(input);
    }
}

/// A group of operator glyphs TeX sets unspaced is one ordinary atom, read
/// as one symbol (`〖==〗` is MathML `<mo data-mjx-texclass="ORD">==</mo>`,
/// LaTeX `\mathord{==}`). It was written bare, `==`, which reads back as two
/// relations (`fuzz_unicode_math_roundtrip`, bytes `29 2f e7 e7 30`).
#[test]
fn a_grouped_run_of_operators_stays_one_ordinary_atom() {
    assert_eq!(
        support::unicode_math(&mut support::Choices(&[0x2f, 0xe7, 0xe7, 0x30])),
        "〖==〗"
    );
    for (input, written) in [
        ("〖==〗", "〖==〗"),
        ("a〖==〗b", "a〖==〗b"),
        ("〖〖==〗〗", "〖==〗"),
        ("〖<=〗", "〖<=〗"),
        ("〖:=〗", "〖:=〗"),
        // (LaTeX reads `-` as `−`.)
        ("〖+−〗", "〖+−〗"),
        ("〖!!〗", "〖!!〗"),
        ("〖=:〗", "〖=:〗"),
        ("〖≈≈〗", "〖≈≈〗"),
        ("〖::=〗", "〖::=〗"),
        ("(〖==〗)", "(〖==〗)"),
        ("├(〖==〗┤)", "(〖==〗)"),
        ("〖==〗〖<=〗", "〖==〗〖<=〗"),
        ("x^〖==〗", "x^(〖==〗)"),
        ("√〖==〗", "√(〖==〗)"),
        ("〖==〗/2", "(〖==〗)/2"),
        ("■(〖==〗&a)", "■(〖==〗&a)"),
        // In a base the group only groups (`{==}^2`), and so it does
        // around a group.
        ("〖==〗^2", "〖==〗^2"),
        ("〖〖==〗〗^2", "〖〖==〗〗^2"),
        ("〖〖==〗〗\u{302}", "〖〖==〗〗\u{302}"),
        ("〖〖==〗〗┬x", "〖〖==〗〗┬x"),
        // Runs the reader does not read as one symbol stay groups.
        ("〖−>〗", "〖−>〗"),
        ("〖!=〗", "〖!=〗"),
        ("〖...〗", "〖...〗"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
    for (input, from, written) in [
        (r"\mathord{==}", Format::LaTeX, "〖==〗"),
        (r"a\mathord{<=}b", Format::LaTeX, "a〖<=〗b"),
        (r"\mathord{==}^2", Format::LaTeX, "〖〖==〗〗^2"),
        (r"\hat{\mathord{==}}", Format::LaTeX, "〖〖==〗〗\u{302}"),
        (
            r#"<math><mo data-mjx-texclass="ORD">==</mo></math>"#,
            Format::MathML,
            "〖==〗",
        ),
    ] {
        assert_eq!(settles_from(input, from), written, "{input}");
        let read = match from {
            Format::LaTeX => from_latex(input),
            _ => from_mathml(input),
        }
        .unwrap();
        let (_, losses) = read.to_unicode_math_with_diagnostics().unwrap();
        assert!(losses.is_empty(), "{input}: {losses:?}");
    }
}

/// The fuzz target's input for the pieces `pieces` (indices into its table).
fn pieces(bytes: &[u8]) -> String {
    support::unicode_math(&mut support::Choices(bytes))
}

/// Leading scripts on an atom of another class in their group are one
/// ordinary atom (`〖_2,〗`, TeX `{{}_2,}`), kept in its group as an n-ary
/// operator's n-aryand: written bare, `∫ (_2),`, the reader takes the
/// scripts on nothing for the n-aryand and the comma for what follows it
/// (`fuzz_unicode_math_roundtrip`, pieces `∫∑_i∫〖_2,〗`, `|x∫〖〗′sin⌉`).
#[test]
fn leading_scripts_in_a_group_stay_the_naryand() {
    assert_eq!(
        pieces(&[0x2d, 0x2e, 0x2d, 0x79, 0xf1, 0x0a, 0x7a]),
        "∫∑_i∫〖_2,〗"
    );
    for (input, written) in [
        ("∫∑_i∫〖_2,〗", "∫ ∑_i ∫ 〖(_2),〗"),
        ("|x∫〖〗′sin⌉", "|x∫ 〖(^′)sin〗⌉"),
        ("∑_i〖^n_2⟨〗", "∑_i 〖(_2^n)⟨〗"),
        ("^||∑_i〖〗′max", "(^(|))|∑_i 〖(^′)max〗"),
        ("∫〖〗⁽ⁿ⁾max∫", "∫ 〖(^((n)))max〗∫ "),
        ("∫〖_2+〗", "∫ 〖(_2)+〗"),
        // On an ordinary atom no group is needed.
        ("∫〖_2 x〗", "∫ (_2)x"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
    assert_eq!(settles_from(r"\int{{}_2,}", Format::LaTeX), "∫ 〖(_2),〗");
    // As the fuzz target checks it (LaTeX reads `½` as an operator).
    assert_eq!(support::check("∑_i〖^n_½⟨〗", Format::UnicodeMath), None);
    // Bare, they stay bare: the scripts on nothing are the n-aryand. (The
    // LaTeX writer braces such an n-aryand, so only this route is checked.)
    for input in ["∫ (_2),", "∫ (^′)max"] {
        assert_eq!(support::check(input, Format::UnicodeMath), None, "{input}");
        assert_eq!(
            convert(input, Format::UnicodeMath, Format::UnicodeMath).unwrap(),
            input
        );
    }
}

/// A group that ends with a script on nothing is written in its group
/// before what that script would lead (`〖_2 ^n〗∑_i`, TeX `{{}_2{}^n}\sum_i`):
/// written in line, `〖〗_2〖〗^n∑_i`, the `^n` became a leading script of the
/// sum (`fuzz_unicode_math_roundtrip`, pieces `〖_2 ^n〗∑_i`).
#[test]
fn a_group_ending_in_a_script_on_nothing_leads_nothing() {
    for (input, written) in [
        ("〖_2 ^n〗∑_i", "〖〖〗_2〖〗^n〗∑_i "),
        ("〖_2 ^n〗x", "〖〖〗_2〖〗^n〗 x"),
        ("〖_2 ^n〗(x)", "〖〖〗_2〖〗^n〗(x)"),
        ("〖_2 ^n〗〖_3 ^m〗x", "〖〖〗_2〖〗^n〗〖〖〗_3〖〗^m〗 x"),
        ("〖_2 ^n〗+", "〖〖〗_2〖〗^n〗+"),
        // Before nothing it leads, or nothing at all, it stays in line.
        ("x〖_2 ^n〗", "x〖〗_2〖〗^n"),
        ("〖x _2 ^n〗〖〗^m", "〖x〖〗_2〖〗^n〗〖〗^m"),
        // A script on nothing alone in its group already leads what follows.
        ("〖^n〗∑_i", "(^n)∑_i "),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
    assert_eq!(
        settles_from(r"{{}_2{}^n}\sum_i", Format::LaTeX),
        "〖〖〗_2〖〗^n〗∑_i "
    );
    // In the operand of an n-ary function the n-aryand ends at the space
    // before a letter, which it does not lead: the group, kept there, read
    // back as part of the n-aryand and was written otherwise twice over
    // (`∫ sin x〖〖〗_2〖〗^n〗 y`, then `∫ sin x〖〗_2〖〗^n y`, then
    // `∫ 〖sin x〖〗_2〖〗^n〗 y`).
    for (input, written) in [
        (r"\int\sin x{{}_2{}^n}y", "∫ sin x〖〗_2〖〗^n y"),
        (r"\int\lim x{{}_2{}^n}y", "∫ lim x〖〗_2〖〗^n y"),
        (r"\int\lim x^{i}{{}_2{}^n}y", "∫ lim x^i〖〗_2〖〗^n y"),
        (r"\sum\lim x{{}_2{}^n}y", "∑ lim x〖〗_2〖〗^n y"),
        (
            r"\int\sin x{{}_2{}^n}\sum_i y",
            "∫ sin x〖〖〗_2〖〗^n〗∑_i y",
        ),
    ] {
        assert_eq!(support::check(input, Format::LaTeX), None, "{input}");
        assert_eq!(
            mathema::from_latex(input)
                .unwrap()
                .to_unicode_math()
                .unwrap(),
            written,
            "{input}"
        );
    }
    assert_eq!(
        support::check(r"\int\sin x{{}_2{}^n}(y)", Format::LaTeX),
        None
    );
    assert_eq!(
        settles("∫ sin x〖〖〗_2〖〗^n〗 y"),
        "∫ 〖sin x〖〗_2〖〗^n〗 y"
    );
}

/// An escaped apostrophe as a superscript (`h^\'`) is the apostrophe, which
/// the reader does not take for a prime after a base: it was written
/// `h\'`, an apostrophe beside `h` (`fuzz_unicode_math_roundtrip`, raw
/// `h^\'`).
#[test]
fn an_escaped_apostrophe_superscript_stays_a_superscript() {
    for (input, written) in [
        ("h^\\'", "h^\\'"),
        ("h^(\\'\\')", "h^(\\'\\')"),
        ("h^\\'_2", "h_2^\\'"),
        ("h^(′\\')", "h′^\\'"),
        // A prime, in any spelling, is still written after its base.
        ("h^′", "h′"),
        ("h'", "h′"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
}

/// The reader takes the function name a run of letters ends with (`Hlimin`
/// is `Hli min`). Breaking such a name after its first letter starts a run
/// of its own that may end with a name in turn: `HliminPr` was written
/// `Hlim in Pr`, whose `lim` read back as a function. The letters are now
/// broken as few times as no run ends with a name.
#[test]
fn letters_broken_before_a_name_end_in_no_name() {
    for (input, written) in [
        ("HliminPr", "Hlimi n Pr"),
        ("Hlimin", "Hli min"),
        ("xsinPr", "xs in Pr"),
        ("HminPr", "Hm in Pr"),
        ("Hlimx", "Hlimx"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
    for (input, written) in [
        ("cosecosecos", "cosecoseco s"),
        ("xlgcd", "xlgc d"),
        ("xlimsup", "xlims up"),
        (r"Hlimin\Pr", "Hlimi n Pr"),
    ] {
        assert_eq!(settles_from(input, Format::LaTeX), written, "{input}");
    }
}

/// A letter before a letter with a script makes a function name with it
/// (`ln_n` reads as the function `ln` with a subscript): `l{n}_{n}` was
/// written so, with no loss reported. A one-letter word is now broken from
/// the letters after it as a longer word is.
#[test]
fn a_letter_before_a_scripted_letter_makes_no_name() {
    for (input, written) in [
        ("ln_{n}", "l n_n"),
        ("l{n}^{2}", "l n^2"),
        ("xn_2", "xn_2"),
        (
            r"ln_{'}\mathord{\mathord{=}\partial}_{n}",
            "l n_(〖〗′)〖〖〖=〗∂〗〗_n",
        ),
    ] {
        assert_eq!(settles_from(input, Format::LaTeX), written, "{input}");
    }
    assert_eq!(settles("l n_n"), "l n_n");
}

/// A combining accent after a prime is an accent on the prime (`′̂`), but
/// as a script the reader took the primes alone and the accent as text after
/// them, so `-┬(′̂)`, written `-┬′̂`, read back as an accent over `-┬′`
/// (`fuzz_unicode_math_roundtrip`, pieces `9c 7e af 90 7d fc`).
#[test]
fn an_accent_on_a_prime_script_stays_on_the_prime() {
    assert_eq!(
        pieces(&[0x9c, 0x7e, 0xaf, 0x90, 0x7d, 0xfc]),
        "-┬('\u{302})"
    );
    assert_eq!(support::check("-┬('\u{302})", Format::UnicodeMath), None);
    for (input, written) in [
        ("x┬('\u{302})", "x┬′\u{302}"),
        ("x_(′\u{302})", "x_′\u{302}"),
        ("x^(′′\u{302})", "x′^′\u{302}"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
}

/// A run of operator glyphs that is one ordinary atom but holds glyphs of
/// other classes (`\mathord{\mathord{=}\partial}`, the symbol `=∂`) is not
/// read back from its plain group, `〖=∂〗`, whose `=` is a relation spaced
/// from `∂`; it was written bare, `=∂`, with no loss reported
/// (`fuzz_unicode_math_roundtrip`, pieces `〖⁡〖=〗∂⁡〗`). Such a glyph is now
/// an ordinary atom of its own in the group (`〖〖=〗∂〗`).
#[test]
fn a_run_with_glyphs_of_other_classes_stays_one_atom() {
    assert_eq!(
        pieces(&[0x79, 0xdb, 0x79, 0x9d, 0x7a, 0x88, 0xdb, 0x7a]),
        "〖\u{2061}〖=〗∂\u{2061}〗"
    );
    for (input, written) in [
        ("〖\u{2061}〖=〗∂\u{2061}〗", "〖〖=〗∂〗"),
        ("〖〖=〗∂〗", "〖〖=〗∂〗"),
        ("a〖〖=〗∂〗b", "a〖〖=〗∂〗b"),
        ("〖〖+〗〖=〗∂〗", "〖〖+〗〖=〗∂〗"),
        ("〖〖〖=〗∂〗〗^2", "〖〖〖=〗∂〗〗^2"),
        // A prime would be a script on the glyph before it
        // (`fuzz_unicode_math_roundtrip`, pieces `〖! ′ †〗`).
        ("〖! ′ †〗", "〖!〖′〗〖†〗〗"),
        ("a〖〖!〗〖′〗〖†〗〗b", "a〖!〖′〗〖†〗〗b"),
        // A run its plain group reads back keeps that group.
        ("〖==〗", "〖==〗"),
        ("〖〖′〗〖′〗〗", "〖′′〗"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
    assert_eq!(
        settles_from(r"\mathord{\mathord{=}\partial}", Format::LaTeX),
        "〖〖=〗∂〗"
    );
}

/// The reader takes a group around an n-aryand for grouping only (`∑ 〖a+b〗`),
/// so no spelling of an ordinary run of operator glyphs reads back as the
/// run there: `\prod\mathord{==}` was written `∏ 〖==〗` and read back as two
/// relations, with no loss reported. The loss is reported now.
#[test]
fn a_glyph_run_as_an_naryand_is_reported_lost() {
    for (input, written) in [
        (r"\prod\mathord{==}", "∏ 〖==〗"),
        (r"\sum\mathord{==}", "∑ 〖==〗"),
        (r"\int\mathord{\mathord{=}\partial}", "∫ =∂"),
        (r"\int\mathord{\mathord{=}\partial} x", "∫ =∂ x"),
    ] {
        let (um, diagnostics) = mathema::from_latex(input)
            .unwrap()
            .to_unicode_math_with_diagnostics()
            .unwrap();
        assert_eq!(um, written, "{input}");
        assert!(
            diagnostics.iter().any(|d| d.message.contains("n-aryand")),
            "{input}: {diagnostics:?}"
        );
    }
}

/// An n-ary operator whose n-aryand is a space, after primes in a
/// superscript (`<msup><mi>x</mi><mrow><mo>′</mo><mo>∫</mo><mspace/></mrow>`),
/// was written with the primes split off, `x′^(∫ \u{2009})`. The reader
/// takes `∫ \u{2009}` for two nodes, which in that group are an ordinary
/// atom of their own (TeX's `x'^{\int\,}`), written again `x′^〖∫ \u{2009}〗`:
/// the spelling took two passes to settle (`fuzz_unicode_math_roundtrip`,
/// LaTeX `x'^{\int \,}xxx` through MathML). The primes now stay in the
/// superscript.
#[test]
fn primes_stay_in_a_superscript_before_an_operator_on_a_space() {
    let mathml = convert(r"x'^{\int \,}xxx", Format::LaTeX, Format::MathML).unwrap();
    assert_eq!(settles_from(&mathml, Format::MathML), "x^(′∫\u{2009}) xxx");
    assert_eq!(
        settles_from(r"x'^{\int \,}", Format::LaTeX),
        "x^(′∫ \u{2009})"
    );
    for (input, written) in [
        ("x^(′∫\u{2009})", "x^(′∫ \u{2009})"),
        // Read so, the two nodes are a group of their own, as TeX's.
        ("x′^(∫ \u{2009})", "x′^〖∫ \u{2009}〗"),
        // An n-aryand that is no space leaves the primes beside the base.
        ("x^(′∑ y)", "x′^(∑ y)"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
}
