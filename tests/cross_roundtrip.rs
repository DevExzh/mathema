//! The check of `fuzz_cross_roundtrip` on fixed shapes: trips through every
//! writable format settle by the trip their route sets, never cycle and never
//! grow on every trip.

#[path = "support/cross_roundtrip.rs"]
mod support;

use mathema::{Config, Error, Format, LimitKind, Strictness, convert_with};
use support::{ROUTES, Route, Trace, check_all, config_for, fault, settled_at, trips};

/// Shapes that once grew or failed to settle on some route, and one of each
/// class that settles late (see `Route::settles_by`).
const SHAPES: &[&str] = &[
    // Grew by one `\mathord{…}` on every LaTeX → OMML → LaTeX trip.
    "a{{}_1+}b",
    r"\sideset{'}{}\sum",
    r"\sum_1a",
    r"{\lim\iint}\prod",
    r"x{\oint\text{a}\text{}}y",
    // Settled at trip 4 through MTEF, whose reader took bboldx's ⅀ for an
    // ordinary symbol.
    r"\mathop{⅀}{{}_1}^3",
    r"\mathop{⅀}{{}_1^2}^3",
    r"\bbsum'_/'_''",
    r"\bbsum x",
    // A bold decimal split at the point, then joined on the next
    // MTEF read (fuzz_cross_roundtrip 94d3c989 and its reduction).
    "0ern5++mkern266EE\\chatag\n_1K\\bf%\r\\si    f\\d88888888888e: trfe:\\_-'  f:\\det:\\erf_-'\r8e: trfe:\\_-'  f:\\detr6>666666.66666666'z",
    r"\bf66.66'",
    "\\bf77.00\u{a0}",
    "\\bf44\r444.1\t01.444",
    // A limit carrying ⎴ turned into a stretching bracket on reread
    // (fuzz_cross_roundtrip c7210a20 and the shared reduction of 349ab3d1).
    concat!(
        r"\mathop{\stackrel{'}{}\boxed{\textcolor{red}{\foo{a}}_a^b,\sideset{\relax }{}\sum ",
        r"\max\mathbf{==11}{\overlinesegment{}}_n}̅}\limits^b",
        r"\begin{cases}\left(\prime\sideset{\left(\foo\right)_{n}}{}\sum ",
        r"\fcolorbox{red}{blue}{\alpha }\color{red}\boxed{\int \nolimits}\right)_1",
        r"\left(\right)\begin{matrix}&\foo{a}\end{matrix}\end{cases}",
        r"\mathop{}\limits^b\boxed{'\textcolor{red}{}\begin{matrix}&\end{matrix}}",
    ),
    r"\overlinesegment{}",
    // An outer script following an empty-base script changed places
    // with it via MTEF (fuzz_cross_roundtrip 739f5824 and its reduction).
    "_'_z''_'_'_''_/'_/'''_'_{{{{{{''٥'_'_''_}']'_'_'ZZ'_'ZZ",
    "{_'_''_}']",
    // Grew by two `\hspace{0.1667em}` on every LaTeX → MathML → LaTeX trip:
    // the reader took an operator name's thin spaces on a colon for its
    // author's.
    r"\operatorname{:}x",
    r"\operatorname*{:}x",
    r"a\operatorname{:}b",
    r"\operatorname{:}_a^b x",
    r"\operatorname{=}x",
    r"\operatorname{,}x",
    r"\operatorname{+}x",
    r"\operatorname{a:b}x",
    r"\mathop{:}x",
    // A line ending is a space: it neither breaks a line after a relation
    // nor parts a base from its scripts.
    "a+b=\nc+d",
    "\\sum\n_o x",
    "K\\bf\\overbracket*\n_o\\rm.",
    "x\r\n'\n_2",
    "a\n\nb",
    // Lost its braces on the second LaTeX write: a bracket with scripts
    // beside it was written as an ordinary group.
    r"K{\overbracket{*}\nolimits_o.}",
    r"\overbrace{x}\nolimits_a^b y",
    r"\underbracket{x}\nolimits_o",
    r"\mathop{\overbrace{x}}\nolimits_a^b y",
    r"{}_c\mathop{\underbrace{x}}\nolimits_o",
    // Lost its `\mathop`, and the operator's spacing in KaTeX, with no
    // script after `\nolimits`.
    r"a\mathop{\overbrace{x}}\nolimits b",
    r"{}_c\mathop{\underbrace{x}}\nolimits",
    r"\mathop{\overbracket{x}}\limits\nolimits{}_o",
    r"{\mathop{\overbrace{x}}\nolimits}\nolimits_o",
    r"K\bf\mathop{\underbracket{*}}\nolimits\rm.",
    // Settle at the last trip their route allows.
    r"\C",
    r"\erf",
    r"'^\int",
    "01111.1\t0101.1",
    r"\char2",
    r"\lime\lime",
    r"T\color{}AX",
    r"\d\d",
    r"\qquad~",
    r"\gray",
    r"G\atop",
    // Function application.
    r"\sin x",
    "\\operatorname{f}\u{2061}(x)",
    // An application whose name OMML writes as nothing: written with an
    // empty `m:fName`, it took the node before it for its name on the next
    // trip, and did not settle by trip 2 through OMML.
    ">\n\u{2061};",
    ">\\\\\u{2061};",
    "a\\\\\u{2061}(x)",
    "a\\text{}\u{2061}\\sin x",
    "a\\!\u{2061};",
    "a\\\\\u{2061}",
    // An argument OMML writes as nothing: written as an empty `m:e`, it
    // made the function a name alone; as a run, it took the node after it.
    "a\u{2061}\\text{}b",
    "\\cos\u{2061}\\mbox{}\\sum",
    // U+2061 at the start, at the end, doubled; after an operator, a
    // relation, a fence and named functions.
    "\u{2061}x",
    "a\u{2061}",
    "\\sin\u{2061}",
    "\\operatorname{f}\u{2061}",
    "\\mathrm{sin}\u{2061}",
    "\u{2061}\u{2061}x",
    "f\u{2061}\u{2061}x",
    "f\u{2061}g\u{2061}x",
    "+\u{2061}x",
    ">\u{2061}x",
    "(\u{2061}x",
    "\\left(x\\right)\u{2061}x",
    "\\sin\u{2061}\\sin\u{2061}x",
    "\\operatorname{f}\u{2061}\\operatorname{g}\u{2061}x",
    "f\u{2061}\\overbrace{x}\u{2061}{}^{n}\\sin\u{2061}",
    "\\}\u{2061}\\mathrel{f}\u{2061}\u{2061}\u{2061}\u{2061}",
    "\\sin^2\u{2061}\\!\u{2061}\u{2061}\u{2061}\u{2061}",
    "a\\bf\u{2061}",
    "a\\displaystyle\u{2061}x",
    "\\displaystyle\u{2061}x",
    "a{\\displaystyle\u{2061}x}",
    "a{\\displaystyle\u{2061}\u{2061}}",
    "\u{2061}\\displaystyle\u{2061}\\mbox{}^{n}\\mathop{f}\u{2061}",
    "x\\begin{matrix}a\u{2061}\\end{matrix}y",
    "x\\begin{matrix}\u{2061}a\\end{matrix}y",
    "x\\left(a\u{2061}\\right)y",
    "x\\left(\u{2061}a\\middle|b\u{2061}\\right)y",
    // Text or a number beside an application: neither the name nor the
    // argument takes it in. `\SS` joined the name `\I` (the first is the
    // fuzz repro), and the last two did not settle by trip 2 through OMML:
    // a name took in the text before it, and an argument the text after it,
    // one trip after the other.
    "I\u{2061}\\to\u{2061}\\SS\\I\u{2061}d",
    "\\SS\\I\u{2061}d",
    "\\text{ab}\\text{cd}\u{2061}x",
    "\\text{a}\\text{b}\\text{c}\u{2061}x",
    "12 3\u{2061}x",
    "1.5 2\u{2061}x",
    "f\u{2061}\\text{a}\\text{b}",
    "f\u{2061}2 3",
    "f\u{2061}23",
    "S\\mathrm{I}\u{2061}x",
    "\\mathrm{ab}\\mathrm{cd}\u{2061}x",
    "\\operatorname{ab}\\operatorname{cd}\u{2061}x",
    "f\u{2061}\\text{a}\\text{b}\u{2061}x",
    "1 2\u{2061}3 4\u{2061}5 6",
    "\\textrm{z}\\text{}\u{2061}=",
    "{}^2\\text{a}\\text{b}\u{2061}x",
    "\\text{ab}\\textbf{q}\u{2061}\\bf\\sin 3\\sum",
    // A large operator with nothing for a body as the name: OMML wrote its
    // body empty in `m:fName`, the reader took U+2061 for it, and the parts
    // of the argument joined one trip later.
    "\\int\\text{}\u{2061}\\text{a}\\text{b}",
    "\\sum\\text{}\u{2061}2 3",
    "\\int\\mbox{}\u{2061}\\text{a}\\text{b}",
    "\\sum\\text{}\u{2061}2\\text{}3",
    "\\int\u{2061}\\text{a}\\text{b}",
    "\u{2061}\u{2061}{\\textbf{q}\\text{ }}\\textbf{q}|1",
    "\\int",
    "x\\int_0^1",
    "\\int\\\\x",
    "\\int\\mbox{}b",
    "^{n}\\int\\mbox{}x",
    "^{n}\\int\\\\\u{2061}\\sqrt{x}",
    // Integrals whose limits move with the style (`\intop`), and brackets
    // with mathtools' optional arguments.
    r"\intop_a^b x",
    r"\textstyle\intop_a x",
    r"\ointop^b f",
    r"\int\displaylimits_0^1 f",
    r"\iint\displaylimits_D f",
    r"\intop_{\intop_a^b}^{c}x",
    r"\oint\nolimits^{\textcolor{red}{\iint}\intop_{1}}",
    r"\sideset{_1}{^2}\intop_a^b x",
    r"\overbracket[1pt]{x}",
    r"\underbracket[1pt][2pt]{x+y}_n",
    r"\overbracket[\]]{_i}\underbracket[1pt]{{}^2\mathord{}}_0^1",
    // A mark alone below an arrow: MathML's `munderover` has it as a script,
    // and the `munder` written for that was read as an accent
    // (fuzz_cross_roundtrip 8581f95f).
    "\\begin{CD}é @>α> \u{301}\\end{CD}\n",
    // Refused by strict reading, read leniently.
    r"\frac{a",
    "",
];

#[test]
fn shapes_settle() {
    for shape in SHAPES {
        if let Err(what) = check_all(shape, Config::default()) {
            panic!("{what}");
        }
    }
}

/// Every mark that MathML may read as an accent, as a label and as a limit.
#[test]
fn marks_as_scripts_settle() {
    let marks = ('\u{300}'..='\u{36f}')
        .chain('\u{20d0}'..='\u{20ff}')
        .chain("¯ˉ‾⎴⎵⏜⏝⏞⏟→←↔".chars())
        .map(String::from)
        .chain([r"\_", r"\char94 "].map(String::from));
    let mut faults = Vec::new();
    for mark in marks {
        for shape in [
            r"\xrightarrow[M]{a}",
            r"\xrightarrow[a]{M}",
            r"\xrightarrow[M]{M}",
            r"\xrightarrow{M}",
            r"\mathop{x}\limits_M^a",
            r"\mathop{x}\limits_a^M",
            r"\sum\limits_M^M",
            r"\lim\limits_M^a",
            r"\overset{M}{\underset{M}{x}}",
        ] {
            let input = shape.replace('M', &mark);
            if let Err(what) = check_all(&input, Config::default()) {
                faults.push(format!("{shape} {mark:?}: {what}"));
            }
        }
    }
    assert!(
        faults.is_empty(),
        "{} faults:\n{}",
        faults.len(),
        faults[..faults.len().min(12)].join("\n")
    );
}

/// MathML with a mark in a `munderover` reads as before it was written: the
/// mark stays a script, which stretches where an accent would not.
#[test]
fn marks_of_a_munderover_stay_scripts() {
    for mark in [
        '\u{301}', '\u{332}', '^', '_', '¯', '⎴', '⎵', '⏜', '⏝', '⏞', '⏟', '‾', '∘', '→',
    ] {
        for attributes in [
            r#"accent="true""#,
            r#"accentunder="true""#,
            r#"accent="true" accentunder="true""#,
        ] {
            for (under, over) in [
                (format!("<mo>{mark}</mo>"), "<mi>n</mi>".to_owned()),
                ("<mi>n</mi>".to_owned(), format!("<mo>{mark}</mo>")),
                (format!("<mo>{mark}</mo>"), format!("<mo>{mark}</mo>")),
            ] {
                let input = format!(
                    "<math><munderover {attributes}><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow>{under}{over}</munderover></math>"
                );
                let read = mathema::from_mathml(&input).unwrap();
                let written = read.to_mathml().unwrap();
                let again = mathema::from_mathml(&written).unwrap();
                assert_eq!(again.to_mathml().unwrap(), written, "{input}");
                assert_eq!(
                    again.to_latex().unwrap(),
                    read.to_latex().unwrap(),
                    "{input}"
                );
                assert!(!written.contains(r#"stretchy="false""#), "{written}");
            }
        }
    }
}

#[test]
fn growth_repro_is_converted_on_every_route() {
    let input = "a{{}_1+}b";
    let config = config_for(input, Config::default());
    for route in ROUTES {
        let trace = trips(input, route, &config).expect("converted");
        assert!(trace.failure.is_none(), "{route:?}: {trace:?}");
        assert!(settled_at(&trace.outputs).is_some(), "{route:?}: {trace:?}");
    }
}

/// The committed LaTeX fuzzing seeds, which are left out of the published
/// crate (Cargo adds `Cargo.toml.orig` to every package). A checkout without
/// them fails.
#[test]
fn seeds_settle() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let entries = match std::fs::read_dir(root.join("fuzz/seeds/latex")) {
        Ok(entries) => entries,
        Err(_) if root.join("Cargo.toml.orig").is_file() => {
            println!("SKIPPED: fuzz/seeds/latex is not in the published crate");
            return;
        },
        Err(error) => panic!("fuzz/seeds/latex: {error}"),
    };
    for entry in entries {
        let path = entry.unwrap().path();
        let source = std::fs::read_to_string(&path).unwrap();
        if let Err(what) = check_all(&source, Config::default()) {
            panic!("{}: {what}", path.display());
        }
    }
}

fn trace(outputs: &[&str]) -> Trace {
    Trace {
        outputs: outputs.iter().map(|&o| o.to_owned()).collect(),
        failure: None,
    }
}

/// The check finds what it is for on outputs made up for it.
#[test]
fn faults_are_found() {
    let via = Route::Via(Format::Omml);
    let within = Route::Within(Format::Omml);
    assert_eq!(fault(via, &trace(&["x", "x"])), None);
    assert_eq!(fault(via, &trace(&["x", "y", "z", "z"])), None);
    assert_eq!(fault(within, &trace(&["x", "y", "y"])), None);
    assert!(fault(within, &trace(&["x", "y", "z", "z"])).is_some());
    // The old growth, one `\mathord{…}` more on every trip.
    let mut grown = vec!["a{{}_1+}b".to_owned()];
    for _ in 0..support::TRIPS {
        let last = grown.last().unwrap();
        grown.push(format!("\\mathord{{{last}}}"));
    }
    let grown = Trace {
        outputs: grown,
        failure: None,
    };
    assert_eq!(
        fault(via, &grown).as_deref(),
        Some("the output grows on every trip")
    );
    assert_eq!(
        fault(via, &trace(&["x", "a", "bb", "a", "bb", "a"])).as_deref(),
        Some("the outputs cycle with period 2")
    );
    let mut failed = trace(&["x", "y"]);
    failed.failure = Some((2, "refused".to_owned()));
    assert!(fault(via, &failed).is_some());
}

#[test]
fn writer_faults_are_not_refusals() {
    let config = Config::default();
    for message in [
        "invalid MathML UTF-8: example",
        "MathML output contained invalid UTF-8: example",
        "unknown writer error",
    ] {
        let error = Error::Unsupported(message.into());
        for format in [
            Format::MathML,
            Format::Mtef,
            Format::Omml,
            Format::UnicodeMath,
        ] {
            assert!(
                !support::refused("x", format, &config, &error),
                "{format:?}: {error}"
            );
        }
    }
    let error = Error::mtef_write("unreadable output".into());
    assert!(!support::refused("x", Format::Mtef, &config, &error));
}

#[test]
fn first_conversion_skips_unreadable_input_and_documented_limits() {
    let strict = Config::default();
    let short = strict.with_max_output_bytes(Some(1));
    for route in [Route::Via(Format::MathML), Route::Within(Format::MathML)] {
        assert!(trips(r"\frac{a", route, &strict).is_none());
        assert!(trips("x", route, &short).is_none());
    }
    let error = Error::latex_parse("unexpected parse failure".into(), None);
    assert!(!support::refused("x", Format::MathML, &strict, &error));
}

#[test]
fn only_known_mtef_constructs_refuse_the_first_write() {
    let strict = Config::default();
    let lenient = Config::default().with_strictness(Strictness::Lenient);
    let matrix = format!(r"\begin{{matrix}}{}x\end{{matrix}}", "x&".repeat(255));
    for input in [r"\char130", "🙂", "𝔸", &matrix] {
        mathema::from_latex_with(input, &strict).unwrap();
        let error = convert_with(input, Format::LaTeX, Format::Mtef, &strict).unwrap_err();
        assert!(matches!(error, Error::Unsupported(_)), "{error}");
        assert!(!support::refused(input, Format::MathML, &strict, &error));
        assert_eq!(
            support::refused(input, Format::Mtef, &lenient, &error),
            input == matrix
        );
        for route in [Route::Via(Format::Mtef), Route::Within(Format::Mtef)] {
            assert!(trips(input, route, &strict).is_none(), "{route:?}: {error}");
        }
    }
}

/// Found by fuzzing: nested `\SIrange` and `\qtylist` read leniently as a
/// tree of 81,910 nodes. Inlining its rows would overflow one list.
/// Refuse the first write, before the round trip has started.
#[test]
fn unicode_math_refuses_an_unrepresentable_list_on_the_first_write() {
    let input = r"tef\dv\d0eL?dvdd?2\SIrange{1}{2}{\SIrange{1}{2}{\SIrange{1}{2}{\SIrange{1}{2}{\SIrange{1}{2}{\rm\rm\rm\rm\rm\Rm\rm\rm\rm\rm\rm\rm\rm\rm\rm\r7;;8{\qtylist{1;2;3;4;5;6;7;8}{\qtylist{1;2;3;4;5;6;7;8}{\metre\\cellcolore\metre\metre\metre\metre\metre\metre\metre\metre\}etre\metre\me;8}{\metre\\cellcolore\metre\metre\metre\metre\mevzatlor{\kolor {}kolo{ss{}kolo{sor 666}}}}}}}}}}}}}}}}}|}}}}\in}}}}}}}}}}}}}}}}}}}}}v,\dv(\AXC{d}}}}}}}}}}6666666666666rm66666666666666666666\rm\rm\r{\sqrt{\sqrt{\s6}ze(\A\\P\XC\";
    let lenient = Config::default().with_strictness(Strictness::Lenient);
    assert!(mathema::from_latex_with(input, &Config::default()).is_err());
    let error = convert_with(input, Format::LaTeX, Format::UnicodeMath, &lenient)
        .expect_err("no safe group for the flattened list");
    assert!(
        matches!(
            error,
            Error::LimitExceeded {
                kind: LimitKind::ListLength,
                ..
            }
        ),
        "{error}"
    );
    assert!(trips(input, Route::Via(Format::UnicodeMath), &lenient).is_none());
}

/// A route may change its output until the trip it settles by. A size limit
/// reached before then is no growth: `prescript-word.tex` repeated is
/// written longer on trip 2 than on trip 1 and settles at trip 3, but at 120
/// copies under a node limit of 1,000 the read-back of trip 2 is over the
/// limit. That is a size limit of a large tree, so the route is skipped,
/// not reported as growing on every trip.
#[test]
fn size_limit_before_settling_is_no_growth() {
    // `fuzz/seeds/latex/prescript-word.tex`, which the package leaves out.
    let seed = "\\text{\\verb\u{1}}$'\\va";
    let small = Config::default().with_max_nodes(Some(1_000));
    let route = Route::Via(Format::Omml);
    let input = vec![seed; 120].join(" ");
    let config = config_for(&input, small);
    assert!(
        trips(&input, route, &config).is_none(),
        "{:?}",
        trips(&input, route, &config).and_then(|trace| fault(route, &trace))
    );
    // The same shape within the limit settles at trip 3.
    let input = [seed; 10].join(" ");
    let trace = trips(&input, route, &config_for(&input, small)).expect("converted");
    assert_eq!(settled_at(&trace.outputs), Some(3), "{trace:?}");
    assert!(fault(route, &trace).is_none());
}

/// An operator is of one class on every read, so it and the function beside
/// it are marked the same every time: where XML cannot carry its text, and
/// where its class is not that of its text.
#[test]
fn functions_beside_operators_of_any_text_are_marked_alike() {
    const PARTS: [&str; 12] = [
        "\u{B}", "\u{C}", "\u{1}", "+", "&gt;", "(", ")", ",", "\u{222B}", "\u{2248}", "\u{22D2}",
        " ",
    ];
    // Plain MathML of the first and the last two settles at once.
    const ATTRIBUTES: [&str; 7] = [
        "",
        " separator=\"true\"",
        " largeop=\"true\"",
        " data-mjx-texclass=\"REL\"",
        " data-mjx-texclass=\"ORD\"",
        " data-mjx-texclass=\"OP\"",
        " data-mathema-operator=\"name\"",
    ];
    let plain = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    let intent = plain.with_function_intent(true);
    let write = |source: &str, config: &mathema::Config| {
        let read = mathema::from_mathml_with(source, config).unwrap();
        read.to_mathml().unwrap()
    };
    let function =
        "<mi style=\"margin-inline-end:0.1667em\" data-mathema-operator=\"name\">foo</mi>";
    let (mut marked, mut unsettled) = (0, Vec::new());
    for len in 0..=2_u32 {
        for mut code in 0..PARTS.len().pow(len) {
            let mut text = String::new();
            for _ in 0..len {
                text.push_str(PARTS[code % PARTS.len()]);
                code /= PARTS.len();
            }
            for (at, attribute) in ATTRIBUTES.iter().enumerate() {
                let operator = format!("<mo{attribute}>{text}</mo>");
                for source in [
                    format!("<math><mrow>{function}<mi>x</mi>{operator}</mrow></math>"),
                    format!("<math><mrow>{operator}{function}<mi>x</mi></mrow></math>"),
                ] {
                    let once = write(&source, &plain);
                    let settles = write(&once, &plain) == once;
                    let first = write(&source, &intent);
                    let second = write(&first, &intent);
                    marked += usize::from(first.contains("intent="));
                    let must_settle = matches!(at, 0 | 5..);
                    if must_settle && !settles || settles && second != first {
                        unsettled.push((source, settles, first, second));
                    }
                }
            }
        }
    }
    assert!(marked > 100, "{marked}");
    let few = &unsettled[..unsettled.len().min(8)];
    assert!(unsettled.is_empty(), "{}: {few:#?}", unsettled.len());
}
