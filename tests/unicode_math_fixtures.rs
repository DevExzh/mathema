use std::path::PathBuf;
use std::time::{Duration, Instant};

use mathema::error::{Config, Strictness};
use mathema::reader::Reader;
use mathema::reader::unicode_math::UnicodeMathReader;
use mathema::writer::Writer;
use mathema::writer::unicode_math::UnicodeMathWriter;
use mathema::{Error, LimitKind};

/// Generous bound for one small input, even in an unoptimized build.
const SMALL_INPUT_BUDGET: Duration = Duration::from_secs(1);

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unicode_math")
}

/// Fuzzer inputs whose element nesting exceeds the default depth limit.
const DEPTH_LIMITED: &[&str] = &[
    "slow-unit-0a069a80.txt",
    "slow-unit-7591f1e9.txt",
    "slow-unit-d77302f7.txt",
    "slow-unit-f3897dd3.txt",
];

#[test]
fn fuzzer_inputs_parse_quickly_with_a_typed_result() {
    let mut names: Vec<String> = std::fs::read_dir(fixture_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".txt"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 17, "{names:?}");
    for name in &names {
        let bytes = std::fs::read(fixture_dir().join(name)).unwrap();
        let input = std::str::from_utf8(&bytes).unwrap();
        for strictness in [Strictness::Strict, Strictness::Lenient] {
            let config = Config::default().with_strictness(strictness);
            let start = Instant::now();
            let result = UnicodeMathReader::parse(input, &config);
            // The fuzz target writes every parsed expression back.
            if let Ok(parsed) = &result {
                let _ = UnicodeMathWriter::write(&parsed.expr, &config);
            }
            let elapsed = start.elapsed();
            assert!(
                elapsed < SMALL_INPUT_BUDGET,
                "{name} ({strictness:?}) took {elapsed:?}"
            );
            if DEPTH_LIMITED.contains(&name.as_str()) {
                assert!(
                    matches!(
                        result,
                        Err(Error::LimitExceeded {
                            kind: LimitKind::Depth,
                            limit: 128,
                            ..
                        })
                    ),
                    "{name} ({strictness:?}): {result:?}"
                );
            } else {
                assert!(result.is_ok(), "{name} ({strictness:?}): {result:?}");
            }
        }
    }
}
