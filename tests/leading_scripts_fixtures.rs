use mathema::reader::mtef::MtefReader;
use mathema::writer::mtef::MtefWriter;
use mathema::{
    CompactExpr, Config, MathExpr, MtefWriteOptions, from_mtef_bytes, from_unicode_math,
};

#[path = "support/prescripts.rs"]
mod prescripts;
use prescripts::bases;

fn fixtures() -> impl Iterator<Item = (&'static str, Vec<u8>)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mtef-writer");
    [
        "upstream-v5-leading-scripts.bin",
        "upstream-v5-leading-scripts-sums.bin",
        "upstream-v5-leading-space-script.bin",
    ]
    .into_iter()
    .map(move |name| (name, std::fs::read(dir.join(name)).unwrap()))
}

/// Read without normalization, which keeps leading scripts on their base.
fn raw(data: &[u8]) -> MathExpr {
    MtefReader::parse_bytes(data, &Config::default())
        .unwrap()
        .expr
}

fn leading_script_count(data: &[u8]) -> usize {
    // TMPL, options 0, tmSUB/tmSUP/tmSUBSUP, tvSU_PRECEDES.
    data.windows(4)
        .filter(|w| w[0] == 3 && w[1] == 0 && (27..=29).contains(&w[2]) && w[3] == 1)
        .count()
}

#[test]
fn leading_scripts_keep_their_base_and_variation() {
    for (name, original) in fixtures() {
        let before = raw(&original);
        let compact = CompactExpr::from_math_expr(&before).unwrap();
        let written =
            MtefWriter::write_bytes(&compact, &Config::default(), &MtefWriteOptions::default())
                .unwrap();
        // The same meaning: every leading script still precedes the same base.
        assert_eq!(raw(&written), before, "{name}");
        assert_eq!(
            leading_script_count(&written),
            leading_script_count(&original),
            "{name}"
        );
        assert!(leading_script_count(&written) >= 4, "{name}");
    }
}

/// MathType's own leading scripts survive `from_mtef_bytes` and are written
/// back with tvSU_PRECEDES.
#[test]
fn mtef_leading_scripts_survive_read_and_write() {
    for (name, original) in fixtures() {
        let result = from_mtef_bytes(&original).unwrap();
        let expected = bases(&result.expr());
        assert_eq!(expected.len(), leading_script_count(&original), "{name}");
        let options = MtefWriteOptions::from_info(result.mtef_info().unwrap());
        let written = result.to_mtef_bytes(&options).unwrap();
        assert_eq!(
            leading_script_count(&written),
            leading_script_count(&original),
            "{name}"
        );
        let back = from_mtef_bytes(&written).unwrap();
        assert_eq!(bases(&back.expr()), expected, "{name}");
        assert_eq!(back.expr(), result.expr(), "{name}");
        // And through UnicodeMath (`(_b^a)c`); the other files use notation
        // the UnicodeMath reader does not read back (primes as `^'`).
        if name != "upstream-v5-leading-scripts.bin" {
            continue;
        }
        let unicode = result.to_unicode_math().unwrap();
        let reread = from_unicode_math(&unicode).unwrap();
        let mut compact = reread.compact_expr().clone();
        mathema::ast::normalize::normalize_compact_expr(&mut compact).unwrap();
        assert_eq!(
            bases(&compact.to_math_expr().unwrap()).len(),
            expected.len(),
            "{name}: {unicode}"
        );
    }
}
