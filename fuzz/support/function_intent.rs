//! `Config::function_intent`: MathML written with it reads back as MathML
//! written without it does, and writing that again marks the same.

use mathema::Config;
use mathema::ast::compact::CompactExpr;
use mathema::reader::Reader;
use mathema::reader::mathml::MathmlReader;
use mathema::writer::Writer;
use mathema::writer::mathml::MathmlWriter;

/// Write `expr` with and without the option, through both writers, and read
/// both back: the marked MathML must read back wherever the plain MathML
/// does, as the same tree, and where writing the plain MathML's tree again
/// gives the plain MathML, writing the marked MathML's tree again with the
/// option gives the marked MathML.
pub fn check(expr: &CompactExpr, config: &Config) {
    let marked_config = config.with_function_intent(true);
    let _ = MathmlWriter::write(&expr.to_math_expr().unwrap(), &marked_config);
    let (Ok(plain), Ok(marked)) = (
        MathmlWriter::write_compact(expr, config),
        MathmlWriter::write_compact(expr, &marked_config),
    ) else {
        return;
    };
    if plain == marked {
        return;
    }
    assert!(
        marked.contains("intent=\"$f:function($x)\""),
        "changed without an application:\n{plain}\n{marked}"
    );
    let Ok(from_plain) = MathmlReader::parse_compact(&plain, config) else {
        return;
    };
    let from_marked = match MathmlReader::parse_compact(&marked, config) {
        Ok(read) => read,
        Err(error) => {
            panic!("marked MathML does not read: {error}\nplain:  {plain}\nmarked: {marked}")
        },
    };
    let (plain_nodes, marked_nodes) = (
        from_plain.expr.to_math_expr().unwrap().into_nodes(),
        from_marked.expr.to_math_expr().unwrap().into_nodes(),
    );
    assert_eq!(
        plain_nodes, marked_nodes,
        "marked MathML reads differently.\nplain:  {plain}\nmarked: {marked}"
    );
    if MathmlWriter::write_compact(&from_plain.expr, config)
        .ok()
        .as_ref()
        == Some(&plain)
    {
        let again = MathmlWriter::write_compact(&from_marked.expr, &marked_config);
        assert_eq!(
            again.as_ref().ok(),
            Some(&marked),
            "a second marked write differs.\nplain:  {plain}"
        );
    }
}
