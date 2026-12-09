//! Resource bounds of the UnicodeMath reader on hostile input: parsing takes
//! time roughly linear in the input, and every resource limit is reported as
//! a typed error rather than exhausting memory or the stack.

use std::time::{Duration, Instant};

use mathema::error::{Config, Strictness};
use mathema::reader::Reader;
use mathema::reader::unicode_math::UnicodeMathReader;
use mathema::{Error, Format, LimitKind, convert};

/// Generous bound for a few megabytes of hostile input in an unoptimized
/// build; quadratic behaviour takes minutes. (Exact work bounds are unit
/// tests of the parser, which counts its steps.)
const LARGE_INPUT_BUDGET: Duration = Duration::from_secs(20);

#[test]
fn large_hostile_inputs_parse_within_budget() {
    let nested_matrices = "\u{25A0}(".repeat(126);
    let cases = [
        format!("{nested_matrices}{}", "#".repeat(1 << 20)),
        format!("{nested_matrices}{}", ". ".repeat(1 << 19)),
        format!("\u{25A0}({}", ".".repeat(1 << 20)),
        format!(
            "\u{25A0}({})",
            format!("{}#", "x\u{2211}^(n(ln".repeat(12)).repeat(5_000)
        ),
        "\u{221A}(a+".repeat(200_000),
        "(a_i+b^2)/c ".repeat(50_000),
    ];
    for input in &cases {
        for strictness in [Strictness::Strict, Strictness::Lenient] {
            let config = Config::default().with_strictness(strictness);
            let start = Instant::now();
            let result = UnicodeMathReader::parse(input, &config);
            let elapsed = start.elapsed();
            assert!(
                elapsed < LARGE_INPUT_BUDGET,
                "{strictness:?}, {} bytes starting {:?}: {elapsed:?}",
                input.len(),
                input.chars().take(8).collect::<String>()
            );
            assert!(
                matches!(
                    result,
                    Ok(_) | Err(Error::UnicodeMathParse { .. } | Error::LimitExceeded { .. })
                ),
                "{result:?}"
            );
        }
    }
}

#[test]
fn node_limit_is_enforced() {
    let input = "x+".repeat(200);
    for strictness in [Strictness::Strict, Strictness::Lenient] {
        let config = Config::default()
            .with_strictness(strictness)
            .with_max_nodes(Some(50));
        assert!(
            matches!(
                UnicodeMathReader::parse(&input, &config),
                Err(Error::LimitExceeded {
                    kind: LimitKind::Nodes,
                    limit: 50,
                    ..
                })
            ),
            "{strictness:?}"
        );
    }
    assert!(UnicodeMathReader::parse(&input, &Config::default()).is_ok());
    let unlimited = Config::default().with_max_nodes(None);
    assert!(UnicodeMathReader::parse(&input, &unlimited).is_ok());
}

#[test]
fn nodes_of_failed_alternatives_count_towards_the_node_limit() {
    // Each `(xxxxxxxx#` is parsed, fails at `#` and is then read again in
    // the matrix cell (Lenient mode skips the `(` and the `#`); the discarded
    // nodes still count.
    let input = format!("\u{25A0}({})", "(xxxxxxxx#".repeat(1_000));
    let config = Config::default()
        .with_strictness(Strictness::Lenient)
        .with_max_nodes(Some(10_000));
    assert!(matches!(
        UnicodeMathReader::parse(&input, &config),
        Err(Error::LimitExceeded {
            kind: LimitKind::Nodes,
            limit: 10_000,
            ..
        })
    ));
}

fn nested_parens(depth: usize) -> String {
    format!("{}x{}", "(".repeat(depth), ")".repeat(depth))
}

#[test]
fn depth_limit_follows_the_config() {
    let config = Config::default().with_max_depth(10);
    assert!(UnicodeMathReader::parse(&nested_parens(10), &config).is_ok());
    for strictness in [Strictness::Strict, Strictness::Lenient] {
        assert!(matches!(
            UnicodeMathReader::parse(&nested_parens(11), &config.with_strictness(strictness)),
            Err(Error::LimitExceeded {
                kind: LimitKind::Depth,
                limit: 10,
                ..
            })
        ));
    }
    // The reader accepts exactly the nesting the AST depth check accepts.
    assert!(convert(&nested_parens(128), Format::UnicodeMath, Format::MathML).is_ok());
    assert!(matches!(
        convert(&nested_parens(129), Format::UnicodeMath, Format::MathML),
        Err(Error::LimitExceeded {
            kind: LimitKind::Depth,
            ..
        })
    ));
    // LaTeX is written only as deep as its reader reads it back: each
    // `\left( … \right)` is a level below the list it is in.
    assert!(convert(&nested_parens(127), Format::UnicodeMath, Format::LaTeX).is_ok());
    let error = convert(&nested_parens(128), Format::UnicodeMath, Format::LaTeX).unwrap_err();
    assert!(
        matches!(
            error,
            Error::LimitExceeded {
                kind: LimitKind::OutputDepth,
                limit: 128,
                ..
            }
        ),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("LaTeX output would nest deeper"),
        "{error}"
    );
}

#[test]
fn deep_nesting_is_refused_without_exhausting_the_stack() {
    let config = Config::default();
    for input in [
        // Box and phantom operators nest without brackets.
        "\u{25AD}".repeat(1_000_000),
        "\u{27E1}".repeat(1_000_000),
        "\u{221A}(".repeat(500_000),
        "x^(".repeat(500_000),
        "[".repeat(1_000_000),
        // A parenthesized denominator is a group like any other.
        "1/(".repeat(500_000),
        // Chains the parser reads in a loop still build a tree as deep as
        // they are long.
        format!("{}x", "1/".repeat(200_000)),
        format!("x{}", "1/(x)".repeat(200_000)),
        format!("{}b", "a\u{00A6}".repeat(200_000)),
        format!("x{}", "\u{0302}".repeat(200_000)),
        format!("x{}", "\u{252C}\u{2192}".repeat(200_000)),
    ] {
        let start = Instant::now();
        let built = mathema::from_unicode_math_with(&input, &config);
        assert!(
            matches!(
                built,
                Err(Error::LimitExceeded {
                    kind: LimitKind::Depth,
                    ..
                })
            ),
            "{:?}",
            built.map(|r| r.to_mathml())
        );
        let result = UnicodeMathReader::parse(&input, &config);
        assert!(
            matches!(
                result,
                Err(Error::LimitExceeded {
                    kind: LimitKind::Depth,
                    ..
                })
            ),
            "{:?}",
            result.map(|r| r.expr.nodes.len())
        );
        assert!(start.elapsed() < LARGE_INPUT_BUDGET);
    }
}

#[test]
fn chains_nest_to_the_same_depth_limit() {
    // Each step of a chain is a level of the tree, the same level a
    // parenthesis is: the reader accepts one as long as it accepts as many
    // parentheses, and refuses one step more.
    let deepest = (1..=200)
        .take_while(|&depth| {
            convert(&nested_parens(depth), Format::UnicodeMath, Format::MathML).is_ok()
        })
        .last()
        .unwrap();
    for (name, chain) in [
        (
            "1/(",
            (|n| format!("{}x{}", "1/(".repeat(n), ")".repeat(n))) as fn(usize) -> String,
        ),
        ("x̂̂…", |n| format!("x{}", "\u{0302}".repeat(n))),
        ("1/1/…", |n| format!("{}x", "1/".repeat(n))),
    ] {
        let accepted = (1..=200)
            .take_while(|&depth| {
                UnicodeMathReader::parse(&chain(depth), &Config::default()).is_ok()
            })
            .last()
            .unwrap();
        assert!(accepted < 200, "{name}: no limit");
        assert!(
            accepted <= deepest,
            "{name}: {accepted} levels against {deepest}"
        );
        for input in [chain(accepted + 1), chain(1_000)] {
            assert!(
                matches!(
                    mathema::from_unicode_math(&input),
                    Err(Error::LimitExceeded {
                        kind: LimitKind::Depth,
                        ..
                    })
                ),
                "{name}"
            );
        }
    }
}
