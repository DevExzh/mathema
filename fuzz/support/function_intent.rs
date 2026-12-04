//! `Config::function_intent`: MathML written with it reads back as MathML
//! written without it does.

use mathema::Config;
use mathema::ast::compact::CompactExpr;
use mathema::reader::Reader;
use mathema::reader::mathml::MathmlReader;
use mathema::writer::Writer;
use mathema::writer::mathml::MathmlWriter;

/// Write `expr` with and without the option, through both writers, and read
/// both back: the marked MathML must give the tree the plain MathML gives.
/// An application adds a level of nesting, so only the marked MathML may
/// exceed the reader's nesting limit.
pub fn check(expr: &CompactExpr, config: &Config) {
    let marked_config = config.with_function_intent(true);
    let _ = MathmlWriter::write(&expr.to_math_expr(), &marked_config);
    let (Ok(plain), Ok(marked)) = (
        MathmlWriter::write_compact(expr, config),
        MathmlWriter::write_compact(expr, &marked_config),
    ) else {
        return;
    };
    if plain == marked {
        return;
    }
    assert!(marked.contains("intent=\"$f:function($x)\""), "changed without an application:\n{plain}\n{marked}");
    let Ok(from_plain) = MathmlReader::parse_compact(&plain, config) else {
        return;
    };
    let from_marked = match MathmlReader::parse_compact(&marked, config) {
        Ok(read) => read,
        Err(error) if error.to_string().contains("maximum nesting depth") => return,
        Err(error) => panic!("marked MathML does not read: {error}\nplain:  {plain}\nmarked: {marked}"),
    };
    let (plain_nodes, marked_nodes) = (
        from_plain.expr.to_math_expr().nodes,
        from_marked.expr.to_math_expr().nodes,
    );
    assert_eq!(plain_nodes, marked_nodes, "marked MathML reads differently.\nplain:  {plain}\nmarked: {marked}");
}
