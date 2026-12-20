#![no_main]
//! OMML → OMML must be a fixed point after one pass, on two routes.
//!
//! [`mathema::convert`] drops what pure OMML does not write (font sizes and
//! colors) before it normalizes, so its first output must be stable for every input.
//!
//! The other route normalizes what was read and gives it to the public writer,
//! which writes the tree it is given. A font size or a color that it does not
//! write keeps runs of that tree apart that normalization joins once they have
//! been written: for an input with sizes or colors the second output must be
//! stable there, for any other the first.
//!
//! What is written draws the characters of what was read.
//!
//! What was written from a large tree can be over a size limit that what was
//! read is not (the input bytes, the nodes): that refuses it, any other error
//! is a failure.
use libfuzzer_sys::fuzz_target;
use mathema::ast::MathNode;
use mathema::ast::compact::CompactExpr;
use mathema::ast::normalize::normalize_compact_expr;
use mathema::ast::visit::{MutVisitor, Visitor, Walk, walk_node, walk_node_mut};
use mathema::reader::Reader;
use mathema::reader::omml::OmmlReader;
use mathema::writer::Writer;
use mathema::writer::mathml::MathmlWriter;
use mathema::writer::omml::OmmlWriter;
use mathema::{Format, convert_with};

#[path = "../support/limits.rs"]
mod limits;

/// Whether the tree has sizes or colors, which pure OMML does not write.
fn has_unwritten(expr: &CompactExpr) -> bool {
    struct Finder(bool);
    impl Visitor for Finder {
        fn visit_node(&mut self, node: &MathNode, walk: Walk<'_>) {
            self.0 |= matches!(node, MathNode::Color { .. });
            if !self.0 {
                walk_node(self, node, walk);
            }
        }
    }
    let mut finder = Finder(expr.arena.has_attrs());
    if !finder.0 {
        finder.visit_expr(&expr.to_math_expr().unwrap()).unwrap();
    }
    finder.0
}

/// Parse → normalize → write, and how many nodes were read. `None` when the
/// input is refused.
fn pass(input: &str) -> Option<(String, bool, usize)> {
    let config = limits::config();
    let mut read = OmmlReader::parse_compact(input, &config).ok()?;
    let nodes = read.expr.arena.node_count();
    let unwritten = has_unwritten(&read.expr);
    normalize_compact_expr(&mut read.expr).ok()?;
    let written = OmmlWriter::write_compact(&read.expr, &config).ok()?;
    Some((written, unwritten, nodes))
}

/// How many nodes reading `input` gives, or none when it is refused.
fn first_nodes(input: &str) -> usize {
    OmmlReader::parse_compact(input, &limits::config())
        .map_or(0, |read| read.expr.arena.node_count())
}

/// [`pass`] over an output, which must be possible; `None` when the output
/// of a first read of `first_nodes` nodes is over a size limit.
fn again(input: &str, written: &str, first_nodes: usize) -> Option<String> {
    let config = limits::config();
    let mut read = match OmmlReader::parse_compact(written, &config) {
        Ok(read) => read,
        Err(e) if limits::over_size_limit(&e, first_nodes) => return None,
        Err(e) => panic!(
            "round-trip failed: the output could not be re-parsed: {e}\n\
             input:  {input:?}\n\
             write:  {written:?}"
        ),
    };
    if let Err(e) = normalize_compact_expr(&mut read.expr) {
        if limits::over_size_limit(&e, first_nodes) {
            return None;
        }
        panic!(
            "round-trip failed: the output could not be normalized: {e}\n\
             input:  {input:?}\n\
             write:  {written:?}"
        );
    }
    let Ok(next) = OmmlWriter::write_compact(&read.expr, &config) else {
        panic!(
            "round-trip failed: the output could not be written again.\n\
             input:  {input:?}\n\
             write:  {written:?}"
        );
    };
    Some(next)
}

/// The characters a tree draws, in no order: scripts and limits are written
/// in an order of their own.
fn drawn(expr: &CompactExpr) -> Option<Vec<char>> {
    let mathml = MathmlWriter::write_compact(expr, &limits::config()).ok()?;
    let mut inside_tag = false;
    let mut characters: Vec<char> = mathml
        .chars()
        .filter(|&ch| {
            let text = !inside_tag && ch != '<';
            inside_tag = ch == '<' || inside_tag && ch != '>';
            // (Invisible operators draw nothing, nor does U+200B, which is also
            // what an empty argument is written as, and then read as none.)
            text && !ch.is_whitespace() && !matches!(ch, '\u{200B}' | '\u{2061}'..='\u{2064}')
        })
        .collect();
    characters.sort_unstable();
    Some(characters)
}

/// Whether the tree has a function application. The writer knows one by its
/// place in a list, which a color around it changes.
fn applies_function(expr: &CompactExpr) -> bool {
    struct Finder(bool);
    impl Visitor for Finder {
        fn visit_node(&mut self, node: &MathNode, walk: Walk<'_>) {
            self.0 |= matches!(node, MathNode::Symbol(_, text) if text.contains('\u{2061}'));
            if !self.0 {
                walk_node(self, node, walk);
            }
        }
    }
    let mut finder = Finder(false);
    finder.visit_expr(&expr.to_math_expr().unwrap()).unwrap();
    finder.0
}

/// A color changes nothing of what is written: a tree is written as it is with
/// each color replaced by what it colors.
fn colors_are_content(read: &CompactExpr, written: &str) {
    struct Uncolor;
    impl MutVisitor for Uncolor {
        fn visit_node_mut(&mut self, node: &mut MathNode, walk: Walk<'_>) {
            while let MathNode::Color { content, .. } = node {
                let content = std::mem::replace(&mut **content, MathNode::Row(Vec::new()));
                *node = content;
            }
            walk_node_mut(self, node, walk);
        }
    }
    let mut plain = read.to_math_expr().unwrap();
    Uncolor.visit_expr_mut(&mut plain).unwrap();
    assert_eq!(
        OmmlWriter::write(&plain, &limits::config()).ok().as_deref(),
        Some(written),
        "colors change what is written: {read:?}"
    );
}

/// What is written without a loss (but of sizes, colors and fonts of text)
/// draws what was read.
fn keeps_text(input: &str) {
    let config = limits::config();
    let Ok(read) = OmmlReader::parse_compact(input, &config) else {
        return;
    };
    let (Ok((written, lost)), Ok(converted)) = (
        OmmlWriter::write_compact_with_diagnostics(&read.expr, &config),
        convert_with(input, Format::Omml, Format::Omml, &config),
    ) else {
        return;
    };
    if has_unwritten(&read.expr) && !applies_function(&read.expr) {
        colors_are_content(&read.expr, &written);
    }
    if !lost
        .iter()
        .all(|d| d.message.contains("host run properties") || d.message.contains("font sizes"))
    {
        return;
    }
    for written in [written, converted] {
        let again = match OmmlReader::parse_compact(&written, &config) {
            Ok(again) => again,
            Err(e) if limits::over_size_limit(&e, read.expr.arena.node_count()) => return,
            Err(e) => panic!(
                "the output could not be re-parsed: {e}\ninput: {input:?}\nwrite: {written:?}"
            ),
        };
        assert_eq!(
            drawn(&read.expr),
            drawn(&again.expr),
            "the output draws other characters.\ninput: {input:?}\nwrite: {written:?}"
        );
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };

    keeps_text(input);

    // The route that writes the normalized tree.
    if let Some((first, unwritten, nodes)) = pass(input)
        && let Some(second) = again(input, &first, nodes)
    {
        if unwritten {
            if let Some(third) = again(input, &second, nodes) {
                assert_eq!(
                    second, third,
                    "OMML round-trip does not settle.\n\
                     input:  {input:?}\n\
                     write1: {first:?}\n\
                     write2: {second:?}\n\
                     write3: {third:?}"
                );
            }
        } else {
            assert_eq!(
                first, second,
                "OMML round-trip not idempotent.\n\
                 input:  {input:?}\n\
                 write1: {first:?}\n\
                 write2: {second:?}"
            );
        }
    }

    // The route that drops first.
    let config = limits::config();
    if let Ok(first) = convert_with(input, Format::Omml, Format::Omml, &config) {
        let second = match convert_with(&first, Format::Omml, Format::Omml, &config) {
            Ok(second) => second,
            Err(e) if limits::over_size_limit(&e, first_nodes(input)) => return,
            Err(e) => panic!(
                "conversion failed: the output could not be converted again: {e}\n\
                 input:  {input:?}\n\
                 write1: {first:?}"
            ),
        };
        assert_eq!(
            first, second,
            "OMML conversion not idempotent.\n\
             input:  {input:?}\n\
             write1: {first:?}\n\
             write2: {second:?}"
        );
    }
});
