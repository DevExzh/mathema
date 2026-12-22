mod lists;

use lists::OperandKind;
use smallvec::SmallVec;

use crate::ast::arena::AstArena;
use crate::ast::compact::{CompactExpr, CompactNode, NodeId};
use crate::ast::style::MathStyle;
use crate::ast::visit::trusted::{CompactVisitor, walk_compact_node};
use crate::ast::*;
use crate::error::{Config, Diagnostic, DiagnosticKind, Result};
use crate::reader::unicode_math::is_unwritten_control;
use crate::writer::Writer as MathWriter;
use crate::writer::limits::OutputLimits;

trait UnicodeSink: std::ops::Deref<Target = str> {
    fn push(&mut self, value: char);
    fn push_str(&mut self, value: &str);
    fn insert(&mut self, at: usize, value: char);
    fn insert_str(&mut self, at: usize, value: &str);
    fn truncate(&mut self, at: usize);
    fn replace_range(&mut self, range: std::ops::Range<usize>, value: &str);
    fn repeat_char(&mut self, value: char, count: usize);
    fn stopped(&self) -> bool;
    /// What is found once about the compact expression being written, if
    /// this is its output.
    fn written_expression(&mut self) -> Option<&mut WrittenExpression> {
        None
    }
    /// Note that quoted text was opened (see [`open_quote`]).
    fn opened_quote(&mut self) {}
    /// The operand just written has a list of its own. Scratch strings
    /// are counted when they reach the final sink.
    fn closed(&mut self, _start: usize, _kind: OperandKind) {}
    /// Push `open` and return where its operand starts.
    fn open_list(&mut self, open: char) -> usize {
        let start = self.len();
        self.push(open);
        start
    }
    /// Push `close`, which ends the operand at `start` (see [`Self::closed`]).
    /// One call, so tracking costs no more calls than the two pushes.
    fn close_list(&mut self, close: char, start: usize, kind: OperandKind) {
        self.push(close);
        self.closed(start, kind);
    }
    /// An operator name may itself contain delimiters or matrix separators.
    fn verbatim_syntax(&mut self) {}
    fn table(&mut self, _start: usize, _rows: usize, _widest: usize) {}
    /// Note that a combining mark was written between null sides after a
    /// character that starts text (see [`join_text_marks`]).
    fn wrote_text_mark(&mut self) {}
    /// The number the reader reads across `at`, which is written right
    /// after what is before it ([`number_across`]).
    fn number_across(&mut self, at: usize) -> Option<usize> {
        number_across(&self[..at], &self[at..])
    }
}

impl UnicodeSink for String {
    fn push(&mut self, value: char) {
        String::push(self, value);
    }
    fn push_str(&mut self, value: &str) {
        String::push_str(self, value);
    }
    fn insert(&mut self, at: usize, value: char) {
        String::insert(self, at, value);
    }
    fn insert_str(&mut self, at: usize, value: &str) {
        String::insert_str(self, at, value);
    }
    fn truncate(&mut self, at: usize) {
        String::truncate(self, at);
    }
    fn replace_range(&mut self, range: std::ops::Range<usize>, value: &str) {
        String::replace_range(self, range, value);
    }
    fn repeat_char(&mut self, value: char, count: usize) {
        self.extend(std::iter::repeat_n(value, count));
    }
    fn stopped(&self) -> bool {
        false
    }
}

use super::buffer::OutputBuffer;

/// The output of a write, with what is found once about its expression.
struct UnicodeOutput<'a> {
    buffer: &'a mut OutputBuffer,
    /// The compact expression written, if any.
    expression: Option<WrittenExpression>,
    /// The passes over the whole output it needs once written: whether
    /// quoted text was opened ([`QUOTED`], see [`open_quote`]) and whether a
    /// combining mark follows text between null sides ([`TEXT_MARKS`], see
    /// [`join_text_marks`]).
    passes: u8,
    /// The runs of points and of backslashes last found, for
    /// [`UnicodeSink::number_across`].
    runs: [ByteRun; 2],
    /// Owned by the caller, so the writer never moves it.
    lists: &'a mut lists::Lists,
}

/// A run of one byte found in the output, which ends at `end` and starts at
/// `start` (after a different byte): a run as long as it is written is
/// scanned once, not again for each byte added to it.
#[derive(Clone, Copy, Default)]
struct ByteRun {
    start: usize,
    end: usize,
}

#[cfg(test)]
thread_local! {
    /// Bytes [`ByteRun::start`] has looked at on this thread.
    static BYTE_RUN_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl ByteRun {
    /// Where the run of `byte` that ends at `text[..end]` starts. The run
    /// last found is taken as it is where it reaches `end` or goes on to
    /// it: nothing before its end has changed since ([`Self::edited`]).
    fn start(&mut self, text: &str, end: usize, byte: u8) -> usize {
        if (self.start..=self.end).contains(&end) {
            return self.start;
        }
        // Back to the end of this run if it goes on to `end`.
        let floor = if end > self.end { self.end } else { 0 };
        let bytes = text.as_bytes();
        let mut start = end;
        while start > floor && bytes[start - 1] == byte {
            start -= 1;
        }
        #[cfg(test)]
        BYTE_RUN_STEPS.with(|steps| steps.set(steps.get() + end - start + 1));
        if start > floor || floor == 0 {
            self.start = start;
        }
        self.end = end;
        self.start
    }

    /// Note that the output changed from `at` on.
    fn edited(&mut self, at: usize) {
        if at < self.end {
            *self = Self::default();
        }
    }
}

/// A pass of [`UnicodeOutput::passes`]: [`quote_bare_text`].
const QUOTED: u8 = 1;
/// A pass of [`UnicodeOutput::passes`]: [`join_text_marks`].
const TEXT_MARKS: u8 = 2;

/// What a write finds once about the compact expression it writes.
struct WrittenExpression {
    roots: crate::ast::compact::NodeSpan,
    /// The depth the reader of the output allows.
    depth_limit: usize,
    /// How a script on nothing written in a group of its own takes a base,
    /// once one is written (see [`grouped_base`]): `None` until then, and
    /// `Some(None)` when its output is not surely read within the depth
    /// limit.
    base: Option<Option<GroupedBase>>,
}

/// How a script on nothing written in a group of its own (see
/// [`grouped_scripts`]) takes a base. Written as it is (`〖〗^m`), it would
/// lead what follows it (a prescript of `a` in `〖〗^ma`), so it always has
/// one of these.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupedBase {
    /// Two empty atoms (`〖\u{200B}\u{200B}〗^m`), spaced as an ordinary atom.
    EmptyAtoms,
    /// A group around the script (`〖〖〗^m〗`), one level shallower.
    Group,
}

impl<'a> UnicodeOutput<'a> {
    #[inline]
    fn new(
        buffer: &'a mut OutputBuffer,
        expression: Option<WrittenExpression>,
        lists: &'a mut lists::Lists,
    ) -> Self {
        Self {
            buffer,
            expression,
            passes: 0,
            runs: [ByteRun::default(); 2],
            lists,
        }
    }

    /// Quote bare text before quoted text, once all is written.
    #[inline]
    fn settle(self) {
        if self.passes != 0
            && !self.buffer.stopped()
            && let Some(at) = settle_passes(self.buffer, self.passes)
        {
            self.lists.edited(at);
        }
    }
}

impl std::ops::Deref for UnicodeOutput<'_> {
    type Target = str;
    fn deref(&self) -> &str {
        self.buffer
    }
}

/// C1 scalars start with 0xC2 in UTF-8. Accumulate the byte tests
/// without short-circuiting so the compiler can vectorize long spans.
fn may_have_control(text: &str) -> bool {
    text.bytes().fold(false, |found, byte| {
        found | matches!(byte, 0..=0x1f | 0x7f | 0xc2)
    })
}

impl UnicodeSink for UnicodeOutput<'_> {
    fn push(&mut self, value: char) {
        if !is_unwritten_control(value) {
            self.buffer.push(value);
        }
    }
    fn push_str(&mut self, value: &str) {
        // Filter before charging the output budget.
        if may_have_control(value) {
            for part in value.split(is_unwritten_control) {
                self.buffer.push_str(part);
            }
        } else {
            self.buffer.push_str(value);
        }
    }
    fn insert(&mut self, at: usize, value: char) {
        self.edited(at);
        self.buffer.insert_str(at, value.encode_utf8(&mut [0; 4]));
    }
    fn insert_str(&mut self, at: usize, value: &str) {
        self.edited(at);
        self.buffer.insert_str(at, value);
    }
    fn truncate(&mut self, at: usize) {
        self.edited(at);
        self.buffer.truncate(at);
    }
    fn replace_range(&mut self, range: std::ops::Range<usize>, value: &str) {
        self.edited(range.start);
        self.buffer.replace_range(range, value);
    }
    fn repeat_char(&mut self, value: char, count: usize) {
        UnicodeSink::repeat_char(&mut *self.buffer, value, count);
    }
    fn stopped(&self) -> bool {
        self.buffer.stopped()
    }
    fn written_expression(&mut self) -> Option<&mut WrittenExpression> {
        self.expression.as_mut()
    }
    fn closed(&mut self, start: usize, kind: OperandKind) {
        if !self.buffer.stopped() {
            self.lists.close(self.buffer, start, kind);
        }
    }
    #[inline]
    fn open_list(&mut self, open: char) -> usize {
        let start = self.buffer.len();
        self.buffer.push(open);
        start
    }
    #[inline]
    fn close_list(&mut self, close: char, start: usize, kind: OperandKind) {
        self.buffer.push(close);
        if !self.buffer.stopped() {
            self.lists.close(self.buffer, start, kind);
        }
    }
    fn verbatim_syntax(&mut self) {
        self.lists.verbatim_syntax = true;
    }
    fn table(&mut self, start: usize, rows: usize, widest: usize) {
        if !self.stopped() {
            self.lists.table(self.buffer, start, rows, widest);
        }
    }
    fn opened_quote(&mut self) {
        self.passes |= QUOTED;
    }
    fn wrote_text_mark(&mut self) {
        self.passes |= TEXT_MARKS;
    }
    fn number_across(&mut self, at: usize) -> Option<usize> {
        let text: &str = self.buffer;
        let [points, backslashes] = &mut self.runs;
        crate::reader::unicode_math::number_across_with(&text[..at], &text[at..], |end, byte| {
            let run = if byte == b'.' {
                &mut *points
            } else {
                &mut *backslashes
            };
            run.start(text, end, byte)
        })
    }
}

impl UnicodeOutput<'_> {
    /// Note that the output changed from `at` on.
    fn edited(&mut self, at: usize) {
        self.lists.edited(at);
        for run in &mut self.runs {
            run.edited(at);
        }
    }
}

/// The passes `passes` over the whole output `out` (see
/// [`UnicodeOutput::passes`]), marks first: they take text characters out
/// of the runs to quote. Returns the first offset either pass changed:
/// the output before it is as written.
#[cold]
#[inline(never)]
fn settle_passes(out: &mut OutputBuffer, passes: u8) -> Option<usize> {
    let marks = if passes & TEXT_MARKS != 0 {
        join_text_marks(out)
    } else {
        None
    };
    let quotes = if passes & QUOTED != 0 {
        quote_bare_text(out)
    } else {
        None
    };
    marks.into_iter().chain(quotes).min()
}

/// Take the character that starts text before a combining mark written
/// between null sides (`☃├0 ║́┤0 `) into those sides, as a symbol after its
/// own mark (`├0 ║☃║́┤0 `): the reader would keep `☃` and all after it as
/// text, and the mark written on `☃` once it is quoted would be its accent
/// (`"☃"́`). Done once the whole output is written, as it changes output
/// written before the mark (see [`write_lone_middle`]); a character after a
/// backslash is a literal, and one after another that starts text is the
/// end of text that keeps the mark. Quoted text and escaped characters are
/// skipped as the quote pass skips them: what they hold is text.
#[cold]
#[inline(never)]
fn join_text_marks(out: &mut OutputBuffer) -> Option<usize> {
    const SIDE: &str = "├0 ║";
    const CLOSE: &str = "┤0 ";
    let written = out.split_off(0);
    let bytes = written.as_bytes();
    let mut copied = 0;
    let mut first = None;
    let mut quoted = false;
    let mut index = 0;
    // Quoted text and escaped characters as the quote pass finds them:
    // only null sides written bare are looked at.
    while let Some(&byte) = bytes.get(index) {
        if byte == b'\\' {
            index = escaped_end(bytes, index);
            continue;
        }
        if byte == b'"' {
            quoted = !quoted;
            index += 1;
            continue;
        }
        let side = index;
        index += utf8_len(byte);
        if quoted || !written[side..].starts_with(SIDE) {
            continue;
        }
        let from = side + SIDE.len();
        let mut marks = written[from..].chars();
        let Some(mark) = marks.next() else {
            continue;
        };
        if !marks.as_str().starts_with(CLOSE) || !is_combining_mark(mark.encode_utf8(&mut [0; 4])) {
            continue;
        }
        let mut before = written[copied..side].chars();
        let Some(last) = before.next_back().filter(|&c| starts_text(c)) else {
            continue;
        };
        if escaped_after(before.as_str()) || before.next_back().is_some_and(starts_text) {
            continue;
        }
        let end = from + mark.len_utf8() + CLOSE.len();
        first = first.or(Some(side - last.len_utf8()));
        out.push_str(&written[copied..side - last.len_utf8()]);
        out.push_str(SIDE);
        out.push(last);
        out.push('║');
        out.push(mark);
        out.push_str(CLOSE);
        copied = end;
        index = end;
    }
    out.push_str(&written[copied..]);
    first
}

/// Where the character a backslash at `index` of `bytes` escapes ends:
/// within quotes it escapes it, without them it makes it a literal (both
/// passes over the written output skip it).
fn escaped_end(bytes: &[u8], index: usize) -> usize {
    let next = index + 1;
    next + bytes.get(next).map_or(0, |&lead| utf8_len(lead))
}

/// A pair of backslashes writes one literal backslash. Only an odd one
/// left over escapes the character after `before`.
fn escaped_after(before: &str) -> bool {
    before.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

/// Quote each run of characters the reader keeps as text that is written
/// bare before quoted text. The reader takes the input from such a
/// character to the end of its list as text (`☃9"ln"` is the one text
/// `☃9"ln"`, quotes and all), so a quote after it would be drawn; quoted
/// (`"☃"9"ln"`) it is text of its own. A character after `║` is a symbol
/// of a pair of fixed size, and one after a backslash a literal.
///
/// Done once the whole output is written, in one pass that copies it once,
/// under the output's limits.
#[cold]
#[inline(never)]
fn quote_bare_text(out: &mut OutputBuffer) -> Option<usize> {
    // Bare text starts with a character past ASCII.
    if out.is_ascii() {
        return None;
    }
    let mut runs: SmallVec<[(usize, usize); 4]> = SmallVec::new();
    // Characters that may start bare text, not yet followed by an opening
    // quote: asked about only once one is.
    let mut pending: SmallVec<[(usize, char); 4]> = SmallVec::new();
    let mut quoted = false;
    // Whether the character before is a separator mark (`║`).
    let mut after_mark = false;
    let text: &str = out;
    // Bare text after the last quote is not followed by one: its runs stay
    // pending.
    let bytes = text.as_bytes();
    let mut index = 0;
    // Bytes, as most of the output is ASCII; a character of more only
    // outside quotes, where it may start text.
    while let Some(&byte) = bytes.get(index) {
        // Eight bytes at a time past those that change nothing: ASCII but
        // a quote or a backslash, and within quotes any.
        if let Some(word) = bytes.get(index..index + 8) {
            const LOW: u64 = u64::from_ne_bytes([0x01; 8]);
            const HIGH: u64 = u64::from_ne_bytes([0x80; 8]);
            let has_zero = |v: u64| v.wrapping_sub(LOW) & !v & HIGH;
            let word = u64::from_ne_bytes(word.try_into().unwrap_or([b'"'; 8]));
            let past_ascii = if quoted { 0 } else { word & HIGH };
            let special = has_zero(word ^ u64::from_ne_bytes([b'"'; 8]))
                | has_zero(word ^ u64::from_ne_bytes([b'\\'; 8]))
                | past_ascii;
            if special == 0 {
                after_mark = false;
                index += 8;
                continue;
            }
        }
        if byte == b'\\' {
            // An escaped `║` is a literal, not a separator mark.
            after_mark = false;
            index = escaped_end(bytes, index);
            continue;
        }
        if byte == b'"' {
            if !quoted {
                for (start, c) in pending.drain(..) {
                    let starts = match is_structure_prefix(c) {
                        true => {
                            prefix_starts_text(c, &text[..start], &text[start + c.len_utf8()..])
                        },
                        false => starts_bare_text(c),
                    };
                    if starts {
                        let end = start + c.len_utf8();
                        match runs.last_mut() {
                            Some(run) if run.1 == start => run.1 = end,
                            _ => runs.push((start, end)),
                        }
                    }
                }
                // Empty atoms between bare text and the quote are text
                // (`☃\u{200B}` of one text node): quoted with it.
                if let Some(run) = runs.last_mut()
                    && run.1 < index
                    // From the quote back, so a run is scanned once.
                    && text[run.1..index].chars().rev().all(|c| c == '\u{200B}')
                {
                    run.1 = index;
                }
            }
            quoted = !quoted;
            after_mark = false;
            index += 1;
            continue;
        }
        if byte.is_ascii() || quoted {
            after_mark = false;
            index += 1;
            continue;
        }
        let len = utf8_len(byte);
        let c = text[index..].chars().next().unwrap_or('\0');
        if !after_mark {
            pending.push((index, c));
        }
        after_mark = c == '║';
        index += len;
    }
    let first = runs.first()?.0;
    let written = out.split_off(0);
    let mut copied = 0;
    for (from, to) in runs {
        out.push_str(&written[copied..from]);
        out.push('"');
        out.push_str(&written[from..to]);
        out.push('"');
        copied = to;
    }
    out.push_str(&written[copied..]);
    Some(first)
}

/// The length of the UTF-8 character that starts with `lead`.
fn utf8_len(lead: u8) -> usize {
    match lead {
        0..0xC0 => 1,
        0xC0..0xE0 => 2,
        0xE0..0xF0 => 3,
        _ => 4,
    }
}

/// Whether `c`, a character of more than one byte written bare and not
/// after a separator mark, starts text the reader keeps
/// to the end of its list (see [`quote_bare_text`]). Structure the writer
/// writes is not: a fence side or separator (`┤`, `║`), an operator that
/// takes what follows (`▒`, `¯`), an empty atom (U+200B), or a symbol of a
/// pair of fixed size after its `║`.
fn starts_bare_text(c: char) -> bool {
    use crate::reader::unicode_math::{classify, classify_cached};
    thread_local! {
        static ANSWERS: [std::cell::Cell<u32>; 256] =
            const { [const { std::cell::Cell::new(0) }; 256] };
    }
    ANSWERS
        .try_with(|answers| classify_cached(answers, c, bare_text_uncached))
        .unwrap_or_else(|_| classify(c, bare_text_uncached))
}

/// [`starts_bare_text`], asking the reader; `None` if it gave no answer.
#[cold]
#[inline(never)]
fn bare_text_uncached(c: char) -> Option<bool> {
    use crate::reader::unicode_math as reader;
    if c == '\u{200B}'
        || c.is_ascii()
        || reader::is_literal_operator(c)
        || reader::is_literal_delimiter(c)
        || reader::is_explicit_delimiter(c)
        || STRUCTURE_PREFIXES.contains(&c)
        // No symbol of the table is read as text.
        || crate::unicode::symbols::glyph_class(c).is_some()
    {
        return Some(false);
    }
    bare_text_read(c)
}

/// Operators the reader takes before an operand (`■(…)`, `✎(…)`, `▭x`,
/// `√x`) or after a base (`a┬x`), which start bare text only where they
/// take none (see [`prefix_starts_text`]).
const STRUCTURE_PREFIXES: [char; 9] = ['▭', '■', '█', '✎', '√', '∛', '∜', '┬', '┴'];

/// Whether `c` is one of [`STRUCTURE_PREFIXES`].
fn is_structure_prefix(c: char) -> bool {
    matches!(c, '▭' | '■' | '█' | '✎' | '√' | '∛' | '∜' | '┬' | '┴')
}

/// Whether the structure prefix `c`, written bare between `before` and
/// `after`, starts text the reader keeps to the end of its list: a matrix,
/// an equation array or a colour sign not before its bracket (`■"x"`), a box
/// not before its operand (`▭ "x"`), or an over- or underscript sign with no
/// base before it (`┬"x"`, `(┬"x"`, but not `∑ ┬i`). A radical takes any
/// operand.
fn prefix_starts_text(c: char, before: &str, after: &str) -> bool {
    match c {
        '■' | '█' | '✎' => !after.starts_with('('),
        '▭' => after.chars().next().is_none_or(char::is_whitespace),
        // After a space the reader may still take the sign as a bound of
        // what precedes (an operator takes the space after it, `∑ ┬i`, and
        // so may a script after one, `∫^(′) ┬x`): only nothing or an
        // opening bracket surely gives it no base.
        '┬' | '┴' => {
            // An escaped opening bracket is itself the base (\(┴⎴).
            let mut chars = before.trim_end().chars();
            chars.next_back().is_none_or(|previous| {
                matches!(
                    previous,
                    '(' | '[' | '{' | '〖' | '&' | '@' | '/' | '^' | '_'
                ) && !escaped_after(chars.as_str())
            })
        },
        _ => false,
    }
}

/// The reader's answer for [`starts_bare_text`].
fn bare_text_read(c: char) -> Option<bool> {
    use crate::reader::unicode_math as reader;
    Some(reader::reads_as_text_uncached(c)? && reader::recovers_quotes_after_uncached(c)?)
}

impl UnicodeSink for OutputBuffer {
    fn push(&mut self, value: char) {
        self.push(value);
    }
    fn push_str(&mut self, value: &str) {
        self.push_str(value);
    }
    fn insert(&mut self, at: usize, value: char) {
        self.insert_str(at, value.encode_utf8(&mut [0; 4]));
    }
    fn insert_str(&mut self, at: usize, value: &str) {
        self.insert_str(at, value);
    }
    fn truncate(&mut self, at: usize) {
        self.truncate(at);
    }
    fn replace_range(&mut self, range: std::ops::Range<usize>, value: &str) {
        self.replace_range(range, value);
    }
    fn repeat_char(&mut self, value: char, count: usize) {
        for _ in 0..count {
            if self.stopped() {
                break;
            }
            self.push(value);
        }
    }
    fn stopped(&self) -> bool {
        self.stopped()
    }
}

/// Classifies a compact node that the UnicodeMath writer cannot fully or
/// round-trippably represent. UnicodeMath is a lossy linear notation.
fn unicode_math_loss(arena: &AstArena, node: &CompactNode) -> Option<String> {
    let control = |sid| {
        let text = arena.str_val(sid);
        if may_have_control(text) {
            text.chars().find(|&c| is_unwritten_control(c))
        } else {
            None
        }
    };
    let dropped = match *node {
        CompactNode::Text(_, sid)
        | CompactNode::Symbol(_, sid)
        | CompactNode::Identifier(sid)
        | CompactNode::Number(sid)
        | CompactNode::Middle(sid)
        | CompactNode::UndefinedCommand { name: sid, .. }
        | CompactNode::Operator { name: sid, .. } => control(sid),
        CompactNode::Fenced { open, close, .. } => control(open).or_else(|| control(close)),
        CompactNode::Nary { op, .. } | CompactNode::Accent { accent: op, .. } => {
            is_unwritten_control(op).then_some(op)
        },
        _ => None,
    };
    if let Some(c) = dropped {
        return Some(format!(
            "UnicodeMath dropped the control character U+{:04X}",
            c as u32
        ));
    }
    match node {
        CompactNode::Text(style, sid) => text_style_loss(*style, arena.str_val(*sid)),
        // UTN #28 has one fraction of each bar (`/`, `¦`), in the style
        // around it (section 2.1).
        // Nor any rule thickness.
        CompactNode::Fraction {
            kind, thickness, ..
        } => {
            let thickness = crate::ast::length::without_thickness(*kind, *thickness)
                .1
                .map(|loss| format!("UnicodeMath {loss}"));
            match (fraction_loss(*kind), thickness) {
                (Some(style), Some(thickness)) => Some(format!("{style}; {thickness}")),
                (style, thickness) => style.or(thickness),
            }
        },
        // The style and size of what follows have no notation.
        CompactNode::StyleSwitch(value) => Some(format!(
            "UnicodeMath has no math style switch ({}); what follows it is read back in the surrounding style",
            match MathStyle::from_switch(*value) {
                MathStyle::Display | MathStyle::DisplayCramped => "\\displaystyle",
                MathStyle::Text | MathStyle::TextCramped => "\\textstyle",
                MathStyle::Script | MathStyle::ScriptCramped => "\\scriptstyle",
                _ => "\\scriptscriptstyle",
            }
        )),
        // The reader makes a fence of a bracket pair and of the cases form
        // (`Ⓒ`) only; other delimiters are read as symbols (UTN #28 section
        // 3.1 bars pair by count, which keeps them symbols here).
        CompactNode::Fenced {
            open,
            close,
            content,
        } if !is_bracket_pair(arena.str_val(*open), arena.str_val(*close))
            && !(writes_explicit_side(arena.str_val(*open))
                && writes_explicit_side(arena.str_val(*close)))
            && !(arena.str_val(*open) == "{"
                && arena.str_val(*close).is_empty()
                && cases_array_c(arena, *content).is_some()) =>
        {
            let side = |sid: crate::ast::compact::StrId| match arena.str_val(sid) {
                "" => ".".to_owned(),
                text => text.to_owned(),
            };
            Some(format!(
                "UnicodeMath reads the delimiters {}…{} (\\left…\\right) back as symbols that do not grow",
                side(*open),
                side(*close)
            ))
        },
        // A name the reader does not know is read as letters (UTN #28
        // section 3.5).
        CompactNode::Operator { name, .. } if !is_unicode_function(arena.str_val(*name)) => Some(format!(
            "UnicodeMath has no spelling of the operator name {} (\\operatorname); it is read back as letters",
            arena.str_val(*name)
        )),
        // A separator of a fence's own content is written (`│`), see
        // `visit_list`.
        CompactNode::Middle(sid) => Some(format!(
            "UnicodeMath has no \\middle delimiter that grows outside the content of its fence; {} was written as a symbol of fixed size",
            arena.str_val(*sid)
        )),
        // UTN #28 section 3.8: a brace above or below reads back as it was
        // (`⏞(a+b)`); the other stretchy brackets read back as accents.
        CompactNode::Overscript { over: mark, .. }
            if is_stretchy_bracket(arena, *mark) && !is_brace_mark(arena, *mark, true) =>
        {
            Some(
                "UnicodeMath reads a stretchy bracket above other than an overbrace (⎴, ⏜) back as an accent, with the spacing of one".into(),
            )
        },
        CompactNode::Underscript { under: mark, .. }
            if is_stretchy_bracket(arena, *mark) && !is_brace_mark(arena, *mark, false) =>
        {
            Some(
                "UnicodeMath reads a stretchy bracket below other than an underbrace (⎵, ⏝) back as an accent, with the spacing of one".into(),
            )
        },
        // Math alphanumerics carry a style on letters and digits only
        // (UTN #28 section 4.1).
        CompactNode::Styled(style, span)
            if *style != TextStyle::Normal
                && arena.children(*span).iter().any(|&child| style_is_dropped_on(arena, *style, child)) =>
        {
            Some(format!(
                "UnicodeMath writes a math alphabet ({}) on letters and digits only; it was dropped on a symbol without a form in it or on a script, fraction or accent inside it, and text inside it was written as math letters",
                math_alphabet_name(*style)
            ))
        },
        CompactNode::PreScripts { base, .. }
            if matches!(*arena.node(*base), CompactNode::Symbol(SymbolKind::LargeOp, _) | CompactNode::Nary { .. }) =>
        {
            Some("UnicodeMath has no \\sideset; scripts beside an n-ary operator are read back as scripts of the operator and of a group".into())
        },
        CompactNode::Newline => Some(
            "UnicodeMath has no line break outside an equation array; the line break (\\\\, \\newline) was dropped".into(),
        ),
        // UTN #28 section 3.10: a combining mark is an accent of the width of
        // its character; section 3.8: a stretchy character above or below
        // is an above or below script.
        CompactNode::Accent { accent, wide: true, .. } if is_unicode_combining_accent(*accent) => Some(
            "UnicodeMath has no wide accent (\\widehat, \\widetilde); it was written as a combining accent and is read back with the width of one character".into(),
        ),
        // Section 3.10 reads U+0305 and U+0332 as over- and underscoring.
        CompactNode::Accent {
            accent: '\u{0305}' | '\u{0332}',
            wide: false,
            ..
        } => Some(
            "UnicodeMath reads the combining overline and low line as a rule over or under their base (UTN #28 section 3.10); the fixed accent (\\overbar) is read back as \\overline or \\underline".into(),
        ),
        CompactNode::Accent { accent, position, wide, .. }
            if !is_unicode_combining_accent(*accent) && !reads_back_as_accent(*accent, *wide) =>
        {
            Some(format!(
                "UnicodeMath has no accent {accent}; it is written as {} script ({}) and read back as one, with a script's spacing",
                match position {
                    AccentPosition::Above => "an above",
                    AccentPosition::Below => "a below",
                },
                match position {
                    AccentPosition::Above => '┴',
                    AccentPosition::Below => '┬',
                },
            ))
        },
        CompactNode::UndefinedCommand { .. } => Some(
            "UnicodeMath writes an undefined LaTeX command as text and loses its command identity".into(),
        ),
        CompactNode::Styled(TextStyle::Normal, span)
            if styled_content_has_identifier(arena, *span) => Some(
                "UnicodeMath cannot represent an upright math alphabet for an identifier; the content was written without its upright style".into(),
            ),
        CompactNode::Space(width) if unicode_space_is_approximate(*width) => Some(format!(
            "UnicodeMath cannot represent explicit space width {width}em exactly; the output uses a bounded approximation"
        )),
        CompactNode::Reflect { .. } => {
            Some("UnicodeMath writes the content of a reflected box without mirroring it".into())
        },
        CompactNode::Rule { .. } => {
            Some("UnicodeMath cannot represent a rule (\\rule/\\hline); it was dropped".into())
        },
        CompactNode::Boxed { bg_color, border_color, shape, .. }
            if crate::css_colors::paint::omit_transparent_box(arena.str_val(*bg_color), arena.str_val(*border_color), *shape) =>
            Some("UnicodeMath cannot paint this box without adding a visible frame; only the content was written".into()),
        CompactNode::Boxed {
            bg_color,
            border_color,
            shape,
            ..
        } => {
            let background = !arena.str_val(*bg_color).is_empty();
            let border = !arena.str_val(*border_color).is_empty();
            if background || border {
                Some(
                    "UnicodeMath box (▭) round-trips structurally but drops background/border color"
                        .into(),
                )
            } else if !shape.is_framed(false, false) {
                Some("UnicodeMath has no box without a frame; it was written framed".into())
            } else {
                Some(
                    "UnicodeMath box (▭) round-trips structurally; its frame and padding are the reader's"
                        .into(),
                )
            }
        },
        CompactNode::Actuarial { .. } => Some(
            "UnicodeMath writes an actuarial enclosure as a masked box; the actuarial node kind is not preserved".into(),
        ),
        CompactNode::Color { color, .. } if !is_unicode_math_color(arena.str_val(*color)) => Some(format!(
            "UnicodeMath writes a color as a name or #RGB value (✎(red&x)); the color {} was dropped",
            arena.str_val(*color)
        )),
        CompactNode::Scaled { factor, content }
            if *factor != Rational::one()
                && !matches!(*arena.node(*content), CompactNode::Symbol(_, sid)
                    if FixedDelimiter::scaled(*factor, arena.str_val(sid)).is_some()) =>
        Some(format!(
            "UnicodeMath cannot preserve explicit scale factor {factor}; delimiter or content size was written at the standard size"
        )),
        CompactNode::RaiseBox { .. } => {
            Some("UnicodeMath does not preserve the \\raisebox shift".into())
        },
        CompactNode::MathChoice { .. } => {
            Some("UnicodeMath keeps only the branch of \\mathchoice active at this style".into())
        },
        CompactNode::StructuredOperator { .. } => Some(
            "UnicodeMath has no source-level StructuredOperator marker; the body and representable bounds were written with standard grouping and script syntax".into(),
        ),
        CompactNode::Array { .. } => table_loss(arena, node),
        // An inner atom is written `〖…〗`, which is read as TeX's group, an
        // ordinary atom.
        CompactNode::MathAtom {
            atom_type: MathAtomType::Inner,
            ..
        } => Some(
            "UnicodeMath does not preserve the math atom spacing class of an inner atom (\\mathinner): it was written as a group `〖…〗`, an ordinary atom".into(),
        ),
        // A group of blanks is read as empty: it is written as the blanks.
        CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } if matches!(*arena.node(*content), CompactNode::Symbol(_, sid)
            if is_blank_glyph(arena.str_val(sid))) =>
        {
            Some("UnicodeMath reads a group of blanks as empty: an ordinary atom around a blank was written as the blank".into())
        },
        // A group is written `〖…〗` and TeX's empty atom U+200B, which are
        // read as one.
        CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            ..
        } => None,
        // An opening or closing delimiter is read back as one.
        CompactNode::MathAtom {
            atom_type: atom_type @ (MathAtomType::Open | MathAtomType::Close),
            content,
        } if fixed_delimiter_c(arena, *content).is_some_and(|delimiter| {
            delimiter.opens == Some(*atom_type == MathAtomType::Open)
        }) =>
        {
            None
        },
        // A sized delimiter of one side (`\\bigl(` alone) or between
        // (`\\bigm|`); a glyph UTN #28 has no sized form of (`\\bigl/`) has
        // only the class loss.
        CompactNode::MathAtom { atom_type, content } => Some(
            match *arena.node(*content) {
                CompactNode::Scaled { .. } => fixed_delimiter_c(arena, *content),
                _ => None,
            }
            .map_or_else(
                || "UnicodeMath does not preserve the math atom spacing class".into(),
                |delimiter| lone_delimiter_loss(*atom_type, delimiter),
            ),
        ),
        // The reader takes a group around an n-aryand for grouping only
        // (`∑ 〖a+b〗`): an ordinary run of operator glyphs, written in its
        // group, is read back there as its glyphs (`∏ 〖==〗` as two
        // relations).
        // The style the n-aryand is written in is not known here: any
        // branch of a `\mathchoice` counts.
        CompactNode::Nary { body, .. }
            if [
                MathStyle::Display,
                MathStyle::Text,
                MathStyle::Script,
                MathStyle::ScriptScript,
            ]
            .into_iter()
            .any(|style| naryand_glyph_run(arena, *body, style).is_some()) =>
        {
            Some(
                "UnicodeMath has no n-aryand of one ordinary run of operator glyphs; its glyphs are read back apart"
                    .into(),
            )
        },
        CompactNode::Symbol(kind, sid) => symbol_loss(*kind, arena.str_val(*sid)),
        CompactNode::Overscript { over, movable_limits: true, .. } if !is_overunder_line(arena, *over) => Some(
            "UnicodeMath uses a superscript for a movable upper bound; placement depends on its base".into(),
        ),
        CompactNode::Underscript { under, movable_limits: true, .. } if !is_overunder_line(arena, *under) => Some(
            "UnicodeMath uses a subscript for a movable lower bound; placement depends on its base".into(),
        ),
        CompactNode::UnderOver { under, over, movable_limits: true, .. }
            if !is_overunder_line(arena, *under) || !is_overunder_line(arena, *over) => Some(
            "UnicodeMath uses scripts for movable bounds; placement depends on its base".into(),
        ),
        _ => None,
    }
}

fn unicode_space_is_approximate(width: Rational) -> bool {
    if width.num < 0 {
        return true;
    }
    width.num != 0
        && unicode_space_units(width).is_none_or(|units| unicode_space_parts(units).is_none())
}

/// Whether a styled run contains an identifier whose upright math alphabet is
/// observable in presentation MathML. Ordinary variables are italic by
/// default, while UnicodeMath has no general escape for an upright Latin or
/// Greek identifier. Symbols and numbers do not need this warning because
/// their UnicodeMath spelling already carries the relevant glyph semantics.
fn styled_content_has_identifier(arena: &AstArena, span: crate::ast::compact::NodeSpan) -> bool {
    let mut finder = UprightIdentifier(false);
    for &id in arena.children(span) {
        finder.visit_node(arena, id);
    }
    finder.0
}

/// Finds an identifier anywhere in upright content (`\mathrm{x^2}`), but
/// not inside another alphabet or text.
struct UprightIdentifier(bool);

impl CompactVisitor for UprightIdentifier {
    fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
        if self.0 {
            return;
        }
        match *arena.node(id) {
            CompactNode::Identifier(_) => self.0 = true,
            CompactNode::Styled(style, _) if style != TextStyle::Normal => {},
            CompactNode::Text(..) => {},
            _ => walk_compact_node(self, arena, id),
        }
    }
}

/// UnicodeMath reads an operator character with the spacing of its glyph.
fn symbol_loss(kind: SymbolKind, text: &str) -> Option<String> {
    let mut chars = text.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        // An ordinary run of operator glyphs written in its group, which
        // reads back as the one symbol (`〖==〗`).
        if is_ordinary_glyph_run(kind, text) {
            return None;
        }
        // Even an operator followed by a combining accent becomes two AST nodes.
        return Some(
            "UnicodeMath cannot preserve a multi-character symbol as one operator token".into(),
        );
    }
    let read = match ch {
        '?' | '!' => SymbolKind::Ordinary,
        _ if crate::reader::unicode_math::is_literal_operator(ch) => SymbolKind::Ordinary,
        '.' => SymbolKind::Punctuation,
        _ if crate::reader::unicode_math::is_math_digit(ch) => {
            return Some(format!(
                "UnicodeMath reads the math digit {ch} as a number; this symbol is read back with the spacing of one"
            ));
        },
        // A bracket is written as a literal (`\(`) or one of a pair of
        // fixed size (`├0(`).
        '(' | ')' | '[' | ']' | '{' | '}' => delimiter_kind(ch),
        _ => crate::unicode::symbols::glyph_class(ch).unwrap_or(SymbolKind::Ordinary),
    };
    // An ordinary symbol or fence the reader gives another of these kinds
    // that MathML spells alike (`|` as an opening or a symmetric fence) is
    // no loss; any other change of class changes spacing or size (`⟌` read
    // as a large operator).
    use crate::writer::mathml::symbol_marker;
    let fence = |kind| {
        matches!(
            kind,
            SymbolKind::Ordinary | SymbolKind::Open | SymbolKind::Close | SymbolKind::Fence
        )
    };
    // Asked only of a class that changes: the marker looks the glyph up.
    let alike =
        || fence(kind) && fence(read) && symbol_marker(kind, text) == symbol_marker(read, text);
    (read != kind && !alike()).then(|| {
        format!(
            "UnicodeMath does not preserve the math atom spacing class: {ch} ({}) is read back as {}",
            class_name(kind),
            class_name(read)
        )
    })
}

/// The name of a symbol class, for loss messages.
fn class_name(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Ordinary => "an ordinary symbol",
        SymbolKind::BinaryOp => "a binary operator",
        SymbolKind::Relation => "a relation",
        SymbolKind::Open => "an opening delimiter",
        SymbolKind::Close => "a closing delimiter",
        SymbolKind::Punctuation => "punctuation",
        SymbolKind::LargeOp => "a large operator",
        SymbolKind::Fence => "a fence",
        SymbolKind::Alphabetic => "a letter",
    }
}

pub struct UnicodeMathWriter;

const ZERO_WIDTH_SPACE: char = '\u{200B}';

impl UnicodeMathWriter {
    /// Write compact UnicodeMath with a caller-selected output budget.
    ///
    /// The recursive writer uses the same sink as the unlimited path, so a
    /// request stops at an emission boundary before retaining excess output.
    pub fn write_compact_with_limits(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<String> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        write_compact_limited_validated(&prepared, limits.clone(), config)
    }

    /// Write compact UnicodeMath with diagnostics and output controls.
    pub fn write_compact_with_diagnostics_and_limits(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        let output = write_compact_limited_validated(&prepared, limits.clone(), config)?;
        Ok((output, Self::compact_diagnostics_checked(&prepared)?))
    }

    pub(crate) fn write_compact_with_limits_trusted(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<String> {
        let prepared = super::prepare_leading_scripts_trusted(expr, config)?;
        write_compact_limited_validated(&prepared, limits.clone(), config)
    }

    pub(crate) fn write_compact_with_diagnostics_and_limits_trusted(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts_trusted(expr, config)?;
        let output = write_compact_limited_validated(&prepared, limits.clone(), config)?;
        Ok((output, Self::compact_diagnostics_checked(&prepared)?))
    }

    pub(crate) fn compact_diagnostics(expr: &CompactExpr, _config: &Config) -> Vec<Diagnostic> {
        Self::compact_diagnostics_checked(expr).unwrap_or_default()
    }

    fn compact_diagnostics_checked(expr: &CompactExpr) -> Result<Vec<Diagnostic>> {
        let mut visitor = UnicodeMathLossVisitor {
            controlled: crate::error::request_controlled(),
            ..UnicodeMathLossVisitor::default()
        };
        visitor.visit_expr(expr);
        if let Some(error) = visitor.error {
            return Err(error);
        }
        let mut diagnostics = visitor.diagnostics;
        // A size of the whole equation (MathML `mathsize` on `<math>`, OMML
        // `w:sz` on its only run) is lost too.
        let base_size = expr
            .meta
            .as_deref()
            .and_then(crate::ast::attrs::ExprMeta::base)
            .is_some_and(|points| {
                points.as_f64() != f64::from(crate::ast::attrs::DEFAULT_BASE_SIZE_PT)
            });
        if expr.arena.has_sizes() || visitor.size_switches || base_size {
            diagnostics.push(Diagnostic {
                kind: DiagnosticKind::Info,
                message: "UnicodeMath has no font sizes; they were dropped".into(),
                span: None,
            });
        }
        Ok(diagnostics)
    }

    /// Collect loss diagnostics without retaining UnicodeMath output.
    pub(crate) fn compact_diagnostics_only(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<Vec<Diagnostic>> {
        limits.check_cancelled()?;
        let prepared = super::prepare_leading_scripts(expr, config)?;
        let diagnostics = Self::compact_diagnostics_checked(&prepared)?;
        limits.check_cancelled()?;
        Ok(diagnostics)
    }

    /// Fast internal bridge for an expression returned by a parser or checked
    /// conversion result. Public trait calls retain strict arena validation.
    pub(crate) fn write_compact_trusted(expr: &CompactExpr, config: &Config) -> Result<String> {
        super::validate_compact_trusted(expr, config)?;
        write_compact_limited_validated(expr, config.output_limits(), config)
    }

    /// Trusted diagnostic compact writer used by the parse-once conversion
    /// result.
    #[allow(dead_code)]
    pub(crate) fn write_compact_with_diagnostics_trusted(
        expr: &CompactExpr,
        config: &Config,
    ) -> Result<(String, Vec<Diagnostic>)> {
        super::validate_compact_trusted(expr, config)?;
        let out = write_compact_limited_validated(expr, config.output_limits(), config)?;
        Ok((out, Self::compact_diagnostics(expr, config)))
    }
}

#[derive(Default)]
struct UnicodeMathLossVisitor {
    diagnostics: Vec<Diagnostic>,
    error: Option<crate::Error>,
    /// Whether a request control counts the nodes visited.
    controlled: bool,
    /// Whether a size switch (`\\large`) was dropped.
    size_switches: bool,
}

impl UnicodeMathLossVisitor {
    fn visit_sequence(&mut self, arena: &AstArena, ids: &[NodeId]) {
        self.visit_list(arena, ids, false);
    }

    /// Visit a list; `fence`: the content of a fence, whose separators are
    /// written (`│`).
    fn visit_list(&mut self, arena: &AstArena, ids: &[NodeId], fence: bool) {
        // `\bigl(` … `\bigr)` is written as a pair (`├1(` … `┤1)`), and read
        // back as an opening and a closing atom.
        let mut paired = ids
            .iter()
            .any(|&id| matches!(*arena.node(id), CompactNode::MathAtom { .. }))
            .then(|| fixed_pairs_c(arena, ids));
        // Whether a bracket that may open a pair came before.
        let mut opened = paired.is_some();
        // The pairs around the node visited, followed once through the list.
        let mut around = PairsAround::default();
        for (index, &id) in ids.iter().enumerate() {
            if self.error.is_some() {
                return;
            }
            match *arena.node(id) {
                CompactNode::Middle(sid) if fence && writes_middle(arena.str_val(sid)) => continue,
                // A symbol between a pair of fixed size written with its
                // separator mark (`├0(x║+║́┤0)`) is read back in its class.
                CompactNode::Symbol(kind, sid) => {
                    let glyph = arena.str_val(sid);
                    if opened
                        && marks_in_pair(kind, glyph)
                        && around.within(
                            arena,
                            ids,
                            paired.get_or_insert_with(|| fixed_pairs_c(arena, ids)),
                            index,
                        )
                    {
                        continue;
                    }
                    opened |= matches!(glyph.as_bytes(), [b'(' | b'[' | b'{']);
                },
                CompactNode::MathAtom { content, .. }
                    if paired
                        .as_ref()
                        .is_some_and(|paired| paired.binary_search(&index).is_ok()) =>
                {
                    self.visit_node(arena, content);
                    continue;
                },
                CompactNode::Row(span)
                    if (ids.len() > 1 || arena.children(span).len() == 1)
                        && groups_operators(arena, span) =>
                {
                    self.diagnostics.push(Diagnostic {
                        kind: DiagnosticKind::Warning,
                        message: "Writing an ordinary group ({…}) inline in UnicodeMath can change the spacing of its operators".into(),
                        span: arena.source_range(id),
                    });
                },
                _ => {},
            }
            // A grouped point reads back as ordinary, including when it
            // is the body of an n-ary operator. Still report its limits.
            if grouped_point_c(arena, id, &ids[index + 1..]) {
                let mut node = arena.node(id);
                while let CompactNode::Nary { sub, sup, body, .. } = *node {
                    node = arena.node(body);
                    for limit in [sub, sup] {
                        if limit.is_some() {
                            self.visit_node(arena, limit);
                        }
                    }
                }
                continue;
            }
            self.visit_node(arena, id);
        }
    }
}

impl CompactVisitor for UnicodeMathLossVisitor {
    fn visit_expr(&mut self, expr: &CompactExpr) {
        self.visit_sequence(&expr.arena, expr.arena.children(expr.roots));
    }

    fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
        if self.error.is_some() {
            return;
        }
        if self.controlled
            && let Err(error) = crate::error::request_checkpoint(1)
        {
            self.error = Some(error);
            return;
        }
        let node = arena.node(id);
        // The `█(...)` spelling is a native aligned-row form. Its alignment
        // is preserved in the AST and in the writer, so it does not carry a
        // loss diagnostic unless some separate table feature is dropped.
        let message = unicode_math_loss(arena, node)
            .filter(|_| !matches!(node, CompactNode::Array { .. }) || !arena.is_equation_array(id));
        if let Some(message) = message {
            self.diagnostics.push(Diagnostic {
                kind: DiagnosticKind::Warning,
                message,
                span: arena.source_range(id),
            });
        }
        if matches!(node, CompactNode::SizeScale(_)) {
            self.size_switches = true;
        }
        if let Some(inner) = unwrapped_group(arena, node) {
            self.diagnostics.push(Diagnostic {
                kind: DiagnosticKind::Warning,
                message: "UnicodeMath does not preserve the math atom spacing class".into(),
                span: arena.source_range(inner),
            });
        }
        match *node {
            CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                self.visit_sequence(arena, arena.children(span));
            },
            CompactNode::Fenced { content: span, .. } => {
                self.visit_list(arena, arena.children(span), true);
            },
            // The style a cell starts with is the table's, reported with it.
            CompactNode::Array { cells, .. } => {
                for cell in arena.children(cells) {
                    let (_, nodes) = arena.table_cell_parts(cell);
                    let nodes = match nodes.split_first() {
                        Some((&first, rest))
                            if matches!(*arena.node(first), CompactNode::StyleSwitch(_)) =>
                        {
                            rest
                        },
                        _ => nodes,
                    };
                    self.visit_sequence(arena, nodes);
                }
            },
            _ => walk_compact_node(self, arena, id),
        }
    }
}

/// A group of `node` around an atom of another class that is written `〖…〗`
/// where the reader takes the group for grouping only: the base of a script
/// (`〖x_1〗^2`, `〖a/b〗^2`), of a bound or accent (`〖a+b〗┴→`), or the whole
/// n-aryand (`∑〖a+b〗`). An inner atom is reported as one.
fn unwrapped_group(arena: &AstArena, node: &CompactNode) -> Option<NodeId> {
    let inner = |id: NodeId| match *arena.node(id) {
        CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } if crate::ast::atoms::braces_make_ordinary(arena, content) => {
            Some((id, arena.node(content)))
        },
        _ => None,
    };
    let compound = |content: &CompactNode| match *content {
        CompactNode::Row(span) => !span.is_empty(),
        _ => false,
    };
    match *node {
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => inner(base).filter(|(_, content)| {
            compound(content)
                || matches!(
                    content,
                    CompactNode::Fraction { .. }
                        | CompactNode::Nary { .. }
                        | CompactNode::Subscript { .. }
                        | CompactNode::Superscript { .. }
                        | CompactNode::SubSup { .. }
                        | CompactNode::Underscript { .. }
                        | CompactNode::Overscript { .. }
                        | CompactNode::UnderOver { .. }
                        | CompactNode::Operator { .. }
                )
        }),
        CompactNode::Underscript { base, .. }
        | CompactNode::Overscript { base, .. }
        | CompactNode::UnderOver { base, .. }
        | CompactNode::Accent { base, .. } => inner(base).filter(|(_, content)| {
            compound(content)
                || !matches!(
                    content,
                    CompactNode::Identifier(_)
                        | CompactNode::Number(_)
                        | CompactNode::Symbol(..)
                        | CompactNode::Text(..)
                        | CompactNode::MathAtom { .. }
                        | CompactNode::Row(_)
                )
        }),
        CompactNode::Nary { body, .. } => inner(body).filter(|(_, content)| {
            compound(content)
                || matches!(
                    content,
                    CompactNode::Text(..) | CompactNode::Operator { .. }
                )
        }),
        _ => None,
    }
    .map(|(id, _)| id)
}

fn write_unicode_space(out: &mut dyn UnicodeSink, width: Rational) {
    // UnicodeMath has no negative space (LaTeX `\!`): it is dropped rather
    // than written as a positive one. The zero-width space (UTN #28 section
    // 3.16) keeps the letters around it apart.
    if width.num <= 0 {
        out.push(ZERO_WIDTH_SPACE);
        return;
    }
    // The one-em character is repeatable.  Emit an exact sequence whenever
    // the width is representable by the UTN #28 space characters, so a
    // `\qquad` (2em) does not silently become a single em.
    if let Some(units) = unicode_space_units(width)
        && write_exact_unicode_space(out, units)
    {
        return;
    }
    let em = width.as_f64();
    if em >= 1.0 {
        out.push('\u{2003}');
    } else if em >= 0.5 {
        out.push('\u{2002}');
    } else {
        out.push('\u{2009}');
    }
}

/// Write a non-negative width in thirty-sixths of an em. The available
/// UnicodeMath widths are 1/18, 1/6, 2/9, 5/18, 1/3, 1/4, 1/2 and 1 em.
/// The bounded decomposition keeps the common one-character spellings
/// unchanged.
fn write_exact_unicode_space(out: &mut dyn UnicodeSink, units: u32) -> bool {
    let Some(parts) = unicode_space_parts(units) else {
        return false;
    };

    for glyph in parts {
        out.push(glyph);
    }
    true
}

fn unicode_space_units(width: Rational) -> Option<u32> {
    if width.num <= 0 {
        return None;
    }
    let scaled = i128::from(width.num) * 36;
    let denominator = i128::from(width.den);
    if scaled % denominator != 0 {
        return None;
    }
    let units = scaled / denominator;
    (units <= i128::from(36 * 64)).then_some(u32::try_from(units).ok()?)
}

/// Find a short exact spelling for a positive width in thirty-sixths of an
/// em. Most widths split into whole ems plus a sub-em remainder. An odd
/// remainder just over an em can borrow one whole em, as in 37/36em = 1/2 +
/// 1/4 + 5/18. The dynamic program only covers the small remainder range.
fn unicode_space_parts(units: u32) -> Option<SmallVec<[char; 8]>> {
    let whole = units / 36;
    let remainder = units % 36;
    let mut result = SmallVec::new();
    if let Some(parts) = unicode_space_remainder(remainder) {
        result.extend(std::iter::repeat_n('\u{2003}', whole as usize));
        result.extend(parts);
        return Some(result);
    }
    if whole == 0 {
        return None;
    }
    let parts = unicode_space_remainder(remainder + 36)?;
    result.extend(std::iter::repeat_n('\u{2003}', (whole - 1) as usize));
    result.extend(parts);
    Some(result)
}

fn unicode_space_remainder(units: u32) -> Option<SmallVec<[char; 8]>> {
    const WIDTHS: &[(usize, char)] = &[
        (18, '\u{2002}'), // en space, 1/2 em
        (12, '\u{2004}'), // three-per-em space, 1/3 em
        (10, '\u{2005}'), // four-per-em space, 5/18 em
        (9, '\u{00A0}'),  // no-break space, 1/4 em
        (8, '\u{205F}'),  // medium mathematical space, 2/9 em
        (6, '\u{2009}'),  // thin space, 1/6 em
        (2, '\u{200A}'),  // hair space, 1/18 em
    ];
    let target = usize::try_from(units).ok()?;
    if target > 71 {
        return None;
    }
    // Nothing, or one space of the width: the fewest spaces.
    if target == 0 {
        return Some(SmallVec::new());
    }
    if let Some(&(_, glyph)) = WIDTHS.iter().find(|&&(width, _)| width == target) {
        return Some(smallvec::smallvec![glyph]);
    }
    let mut best = [u8::MAX; 72];
    let mut predecessor = [u8::MAX; 72];
    best[0] = 0;
    for value in 1..=target {
        for (index, (width, _)) in WIDTHS.iter().enumerate() {
            if *width <= value && best[value - width] != u8::MAX {
                let candidate = best[value - width] + 1;
                if candidate < best[value] {
                    best[value] = candidate;
                    predecessor[value] = index as u8;
                }
            }
        }
    }
    if best[target] == u8::MAX {
        return None;
    }
    let mut result = SmallVec::new();
    let mut value = target;
    while value > 0 {
        let index = usize::from(predecessor[value]);
        let (width, glyph) = WIDTHS[index];
        result.push(glyph);
        value -= width;
    }
    result.reverse();
    Some(result)
}

impl MathWriter for UnicodeMathWriter {
    fn write(expr: &MathExpr, config: &Config) -> Result<String> {
        super::validate_heap_for_write(expr, config)?;
        // UnicodeMath has no font sizes: the compact writer looks past them.
        // It also writes the `\Arrowvert` delimiter as the double bar.
        if crate::ast::normalize::math_expr_needs_compact_write(expr, true) {
            let mut compact = CompactExpr::from_math_expr_after_validation(expr)?;
            super::normalize_leading_scripts_for_write(&mut compact, config)?;
            return write_compact_limited_validated(&compact, config.output_limits(), config);
        }
        let mut buffer = OutputBuffer::new(256, config.output_limits());
        let mut lists = lists::Lists::new(config.strictness);
        let mut out = UnicodeOutput::new(&mut buffer, None, &mut lists);
        write_nodes_with_style(&mut out, &expr.nodes, MathStyle::from(expr.display));
        out.settle();
        lists.finish(&mut buffer, lists::Source::Heap(expr))?;
        buffer.finish()
    }

    fn write_compact_with_diagnostics(
        expr: &CompactExpr,
        config: &Config,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        let out = write_compact_limited_validated(&prepared, config.output_limits(), config)?;
        Ok((out, Self::compact_diagnostics(&prepared, config)))
    }

    fn write_compact(expr: &CompactExpr, config: &Config) -> Result<String> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        write_compact_limited_validated(&prepared, config.output_limits(), config)
    }
}

fn write_compact_limited_validated(
    expr: &CompactExpr,
    limits: OutputLimits,
    config: &Config,
) -> Result<String> {
    let depth_limit = config.effective_max_depth();
    let vertical = super::arrowvert_as_double_bar(expr);
    let expr = &*vertical;
    let mut buffer = OutputBuffer::new(256, limits);
    let mut lists = lists::Lists::new(config.strictness);
    let mut out = UnicodeOutput::new(
        &mut buffer,
        Some(WrittenExpression {
            roots: expr.roots,
            depth_limit,
            base: None,
        }),
        &mut lists,
    );
    write_nodes_c_with_style(
        &mut out,
        &expr.arena,
        expr.roots,
        MathStyle::from(expr.display),
    );
    let too_deep = out
        .expression
        .as_ref()
        .is_some_and(|expression| expression.base == Some(None));
    out.settle();
    if too_deep {
        // An output past its byte limit reports that limit first.
        buffer.finish()?;
        return Err(crate::error::Error::LimitExceeded {
            kind: crate::error::LimitKind::Depth,
            limit: depth_limit,
        });
    }
    lists.finish(&mut buffer, lists::Source::Compact(expr))?;
    buffer.finish()
}

/// The base of the node at `index` of `children`, a script on nothing,
/// if it is written in a group of its own (see [`groups_script_c`] and
/// [`grouped_base`]).
#[cold]
#[inline(never)]
fn grouped_script_base(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    children: &[NodeId],
    index: usize,
    grouped: &mut Option<SmallVec<[usize; 2]>>,
) -> Option<GroupedBase> {
    // An output past its byte limit is not kept: no list is looked at.
    if out.stopped() || !groups_script_c(arena, children, index, grouped) {
        return None;
    }
    Some(grouped_base(out, arena))
}

/// How a script on nothing written in a group of its own takes a base in the
/// expression being written (see [`GroupedBase`]): two empty atoms, where a
/// bound on the depth of each path of the reader proves the output within
/// the depth limit (see [`reads_within`]). Else the write fails as too deep
/// once done, so no output the reader may reject is kept. A group around
/// the script is no spelling to fall back on: it reads back as an inner
/// atom, spaced and written again apart from what follows, and nested in
/// prescripts (`(^(^〖〖〗^m〗a)x)x`) it is read past the reader's node limit.
#[cold]
#[inline(never)]
fn grouped_base(out: &mut dyn UnicodeSink, arena: &AstArena) -> GroupedBase {
    // An output past its byte limit is not kept, whatever its depth.
    if out.stopped() {
        return GroupedBase::Group;
    }
    // Only the output of a whole expression knows its roots.
    let Some(expression) = out.written_expression() else {
        return GroupedBase::Group;
    };
    let (roots, limit) = (expression.roots, expression.depth_limit);
    let base = *expression.base.get_or_insert_with(|| {
        reads_within(arena, roots, limit.saturating_sub(EMPTY_ATOMS_ROOM))
            .then_some(GroupedBase::EmptyAtoms)
    });
    base.unwrap_or(GroupedBase::Group)
}

/// Levels the reader may take for a script on two empty atoms past one on
/// an operand: `〖\u{200B}\u{200B}〗^m` takes three where `x^m` takes one.
const EMPTY_ATOMS_ROOM: usize = 2;

/// Whether the reader surely takes the output of the nodes under `roots`
/// of `arena` within `limit` levels: a bound on its depth for each path,
/// [`READ_LEVELS`] for each node (one for a list) and two for each bracket
/// written before a node in its list (which the reader may nest), stays
/// within it. A node shared by paths is followed again only when found
/// deeper.
fn reads_within(arena: &AstArena, roots: crate::ast::compact::NodeSpan, limit: usize) -> bool {
    let count = arena.nodes().len();
    // A path meets each node at most once and each list at most once, and
    // the lists of one path hold apart children (a list shared with a node
    // below would hold that node's ancestor): its depth is at most the
    // levels of every node and two for every child listed, however often
    // a node is listed (`((((x))))` from one `(`).
    let bound = count
        .saturating_mul(READ_LEVELS)
        .saturating_add(arena.children_count().saturating_mul(2));
    if bound <= limit {
        return true;
    }
    // Depths are kept in a byte: a limit past that is not told apart.
    let Ok(limit) = u8::try_from(limit) else {
        return false;
    };
    let limit = usize::from(limit.min(u8::MAX - 1));
    let mut deepest = vec![0_u8; count];
    let mut stack: Vec<(NodeId, usize)> = Vec::new();
    // A leaf is checked where it is met, any other node pushed.
    let meet = |stack: &mut Vec<(NodeId, usize)>, id: NodeId, depth: usize| -> bool {
        match arena.try_node(id) {
            Some(CompactNode::Identifier(_) | CompactNode::Number(_) | CompactNode::Symbol(..)) => {
                depth <= limit
            },
            Some(CompactNode::Row(span)) if span.is_empty() => depth <= limit,
            Some(_) => {
                stack.push((id, depth));
                true
            },
            None => true,
        }
    };
    // In a list, a bracket not yet closed may nest what follows it.
    let list = |stack: &mut Vec<(NodeId, usize)>, children: &[NodeId], depth: usize| {
        let mut open: SmallVec<[char; 8]> = SmallVec::new();
        // The sides of fixed size the writer pairs (`├0[a,b┤0)`), which the
        // reader pairs as written, whatever their glyphs.
        let paired = fixed_pairs_c(arena, children);
        let mut sides = paired.iter().peekable();
        for (index, &child) in children.iter().enumerate() {
            if !meet(stack, child, depth + 2 * open.len()) {
                return false;
            }
            if sides.next_if_eq(&&index).is_some() {
                if fixed_delimiter_c(arena, child).is_some_and(|side| side.opens == Some(true)) {
                    open.push('├');
                } else if let Some(side) = open.iter().rposition(|&c| c == '├') {
                    open.truncate(side);
                }
            } else if let Some((kind, glyph)) = bracket_symbol(arena, child) {
                read_bracket(&mut open, kind, glyph);
            }
        }
        true
    };
    if !list(&mut stack, arena.children(roots), READ_LEVELS) {
        return false;
    }
    while let Some((id, depth)) = stack.pop() {
        if depth > limit {
            return false;
        }
        let seen = &mut deepest[id.index()];
        // `depth` is at least `READ_LEVELS`, so a node met is never 0.
        if usize::from(*seen) >= depth {
            continue;
        }
        *seen = depth as u8;
        let below = depth + READ_LEVELS;
        let within = match *arena.node(id) {
            // A list takes at most the one level of a group around it.
            CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                list(&mut stack, arena.children(span), depth + 1)
            },
            // A fence's content is a list in its sides.
            CompactNode::Fenced { content, .. } => list(&mut stack, arena.children(content), below),
            CompactNode::Subscript { base, sub: script }
            | CompactNode::Superscript { base, sup: script } => {
                meet(&mut stack, base, below) && meet(&mut stack, script, below)
            },
            ref node => crate::ast::compact_children(arena, node)
                .into_iter()
                .all(|child| meet(&mut stack, child, below)),
        };
        if !within {
            return false;
        }
    }
    true
}

/// Reader levels a node of the source other than a list may take in a
/// bound on the depth of its output (see [`reads_within`]): two, as one
/// written in a bracket of its own does (`✎(red&a)`, `▭(a)`, `├|a┤|`),
/// where most take one.
const READ_LEVELS: usize = 2;

/// The symbol of the node `id` of a list that may open or close a bracket:
/// a symbol, one of a size or class of its own (`\bigl|`), or the base of a
/// script on one (`┤0)^2`, `|^2`).
fn bracket_symbol(arena: &AstArena, mut id: NodeId) -> Option<(SymbolKind, &str)> {
    loop {
        match *arena.try_node(id)? {
            CompactNode::Symbol(kind, sid) => return Some((kind, arena.str_val(sid))),
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. } => id = base,
            CompactNode::Scaled { content, .. } | CompactNode::MathAtom { content, .. } => {
                id = content;
            },
            _ => return None,
        }
    }
}

/// Follow the brackets of a list that are not yet closed in `open`, given
/// its next symbol, so that `open` holds at least the brackets the reader
/// may nest what follows in. An opening bracket is pushed, and a closing
/// bracket pops its own opening one only. A bar (`|`, `‖`) pops one on top
/// and is pushed otherwise: the reader never nests a pair of bars in a list
/// (`|a+|b||` reads within one level); it nests one only where a script or
/// an operand starts with it (`x^|a|`, `|a|/b`), which is a node of its own
/// and so counted for itself.
fn read_bracket(open: &mut SmallVec<[char; 8]>, kind: SymbolKind, glyph: &str) {
    let c = single_char(glyph);
    if let Some(bar @ ('|' | '\u{2016}')) = c {
        if open.last() == Some(&bar) {
            open.pop();
        } else {
            open.push(bar);
        }
        return;
    }
    let opening = match c {
        Some('〗') => Some('〖'),
        Some(c) => crate::reader::unicode_math::opening_fence(c).filter(|&o| o != c),
        None => None,
    };
    if let Some(opening) = opening {
        if open.last() == Some(&opening) {
            open.pop();
        }
    } else if matches!(kind, SymbolKind::Open | SymbolKind::Fence)
        || c.is_some_and(|c| {
            matches!(
                c,
                '(' | '[' | '{' | '〖' | '\u{27E8}' | '\u{2308}' | '\u{230A}'
            )
        })
    {
        open.push(c.unwrap_or('\0'));
    }
}

fn table_loss(arena: &AstArena, table: &CompactNode) -> Option<String> {
    let CompactNode::Array {
        cells,
        num_cols,
        col_aligns,
        arraystretch_pct,
        add_jot,
        array_style,
        col_seps,
        row_seps,
    } = *table
    else {
        return None;
    };
    let columns = arena.children(col_aligns);
    let stride = usize::from(num_cols.max(1));
    let mut alignment_lost = false;
    let mut spans_lost = false;
    let mut edges_lost = false;
    for row in arena.children(cells).chunks(stride) {
        for (index, &cell) in row.iter().enumerate() {
            let declared = columns
                .get(index)
                .and_then(|&id| match *arena.node(id) {
                    CompactNode::ColAlign(align) => Some(align),
                    _ => None,
                })
                .unwrap_or(ColumnAlign::Center);
            alignment_lost |= super::effective_cell_alignment(arena, cell, declared)
                .is_some_and(|align| align != ColumnAlign::Center);
            if let CompactNode::SpannedCell {
                span,
                left_boundaries,
                right_boundaries,
                ..
            } = *arena.node(cell)
            {
                spans_lost |= arena.effective_cell_span_in_row(row, index, span) > 1;
                edges_lost |= !arena.str_val(left_boundaries).is_empty()
                    || !arena.str_val(right_boundaries).is_empty();
            }
        }
    }
    let mut messages = [
        (
            alignment_lost,
            "UnicodeMath centers table columns with left or right cell alignment.",
        ),
        (
            spans_lost,
            "UnicodeMath expands a spanning cell into separate matrix entries.",
        ),
        (edges_lost, "UnicodeMath omits per-cell boundary material."),
        (
            col_seps != 0 || row_seps != 0,
            "UnicodeMath omits table rules.",
        ),
        (array_style, "UnicodeMath omits TeX outer padding."),
        (
            arraystretch_pct != 100 || add_jot,
            "UnicodeMath has no row spacing (\\arraystretch, \\jot); rows are read back at the default spacing.",
        ),
        (
            cell_style_lost(arena, cells),
            "UnicodeMath has no style for the cells (\\substack, smallmatrix: script style; dcases: display style); they are read back in text style.",
        ),
    ]
    .into_iter()
    .filter_map(|(lost, message)| lost.then_some(message));
    let mut message = messages.next()?.to_owned();
    for rest in messages {
        message.push(' ');
        message.push_str(rest);
    }
    Some(message)
}

/// Whether a cell of the table starts with a style switch other than text
/// style (the environment's, as `\\substack` gives each cell).
fn cell_style_lost(arena: &AstArena, cells: crate::ast::compact::NodeSpan) -> bool {
    arena.children(cells).iter().any(|cell| {
        let (_, nodes) = arena.table_cell_parts(cell);
        matches!(nodes.first().map(|&id| *arena.node(id)), Some(CompactNode::StyleSwitch(value)) if value != 1)
    })
}

/// Whether a symbol is an operator character written as a literal (UTN #28
/// section 3.2): `\/`, `\_`, `\#`, ….
fn is_literal_symbol(text: &str) -> bool {
    use crate::reader::unicode_math::{is_literal_delimiter, is_literal_operator};
    // The ASCII literals: / _ ^ " # $ % & @ \\ ~ ' ` ( ) [ ] { }.
    const ASCII: u128 = {
        let mut mask = 0_u128;
        let bytes = b"/_^\"#$%&@\\~'`()[]{}";
        let mut index = 0;
        while index < bytes.len() {
            mask |= 1 << bytes[index];
            index += 1;
        }
        mask
    };
    match *text.as_bytes() {
        [byte] => byte < 128 && ASCII >> byte & 1 == 1,
        // The other literals are three-byte characters (`⁄`, `⏞`, `│`, `〖`).
        [0xE2 | 0xE3, _, _] => {
            single_char(text).is_some_and(|c| is_literal_operator(c) || is_literal_delimiter(c))
        },
        _ => false,
    }
}

/// The loss of a sized delimiter that is not one of a pair: `\\bigl(` alone or
/// `\\Bigm]`, named as written in TeX and in UnicodeMath.
fn lone_delimiter_loss(atom: MathAtomType, delimiter: FixedDelimiter<'_>) -> String {
    let size = match delimiter.digit {
        '1' => "big",
        '2' => "Big",
        '3' => "bigg",
        _ => "Bigg",
    };
    let glyph = match delimiter.glyph {
        "" => ".",
        "{" => "\\{",
        "}" => "\\}",
        "\u{2016}" => "\\|",
        glyph => glyph,
    };
    let mut written = String::new();
    FixedDelimiter {
        opens: None,
        ..delimiter
    }
    .write(&mut written, true);
    let written = written.trim_end();
    match atom {
        MathAtomType::Open | MathAtomType::Close => {
            let side = if atom == MathAtomType::Open { 'l' } else { 'r' };
            format!(
                "UnicodeMath has no sized {} delimiter without its other side; \\{size}{side}{glyph} was written alone ({written} ) and is read back as \\{size}{glyph}, an ordinary delimiter",
                if atom == MathAtomType::Open {
                    "opening"
                } else {
                    "closing"
                }
            )
        },
        _ => format!(
            "UnicodeMath has no sized delimiter between operands; \\{size}m{glyph} was written alone ({written} ) and is read back as \\{size}{glyph}, an ordinary delimiter without the relation's spacing"
        ),
    }
}

/// The one character of `text`.
fn single_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

/// The size digit of a TeX delimiter size (UTN #28 section 3.1: `├1(` is
/// `\big(`).
fn size_digit(factor: Rational) -> Option<char> {
    (1..=4).find_map(|size| {
        (crate::reader::unicode_math::delimiter_factor(size) == Some(factor))
            .then(|| char::from(b'0' + size))
    })
}

/// A delimiter of fixed size, which UTN #28 section 3.1 writes after `├` or
/// `┤` with a size digit (`├0(`, `┤1]`). Gives its glyph, its digit, and
/// whether it opens (`None` for a bar, which neither opens nor closes).
#[derive(Clone, Copy)]
struct FixedDelimiter<'a> {
    glyph: &'a str,
    digit: char,
    opens: Option<bool>,
}

impl<'a> FixedDelimiter<'a> {
    fn bracket(glyph: &'a str) -> Option<Self> {
        let opens = match glyph.as_bytes() {
            [b'(' | b'[' | b'{'] => true,
            [b')' | b']' | b'}'] => false,
            _ => return None,
        };
        Some(Self {
            glyph,
            digit: '0',
            opens: Some(opens),
        })
    }

    fn scaled(factor: Rational, glyph: &'a str) -> Option<Self> {
        let digit = size_digit(factor)?;
        // An empty glyph is the null delimiter (`\\big.`), a sized blank side.
        if !glyph.is_empty()
            && !single_char(glyph).is_some_and(crate::reader::unicode_math::is_explicit_delimiter)
        {
            return None;
        }
        // Alone, a sized delimiter is an ordinary atom; an opening or
        // closing atom of one is one of a pair.
        Some(Self {
            glyph,
            digit,
            opens: None,
        })
    }

    fn atom(self, atom_type: MathAtomType) -> Option<Self> {
        let opens = match atom_type {
            MathAtomType::Open => true,
            MathAtomType::Close => false,
            _ => return None,
        };
        Some(Self {
            opens: Some(opens),
            ..self
        })
    }

    fn closes(self) -> bool {
        match self.opens {
            Some(opens) => !opens,
            None => single_char(self.glyph).map(delimiter_kind) == Some(SymbolKind::Close),
        }
    }

    /// Whether [`Self::write`] ends in the blank of a null side (`┤1 `, or
    /// `┤ ` after an opening side written alone), which the reader takes as
    /// that side's glyph and not as a separator.
    fn ends_blank(self, alone: bool) -> bool {
        self.glyph.is_empty() || alone && !self.closes()
    }

    /// Write one of a pair (`├1(`) or, with `alone`, one with no other side
    /// (`├1(┤ `, `├ ┤1)`).
    fn write(self, out: &mut dyn UnicodeSink, alone: bool) {
        let closes = self.closes();
        if alone && closes {
            out.push_str("├ ");
        }
        out.push(if closes { '┤' } else { '├' });
        out.push(self.digit);
        out.push_str(if self.glyph.is_empty() {
            " "
        } else {
            self.glyph
        });
        if alone && !closes {
            out.push_str("┤ ");
        }
    }
}

fn fixed_delimiter_c(arena: &AstArena, id: NodeId) -> Option<FixedDelimiter<'_>> {
    match *arena.node(id) {
        CompactNode::Symbol(_, sid) => FixedDelimiter::bracket(arena.str_val(sid)),
        CompactNode::Scaled { factor, content } => match *arena.node(content) {
            CompactNode::Symbol(_, sid) => FixedDelimiter::scaled(factor, arena.str_val(sid)),
            _ => None,
        },
        CompactNode::MathAtom { atom_type, content } => {
            fixed_delimiter_c(arena, content)?.atom(atom_type)
        },
        _ => None,
    }
}

fn fixed_delimiter(node: &MathNode) -> Option<FixedDelimiter<'_>> {
    match node {
        MathNode::Symbol(_, glyph) => FixedDelimiter::bracket(glyph),
        MathNode::Scaled { factor, content } => match &**content {
            MathNode::Symbol(_, glyph) => FixedDelimiter::scaled(*factor, glyph),
            _ => None,
        },
        MathNode::MathAtom { atom_type, content } => fixed_delimiter(content)?.atom(*atom_type),
        _ => None,
    }
}

/// Whether `node`, written in a list at `style` (`paired`: as one side of a
/// pair found there), ends in the blank of a null fence side.
fn ends_in_null_side(node: &MathNode, paired: bool, style: MathStyle) -> bool {
    match node {
        // A separator glyph written alone (`├0 ║0┤0 `); in a pair it is
        // written so (`║0`) and taken as `paired`.
        MathNode::Symbol(kind, glyph) => !paired && fixed_middle(*kind, glyph).is_some(),
        MathNode::Scaled { .. } | MathNode::MathAtom { .. } if paired => {
            fixed_delimiter(node).is_some_and(|delimiter| delimiter.ends_blank(false))
        },
        MathNode::Scaled { .. } => {
            fixed_delimiter(node).is_some_and(|delimiter| delimiter.ends_blank(true))
        },
        MathNode::MathAtom { atom_type, content } if bracketed_atom(*atom_type, content) => false,
        MathNode::MathAtom { content, .. } => ends_in_null_side(content, false, style),
        // The branch written is the one of the style (`\mathchoice{\big.}…`).
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => ends_in_null_side(
            style.choose(display, text, script, script_script),
            false,
            style,
        ),
        // A color UnicodeMath does not spell writes as its content.
        MathNode::Color { color, content } if !is_unicode_math_color(color) => {
            ends_in_null_side(content, false, style)
        },
        MathNode::Row(children) | MathNode::Styled(_, children) => {
            ends_in_null_side_list(children, style)
        },
        // A fence with no closing glyph (`├(x┤ `).
        MathNode::Fenced { close, .. } => close.is_empty(),
        // What may end in its last node: an n-aryand, a denominator, a
        // script. The separator checks that the blank ends what was written
        // (not a parenthesis around it).
        MathNode::Nary { body, .. } => ends_in_null_side(body, false, style),
        MathNode::Fraction { den, .. } => ends_in_null_side(den, false, style.fracden()),
        MathNode::Subscript { sub, .. } => ends_in_null_side(sub, false, style.sub()),
        MathNode::Superscript { sup, .. } | MathNode::SubSup { sup, .. } => {
            ends_in_null_side(sup, false, style.sup())
        },
        _ => false,
    }
}

/// Whether the last node of a list ends in a null fence side, at the style
/// its style switches leave.
fn ends_in_null_side_list(children: &[MathNode], style: MathStyle) -> bool {
    let mut current_style = style;
    let mut last = None;
    for child in children {
        match child {
            MathNode::StyleSwitch(value) => current_style = MathStyle::branch_from_switch(*value),
            _ => last = Some((child, current_style)),
        }
    }
    last.is_some_and(|(last, style)| ends_in_null_side(last, false, style))
        || (matches!(last, Some((MathNode::Symbol(_, glyph), _)) if is_prime_run(glyph))
            && ends_in_fenced_primes(children))
}

/// Compact counterpart of [`ends_in_null_side`].
fn ends_in_null_side_c(arena: &AstArena, id: NodeId, paired: bool, style: MathStyle) -> bool {
    match *arena.node(id) {
        CompactNode::Symbol(kind, sid) => {
            !paired && fixed_middle(kind, arena.str_val(sid)).is_some()
        },
        CompactNode::Scaled { .. } | CompactNode::MathAtom { .. } if paired => {
            fixed_delimiter_c(arena, id).is_some_and(|delimiter| delimiter.ends_blank(false))
        },
        CompactNode::Scaled { .. } => {
            fixed_delimiter_c(arena, id).is_some_and(|delimiter| delimiter.ends_blank(true))
        },
        CompactNode::MathAtom { atom_type, content }
            if bracketed_atom_c(arena, atom_type, content) =>
        {
            false
        },
        CompactNode::MathAtom { content, .. } => ends_in_null_side_c(arena, content, false, style),
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => ends_in_null_side_c(
            arena,
            style.choose(display, text, script, script_script),
            false,
            style,
        ),
        CompactNode::Color { color, content } if !is_unicode_math_color(arena.str_val(color)) => {
            ends_in_null_side_c(arena, content, false, style)
        },
        CompactNode::Row(span) | CompactNode::Styled(_, span) => {
            ends_in_null_side_list_c(arena, arena.children(span), style)
        },
        CompactNode::Fenced { close, .. } => arena.str_val(close).is_empty(),
        CompactNode::Nary { body, .. } => {
            body.is_some() && ends_in_null_side_c(arena, body, false, style)
        },
        CompactNode::Fraction { den, .. } => {
            den.is_some() && ends_in_null_side_c(arena, den, false, style.fracden())
        },
        CompactNode::Subscript { sub, .. } => {
            sub.is_some() && ends_in_null_side_c(arena, sub, false, style.sub())
        },
        CompactNode::Superscript { sup, .. } | CompactNode::SubSup { sup, .. } => {
            sup.is_some() && ends_in_null_side_c(arena, sup, false, style.sup())
        },
        _ => false,
    }
}

/// Compact counterpart of [`ends_in_null_side_list`].
fn ends_in_null_side_list_c(arena: &AstArena, children: &[NodeId], style: MathStyle) -> bool {
    let mut current_style = style;
    let mut last = None;
    for &child in children {
        match *arena.node(child) {
            CompactNode::StyleSwitch(value) => {
                current_style = MathStyle::branch_from_switch(value);
            },
            _ => last = Some((child, current_style)),
        }
    }
    last.is_some_and(|(last, style)| ends_in_null_side_c(arena, last, false, style))
        || (last.is_some_and(|(last, _)| {
            matches!(*arena.node(last), CompactNode::Symbol(_, sid) if is_prime_run(arena.str_val(sid)))
        }) && ends_in_fenced_primes_c(arena, children))
}

/// The positions of the delimiters of fixed size in `nodes` that pair
/// (`(` … `)`, `\bigl[` … `\bigr)`), in order. They are written `├0(` …
/// `┤0)`: plain brackets would be read back as a pair that grows.
fn fixed_pairs_c(arena: &AstArena, children: &[NodeId]) -> Pairs {
    fixed_pairs(children, |&id, pending| match *arena.node(id) {
        // Most symbols are operators: only a bracket's kind is checked, and
        // a closing one only after an opening one.
        CompactNode::Symbol(SymbolKind::Open, _)
        | CompactNode::Scaled { .. }
        | CompactNode::MathAtom { .. } => fixed_delimiter_c(arena, id)?.opens,
        CompactNode::Symbol(SymbolKind::Close, _) if pending => fixed_delimiter_c(arena, id)?.opens,
        // A closing bracket may have scripts (`(x+1)^2`).
        CompactNode::Superscript { base, .. }
        | CompactNode::Subscript { base, .. }
        | CompactNode::SubSup { base, .. }
            if pending =>
        {
            scripted_close_c(arena, base).map(|_| false)
        },
        _ => None,
    })
}

/// Whether a node may be one of a pair of brackets (see [`fixed_pairs_c`]).
fn may_pair_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Symbol(SymbolKind::Open | SymbolKind::Close, _)
        | CompactNode::Scaled { .. }
        | CompactNode::MathAtom { .. } => true,
        CompactNode::Superscript { base, .. }
        | CompactNode::Subscript { base, .. }
        | CompactNode::SubSup { base, .. } => {
            matches!(*arena.node(base), CompactNode::Symbol(SymbolKind::Close, _))
        },
        _ => false,
    }
}

/// The glyph of a closing bracket that is a script base.
fn scripted_close_c(arena: &AstArena, base: NodeId) -> Option<&str> {
    match *arena.node(base) {
        CompactNode::Symbol(SymbolKind::Close, sid) => {
            let glyph = arena.str_val(sid);
            (FixedDelimiter::bracket(glyph)?.opens == Some(false)).then_some(glyph)
        },
        _ => None,
    }
}

fn scripted_close(base: &MathNode) -> Option<&str> {
    match base {
        MathNode::Symbol(SymbolKind::Close, glyph) => {
            (FixedDelimiter::bracket(glyph)?.opens == Some(false)).then_some(glyph.as_str())
        },
        _ => None,
    }
}

/// Write the closing bracket of a pair with its scripts (`┤0)^2`): what is
/// written for it as a script base is the literal `\)`, whose backslash the
/// size digit takes the place of. The output never grows past its final
/// length, so an output limit of exactly that length holds.
fn write_scripted_close(out: &mut dyn UnicodeSink, write: impl FnOnce(&mut dyn UnicodeSink)) {
    out.push('┤');
    let start = out.len();
    write(out);
    if out[start..].starts_with('\\') {
        out.replace_range(start..start + 1, "0");
    } else {
        out.insert(start, '0');
    }
}

/// The indices of paired brackets in a list, in order: most lists have a
/// pair or two.
type Pairs = SmallVec<[usize; 4]>;

/// The indices of the paired brackets of `nodes`; `opens_at(node, pending)`
/// tells whether a node opens or closes one, asked of a closing one only
/// while an opening one is `pending`.
fn fixed_pairs<T>(nodes: &[T], opens_at: impl Fn(&T, bool) -> Option<bool>) -> Pairs {
    // A pair takes two nodes.
    if nodes.len() < 2 {
        return Pairs::new();
    }
    let mut opens: SmallVec<[usize; 4]> = SmallVec::new();
    let mut paired = Pairs::new();
    for (index, node) in nodes.iter().enumerate() {
        match opens_at(node, !opens.is_empty()) {
            Some(true) => opens.push(index),
            Some(false) => {
                if let Some(open) = opens.pop() {
                    paired.push(open);
                    paired.push(index);
                }
            },
            _ => {},
        }
    }
    if paired.len() > 2 {
        paired.sort_unstable();
    }
    paired
}

/// Whether a group in a list starts or ends with an operator, whose spacing
/// changes once the group is written in line (`{x=}a`, `a{+b}`, `{a,}b`).
fn groups_operators(arena: &AstArena, span: crate::ast::compact::NodeSpan) -> bool {
    let children = arena.children(span);
    let kind = |id: Option<&NodeId>| match id.map(|&id| arena.node(id)) {
        Some(&CompactNode::Symbol(kind, _)) => Some(kind),
        _ => None,
    };
    matches!(
        kind(children.first()),
        Some(SymbolKind::Relation | SymbolKind::BinaryOp)
    ) || matches!(
        kind(children.last()),
        Some(SymbolKind::Relation | SymbolKind::BinaryOp | SymbolKind::Punctuation)
    ) || matches!(*children, [only] if matches!(
        *arena.node(only),
        CompactNode::Subscript { .. }
            | CompactNode::Superscript { .. }
            | CompactNode::SubSup { .. }
            | CompactNode::PreScripts { .. }
    ) && !crate::ast::normalize::is_ordinary(arena, only, 0))
        || crate::ast::normalize::group_edges_keep_class(arena, children)
}

/// How UTN #28 section 3.1 writes a `\middle` delimiter: `│` for a bar,
/// otherwise `║` before it.
fn write_middle(out: &mut dyn UnicodeSink, delim: &str) {
    match single_char(delim) {
        Some('|') => out.push('│'),
        Some(c) if !c.is_whitespace() => {
            out.push('║');
            out.push(c);
        },
        _ => {},
    }
}

/// Whether a symbol is a run of operator glyphs made one ordinary atom
/// (`〖==〗`, TeX's `{==}` and `\mathord{==}`, MathML's
/// `<mo data-mjx-texclass="ORD">==</mo>`) that is read back from its group.
/// Bare, the reader would read each glyph as an operator of its own (`==` is
/// two relations), so it is written in that group (see
/// [`write_glyph_run_group`]). A run the reader reads otherwise even in a
/// group (`〖..〗` is two spaced punctuation marks) is written bare, as
/// before, and reported.
fn is_ordinary_glyph_run(kind: SymbolKind, glyph: &str) -> bool {
    kind == SymbolKind::Ordinary
        && glyph.len() > 1
        && crate::unicode::operators::is_glyph_run(glyph)
        && crate::reader::unicode_math::reads_ordinary_glyph_run(glyph)
}

/// The glyphs of an n-aryand `body` that is an [ordinary glyph
/// run](is_ordinary_glyph_run) in `style`, which no spelling reads back as
/// one there.
fn naryand_glyph_run(arena: &AstArena, body: NodeId, style: MathStyle) -> Option<&str> {
    match *arena.node(select_mathchoice_c(arena, body, style)) {
        CompactNode::Symbol(kind, sid) if is_ordinary_glyph_run(kind, arena.str_val(sid)) => {
            Some(arena.str_val(sid))
        },
        _ => None,
    }
}

/// Whether an ordinary glyph run as an n-aryand, which no spelling reads
/// back there (see [`naryand_glyph_run`]) and which is reported lost, is
/// written bare: a run with glyphs in groups of their own
/// (`〖〖=〗∂〗`) reads back there as those groups, no better than bare.
/// A run its plain group reads back elsewhere keeps that group.
fn naryand_run_written_bare(glyph: &str) -> bool {
    use crate::reader::unicode_math::{GlyphRunSpelling, glyph_run_spelling};
    glyph_run_spelling(glyph) == GlyphRunSpelling::GroupedGlyphs
}

/// Write an [ordinary glyph run](is_ordinary_glyph_run) as TeX's group
/// around its glyphs, an ordinary atom (UTN #28 section 3.18).
#[cold]
#[inline(never)]
fn write_glyph_run_group(out: &mut dyn UnicodeSink, glyph: &str) {
    use crate::reader::unicode_math::{GlyphRunSpelling, glyph_run_spelling, write_glyph_run};
    match glyph_run_spelling(glyph) {
        // A glyph of another class has a group of its own (`〖〖=〗∂〗`).
        GlyphRunSpelling::GroupedGlyphs => {
            let mut written = String::with_capacity(glyph.len() + 12);
            write_glyph_run(&mut written, glyph, GlyphRunSpelling::GroupedGlyphs);
            out.push_str(&written);
        },
        _ => {
            out.push('〖');
            out.push_str(glyph);
            out.push('〗');
        },
    }
}

/// The glyph of a separator a pair of delimiters of fixed size holds
/// (`├0(║0┤0)`): the reader takes it as an ordinary symbol, which written
/// bare would read back as a letter or number.
#[inline]
fn fixed_middle(kind: SymbolKind, glyph: &str) -> Option<char> {
    if kind != SymbolKind::Ordinary {
        return None;
    }
    ordinary_middle(glyph)
}

#[inline(never)]
fn ordinary_middle(glyph: &str) -> Option<char> {
    single_char(glyph).filter(|&c| match c {
        c if c.is_ascii() => c.is_ascii_alphanumeric(),
        // Punctuation, arrows, operators, technical signs, shapes: no
        // letter or digit, and most ordinary symbols (a quick answer). The
        // dingbat digits (`❶`, U+2776 to U+2793) are numbers.
        '\u{2000}'..='\u{206F}'
        | '\u{2190}'..='\u{245F}'
        | '\u{2500}'..='\u{2775}'
        | '\u{2794}'..='\u{2BFF}' => false,
        // Or a combining mark of its own, which written bare would be an
        // accent on what is before it (`x́`).
        c => c.is_alphanumeric() || matches!(c, '\u{0300}'..='\u{036F}' | '\u{20D0}'..='\u{20FF}'),
    })
}

/// Write a separator of glyph `glyph` (see [`fixed_middle`]) outside a pair:
/// between null sides of fixed size, which the reader drops (`├0 ║0┤0 `).
///
/// After a character the reader keeps as text (`☃`, not a literal `\├`)
/// the input from it on is recovered as text, which would show the marks:
/// there the glyph is written alone, as part of that text (`☃0`). A
/// combining mark, which on that text would be an accent once it is quoted
/// (`"☃"́`), is written between its null sides, and that character joins
/// it there once all is written (`├0 ║☃║́┤0 `, see [`join_text_marks`]):
/// the output before the mark is not changed while others may still refer
/// to where they wrote.
#[cold]
#[inline(never)]
fn write_lone_middle(out: &mut dyn UnicodeSink, glyph: &str) {
    let mut tail = out.chars();
    if tail.next_back().is_some_and(starts_text) {
        let before = tail.as_str();
        if is_combining_mark(glyph)
            && !escaped_after(before)
            && !tail.next_back().is_some_and(starts_text)
        {
            out.wrote_text_mark();
        } else if !before.ends_with('\\') {
            out.push_str(glyph);
            return;
        }
    }
    out.push_str("├0 ║");
    out.push_str(glyph);
    out.push_str("┤0 ");
}

/// Whether `glyph` is a combining mark of its own (see [`ordinary_middle`]).
fn is_combining_mark(glyph: &str) -> bool {
    single_char(glyph)
        .is_some_and(|c| matches!(c, '\u{0300}'..='\u{036F}' | '\u{20D0}'..='\u{20FF}'))
}

/// A separator glyph in a pair of delimiters of fixed size: a letter or
/// digit ([`fixed_middle`]), or a symbol the reader keeps as text written
/// bare (`☃`), which after its mark it reads as the symbol (`├0(║☃┤0)`).
#[cold]
#[inline(never)]
fn pair_middle(kind: SymbolKind, glyph: &str) -> Option<char> {
    fixed_middle(kind, glyph)
        .or_else(|| text_middle(kind, glyph))
        .or_else(|| operator_middle(kind, glyph))
}

/// An ordinary symbol of a pair of delimiters of fixed size the reader
/// would class otherwise written bare: an ASCII operator or punctuation
/// (`├0(x║+┤0)`, where `├0(x+┤0)` spaces `+` as binary).
fn operator_middle(kind: SymbolKind, glyph: &str) -> Option<char> {
    single_char(glyph).filter(|&c| {
        kind == SymbolKind::Ordinary
            && c.is_ascii()
            && matches!(
                crate::unicode::symbols::glyph_class(c),
                Some(SymbolKind::BinaryOp | SymbolKind::Relation | SymbolKind::Punctuation)
            )
    })
}

/// A symbol of a pair of delimiters of fixed size written as a separator
/// glyph ([`pair_middle`]) though not a letter or digit: one non-ASCII
/// character the reader keeps as text written bare (`☃`). ASCII ones are
/// written as literals (`\@`). So is a mark the reader would put on what
/// comes before it, an accent or a script sign (`║║║́` is the glyphs `║`
/// and U+0301, where `║║́` would put the accent on the first).
fn text_middle(kind: SymbolKind, glyph: &str) -> Option<char> {
    single_char(glyph).filter(|&c| {
        kind == SymbolKind::Ordinary && !c.is_ascii() && (marks_previous(c) || starts_text(c))
    })
}

/// Whether the reader puts `c` on what comes before it: a combining accent
/// or bracket (UTN #28 section 3.10), or a superscript or subscript sign.
fn marks_previous(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}' | '\u{20D0}'..='\u{20FF}' | '\u{23B4}' | '\u{23B5}' | '\u{23DE}' | '\u{23DF}'
    ) || crate::unicode::symbols::is_mark_below(c)
        || crate::reader::unicode_math::script_character(c).is_some()
}

/// Whether the reader keeps a non-ASCII character as text written bare
/// (`☃`), the input from it on with it. A bracket is text only where it is
/// unpaired, which a writer's bracket is not.
fn starts_text(c: char) -> bool {
    use crate::reader::unicode_math::{is_explicit_delimiter, is_literal_delimiter, reads_as_text};
    !c.is_ascii()
        && !is_unwritten_control(c)
        && !is_literal_delimiter(c)
        && !is_explicit_delimiter(c)
        // No symbol of the table is read as text.
        && crate::unicode::symbols::glyph_class(c).is_none()
        && reads_as_text(c)
}

fn writes_middle(delim: &str) -> bool {
    single_char(delim).is_some_and(|c| !c.is_whitespace())
}

/// Whether a side of a fence can follow `├` or `┤`: nothing, or a delimiter.
fn writes_explicit_side(side: &str) -> bool {
    side.is_empty()
        || single_char(side).is_some_and(crate::reader::unicode_math::is_explicit_delimiter)
}

/// Write a side of a fence: plainly for a bracket pair (`(`), otherwise
/// after `├` or `┤` (`├[`, `┤ ` for none).
///
/// A side that is no delimiter (`\right\&`) follows `├` or `┤` as a symbol.
/// Its literal operators and delimiters are escaped (`┤\&`), as for any
/// symbol, so that it cannot split a cell or row, pair with a quote or be
/// taken as a delimiter. Other syntax it holds is flagged for the list count.
fn write_fence_side(out: &mut dyn UnicodeSink, mark: Option<char>, side: &str) {
    let Some(mark) = mark else {
        out.push_str(side);
        return;
    };
    out.push(mark);
    if writes_explicit_side(side) {
        if side.is_empty() {
            out.push(' ');
        }
        out.push_str(side);
        return;
    }
    write_fence_symbol(out, side);
}

/// The symbol of a side that is no delimiter, after its `├` or `┤`.
#[cold]
#[inline(never)]
fn write_fence_symbol(out: &mut dyn UnicodeSink, side: &str) {
    use crate::reader::unicode_math::{is_literal_delimiter, is_literal_operator};
    // A size digit or a blank would be read as part of the side.
    if side.starts_with(|c: char| matches!(c, '0'..='4' | ' ')) {
        out.push(' ');
    }
    for c in side.chars() {
        if is_literal_operator(c) || is_literal_delimiter(c) {
            out.push('\\');
        } else if matches!(c, '├' | '┤' | '■' | '█' | 'Ⓒ') {
            out.verbatim_syntax();
        }
        out.push(c);
    }
}

fn write_literal(out: &mut dyn UnicodeSink, text: &str) {
    out.push('\\');
    out.push_str(text);
}

/// Whether the math alphabet `style` of a [`CompactNode::Styled`] around
/// `id` is lost on it: anything but letters, digits and symbols that have a
/// math alphanumeric form of `style`, and groups of them.
fn style_is_dropped_on(arena: &AstArena, style: TextStyle, id: NodeId) -> bool {
    use crate::unicode::fonts::styled_char;
    let formless = |c: char| styled_char(c, style).is_none_or(|form| form == c);
    match *arena.node(id) {
        CompactNode::Identifier(sid) | CompactNode::Symbol(_, sid) => {
            arena.str_val(sid).chars().any(formless)
        },
        // The renderer draws a decimal mark in a text face too
        // (`\\mathbf{0.5}`).
        CompactNode::Number(sid) => {
            // (Digits have no italic form, so `\\mathit` is reported anyway.)
            let marked = crate::reader::unicode_math::is_text_face(style);
            arena
                .str_val(sid)
                .chars()
                .any(|c| (marked || c.is_alphanumeric()) && formless(c))
        },
        CompactNode::Space(_) | CompactNode::StyleSwitch(_) => false,
        CompactNode::Row(span) => arena
            .children(span)
            .iter()
            .any(|&child| style_is_dropped_on(arena, style, child)),
        // An inner alphabet replaces this one there, and is checked itself.
        CompactNode::Styled(..) => false,
        _ => true,
    }
}

/// A horizontal stretchy bracket (`\\overbrace`, `\\underbracket`, …).
fn is_stretchy_bracket(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::Symbol(_, sid)
        if matches!(arena.str_val(sid), "\u{23DC}" | "\u{23DD}" | "\u{23DE}" | "\u{23DF}" | "\u{23E0}" | "\u{23E1}" | "\u{23B4}" | "\u{23B5}"))
}

/// A brace above (`\\overbrace`, a shell) or below (`\\underbrace`), which
/// UnicodeMath reads back as a symbol on that side of its base.
fn is_brace_mark(arena: &AstArena, id: NodeId, above: bool) -> bool {
    matches!(*arena.node(id), CompactNode::Symbol(_, sid)
        if brace_side(arena.str_val(sid)) == Some(above))
}

/// Heap counterpart of [`is_brace_mark`].
fn heap_brace(mark: &MathNode, above: bool) -> bool {
    matches!(mark, MathNode::Symbol(_, glyph) if brace_side(glyph) == Some(above))
}

/// Heap counterpart of [`write_brace_c`].
fn write_brace(out: &mut dyn UnicodeSink, mark: &MathNode, base: &MathNode, style: MathStyle) {
    if let MathNode::Symbol(_, glyph) = mark {
        out.push_str(glyph);
    }
    write_paren_if_complex(out, base, style);
}

/// A brace `mark` before its operand `base`: `⏞(a+b)`.
fn write_brace_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    mark: NodeId,
    base: NodeId,
    style: MathStyle,
) {
    if let CompactNode::Symbol(_, sid) = *arena.node(mark) {
        out.push_str(arena.str_val(sid));
    }
    write_paren_if_complex_c(out, arena, base, style);
}

/// Whether a brace glyph goes above (`true`) or below its base.
fn brace_side(glyph: &str) -> Option<bool> {
    match glyph {
        "\u{23DE}" | "\u{23E0}" => Some(true),
        "\u{23DF}" | "\u{23E1}" => Some(false),
        _ => None,
    }
}

/// Whether the reader takes `accent` written after `┴` or `┬` back as the
/// same accent: a stretchy arrow, `\\overgroup`'s arc, or the wide bracket
/// of `\\overbracket` (UTN #28 section 3.8).
fn reads_back_as_accent(accent: char, wide: bool) -> bool {
    if wide {
        matches!(accent, '\u{23B4}' | '\u{23B5}')
    } else {
        crate::reader::unicode_math::is_stretchy_arrow(accent)
            || matches!(accent, '\u{23DC}' | '\u{23DD}')
    }
}

/// What writing a fraction of `kind` as `/` or `¦` loses.
fn fraction_loss(kind: FractionKind) -> Option<String> {
    let what = match kind {
        FractionKind::Display => "display-style fraction (\\dfrac)",
        FractionKind::Continued => "continued fraction (\\cfrac)",
        FractionKind::Inline | FractionKind::Linear => "text-style fraction (\\tfrac)",
        _ => return None,
    };
    Some(format!(
        "UnicodeMath has no {what}; it was written as a stacked fraction in the style around it"
    ))
}

/// Forced bounds keep their position in inline math. Movable bounds use
/// ordinary scripts; the UnicodeMath function name determines their layout.
fn write_bound(
    out: &mut dyn UnicodeSink,
    position: AccentPosition,
    movable: bool,
    line: bool,
    write_arg: impl FnOnce(&mut dyn UnicodeSink),
) {
    let mark = match (position, movable, line) {
        (AccentPosition::Above, _, true) => '\u{0305}',
        (AccentPosition::Below, _, true) => '\u{0332}',
        (AccentPosition::Above, true, false) => '^',
        (AccentPosition::Below, true, false) => '_',
        (AccentPosition::Above, false, false) => '┴',
        (AccentPosition::Below, false, false) => '┬',
    };
    out.push(mark);
    if !line {
        let start = out.len();
        write_arg(out);
        // An arrow first above or below is read as a stretchy accent
        // (`\\overrightarrow`), and an accent after it as that accent's
        // (`α┴→̂` is `\\hat{\\overrightarrow{α}}`); in parentheses it is the
        // script it was (`α┴(→̂)`).
        if matches!(mark, '┴' | '┬')
            && out[start..]
                .chars()
                .next()
                .is_some_and(crate::reader::unicode_math::is_stretchy_arrow)
        {
            out.insert(start, '(');
            out.push(')');
        }
    }
}

/// An undefined LaTeX command's name as quoted text. UnicodeMath text has no
/// escape for its quote, so a `"` in a name that is no control word (only
/// possible through the API) is written as a full-width quote. A backslash
/// is doubled only where the reader would take it as an escape: before
/// another backslash or before the closing quote (`"q\\"`, not `"q\"`,
/// which would pair with the next quote).
fn write_undefined_command_name(out: &mut dyn UnicodeSink, name: &str) {
    let start = out.len();
    open_quote(out);
    let mut chars = name.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek().is_none_or(|&next| next == '\\') {
            out.push('\\');
        }
        out.push(if ch == '"' { '\u{FF02}' } else { ch });
    }
    out.close_list('\"', start, OperandKind::Text);
}

/// Open quoted text. Characters the reader keeps as text written bare
/// before it are quoted too once the output is written (see
/// [`quote_bare_text`]).
#[inline]
fn open_quote(out: &mut dyn UnicodeSink) {
    out.opened_quote();
    out.push('"');
}

/// Ordinary text (UTN #28 section 3.15), quoted, with `\"` for a quote and
/// `\\` for a backslash in it (sections 3.2 and 3.15). The characters are
/// written as they are: UnicodeMath has no text faces, so a text style is
/// dropped ([`text_style_loss`]) and the text keeps its own code points.
fn write_quoted_text(out: &mut dyn UnicodeSink, text: &str) {
    // `""` is no text (it is read as two quotes); an empty text is nothing,
    // which the zero-width space writes.
    if text.is_empty() {
        out.push(ZERO_WIDTH_SPACE);
        return;
    }
    if text.chars().all(is_unwritten_control) {
        return;
    }
    let start = out.len();
    open_quote(out);
    // Only the two ASCII escape characters need individual writes.
    // Copy the other spans directly, even for a multi-megabyte operand.
    let mut from = 0;
    if text.as_bytes().contains(&b'"') || text.as_bytes().contains(&b'\\') {
        for (at, byte) in text.bytes().enumerate() {
            if matches!(byte, b'"' | b'\\') {
                out.push_str(&text[from..at]);
                out.push('\\');
                from = at;
            }
        }
    }
    out.push_str(&text[from..]);
    out.close_list('\"', start, OperandKind::Text);
}

/// The loss of writing text of `style`: UnicodeMath has no text faces (UTN
/// #28 section 3.15), so the text is written without its style (in its own
/// characters, or in those of an enclosing math alphabet) and read back as
/// ordinary text.
fn text_style_loss(style: TextStyle, text: &str) -> Option<String> {
    if style == TextStyle::Normal || text.chars().all(char::is_whitespace) {
        return None;
    }
    Some(format!(
        "UnicodeMath has no {} text; the text was written without that style and is read back as ordinary text",
        text_style_name(style)
    ))
}

/// The mask of a box (UTN #28 section 3.7) that hides its four sides and
/// strikes its content as `stroke` does.
pub(crate) fn cancel_mask(stroke: StrokeKind) -> u8 {
    const HIDE_SIDES: u8 = 1 | 2 | 4 | 8;
    HIDE_SIDES
        | match stroke {
            StrokeKind::Horizontal => 16,
            StrokeKind::Vertical => 32,
            StrokeKind::Backward => 64,
            StrokeKind::Forward => 128,
            StrokeKind::Cross => 64 | 128,
        }
}

/// `▭(mask&`: the opening of a masked box.
fn write_masked_open(out: &mut dyn UnicodeSink, mask: u8) {
    out.push_str("\u{25AD}(");
    let mut digits = [0_u8; 3];
    let mut len = 0;
    let mut value = mask;
    loop {
        digits[len] = b'0' + value % 10;
        len += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for &digit in digits[..len].iter().rev() {
        out.push(char::from(digit));
    }
    out.push('&');
}

/// Whether the reader takes `color` back from `✎(color&…)`: a name or a
/// `#` value of ASCII letters and digits (UTN #28 section 3.25), or a
/// concrete CSS colour of another spelling (`hsl(0,100%,50%)`), which is
/// written as its `#` value (see [`unicode_math_color`]).
pub(crate) fn is_unicode_math_color(color: &str) -> bool {
    let name = color.strip_prefix('#').unwrap_or(color);
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric())
        || functional_color(color).is_some()
}

/// A concrete CSS colour the reader does not take as written
/// (`rgb(255 0 0 / 50%)`), as its `#` value (`#ff000080`).
#[cold]
#[inline(never)]
fn functional_color(color: &str) -> Option<String> {
    if color != color.trim() || !color.ends_with(')') {
        return None;
    }
    let paint = crate::css_colors::paint::concrete(color)?;
    let mut hex = crate::css_colors::rgb_to_hex(paint.rgb());
    if paint.alpha != 255 {
        use std::fmt::Write;
        let _ = write!(hex, "{:02x}", paint.alpha);
    }
    Some(hex)
}

/// `color` as the reader takes it back (see [`is_unicode_math_color`]).
fn unicode_math_color(color: &str) -> std::borrow::Cow<'_, str> {
    match functional_color(color) {
        Some(hex) => std::borrow::Cow::Owned(hex),
        None => std::borrow::Cow::Borrowed(color),
    }
}

/// `✎(color&`: the opening of colored content.
fn write_color_open(out: &mut dyn UnicodeSink, color: &str) {
    out.push_str("\u{270E}(");
    out.push_str(&unicode_math_color(color));
    out.push('&');
}

/// The LaTeX command of a math alphabet.
fn math_alphabet_name(style: TextStyle) -> &'static str {
    match style {
        TextStyle::Normal => "\\mathrm",
        TextStyle::Bold => "\\mathbf",
        TextStyle::Italic => "\\mathit",
        TextStyle::BoldItalic => "\\boldsymbol",
        TextStyle::Monospace => "\\mathtt",
        TextStyle::SansSerif => "\\mathsf",
        TextStyle::SansSerifBold => "\\mathbfsf",
        TextStyle::SansSerifItalic => "\\mathsfit",
        TextStyle::SansSerifBoldItalic => "\\mathbfsfit",
        TextStyle::DoubleStruck => "\\mathbb",
        TextStyle::Script => "\\mathcal",
        TextStyle::BoldScript => "\\mathbfcal",
        TextStyle::Fraktur => "\\mathfrak",
        TextStyle::BoldFraktur => "\\mathbffrak",
    }
}

/// The name of a text style, as LaTeX spells its text command.
fn text_style_name(style: TextStyle) -> &'static str {
    match style {
        TextStyle::Normal => "upright (\\textrm)",
        TextStyle::Bold => "bold (\\textbf)",
        TextStyle::Italic => "italic (\\textit)",
        TextStyle::BoldItalic => "bold italic",
        TextStyle::Monospace => "monospace (\\texttt)",
        TextStyle::SansSerif => "sans-serif (\\textsf)",
        TextStyle::SansSerifBold => "bold sans-serif",
        TextStyle::SansSerifItalic => "italic sans-serif",
        TextStyle::SansSerifBoldItalic => "bold italic sans-serif",
        TextStyle::DoubleStruck => "double-struck",
        TextStyle::Script => "script",
        TextStyle::BoldScript => "bold script",
        TextStyle::Fraktur => "fraktur",
        TextStyle::BoldFraktur => "bold fraktur",
    }
}

/// Write the children of a font-style scope. Readers may leave an explicit
/// row around a token run, while target normalization flattens that row. The
/// style must reach through both shapes so the builder and one-shot routes
/// emit the same UnicodeMath glyphs.
fn write_styled_children(
    out: &mut dyn UnicodeSink,
    children: &[MathNode],
    text_style: TextStyle,
    style: MathStyle,
) {
    let mut current_style = style;
    let mut previous_operator = false;
    let mut takes_prime = false;
    let mut styled_null = false;
    let mut index = 0;
    while let Some(child) = children.get(index) {
        if let MathNode::StyleSwitch(value) = child {
            current_style = MathStyle::branch_from_switch(*value);
            index += 1;
            continue;
        }
        let start = out.len();
        // Adjacent text is one run: quoted if it holds anything but letters
        // and digits, which written bare would be syntax or recovered text.
        let run = styled_text_run(&children[index..], |node| match node {
            MathNode::Text(_, text) => Some((true, text.as_str())),
            MathNode::Identifier(name) | MathNode::Number(name) => {
                Some((quotes_name(name), name.as_str()))
            },
            MathNode::Symbol(_, glyph) if !is_literal_symbol(glyph) => {
                Some((false, glyph.as_str()))
            },
            _ => None,
        });
        if run.len > 1 || run.quoted {
            let texts = children[index..index + run.len]
                .iter()
                .filter_map(|node| match node {
                    MathNode::Text(_, text)
                    | MathNode::Identifier(text)
                    | MathNode::Number(text)
                    | MathNode::Symbol(_, text) => Some((text_style, text.as_str())),
                    _ => None,
                });
            let written = write_styled_run(out, texts, run.quoted);
            separate_after_script(
                out,
                start,
                previous_operator,
                || takes_prime,
                || styled_null,
            );
            previous_operator = false;
            if written {
                takes_prime = run.quoted || run.takes_prime;
                styled_null = false;
            }
            index += run.len;
            continue;
        }
        let terminates = needs_operator_terminator(child, current_style);
        match child {
            MathNode::Identifier(s) | MathNode::Number(s) | MathNode::Text(_, s) => {
                for ch in s.chars() {
                    let styled = crate::unicode::fonts::styled_char(ch, text_style).unwrap_or(ch);
                    out.push(styled);
                }
            },
            MathNode::Row(inner) => write_styled_children(out, inner, text_style, current_style),
            MathNode::Styled(nested_style, inner) => {
                write_styled_children(out, inner, *nested_style, current_style)
            },
            _ => write_node(out, child, current_style),
        }
        if grouped_point(child, &children[index + 1..]) {
            group_point(out);
        }
        separate_after_script(
            out,
            start,
            previous_operator,
            || takes_prime,
            || styled_null,
        );
        previous_operator = terminates;
        if out.len() > start {
            takes_prime = match child {
                MathNode::Text(_, text) => text_takes_prime(text),
                _ => takes_prime_after_styled(child),
            };
            styled_null = ends_in_null_side(child, false, current_style);
        }
        index += 1;
    }
}

/// A run of text in a styled run, with the names in it the reader would keep
/// as text (`☃`): how many nodes, whether it is quoted, and whether the
/// reader takes the primes after it written bare.
struct StyledTextRun {
    len: usize,
    quoted: bool,
    takes_prime: bool,
}

/// The run of text that starts `nodes`, if `leaf` gives each node's text
/// (`true` for text, `false` for a name or number). A name joins the run
/// only where the reader keeps a character of it as text; a run without
/// text is one node, written as before.
fn styled_text_run<'a, T: 'a>(
    nodes: &'a [T],
    leaf: impl Fn(&'a T) -> Option<(bool, &'a str)>,
) -> StyledTextRun {
    let mut run = StyledTextRun {
        len: 0,
        quoted: false,
        takes_prime: true,
    };
    let mut has_text = false;
    for node in nodes {
        let Some((is_text, value)) = leaf(node) else {
            break;
        };
        if !is_text && !is_text_like(value) {
            break;
        }
        has_text |= is_text;
        // Text is quoted unless the reader keeps each of its characters as
        // text written bare (`☃`): letters and digits would be read as math
        // (`"(""x"`, not `"("x`), and function names as functions.
        run.quoted |=
            !value.chars().all(is_run_char) || (is_text && !value.chars().all(starts_text));
        if !value.is_empty() {
            run.takes_prime = text_takes_prime(value);
        }
        run.len += 1;
    }
    if !has_text {
        return StyledTextRun {
            len: 1,
            quoted: false,
            takes_prime: true,
        };
    }
    run
}

/// Whether a name or symbol in a styled run has a character the reader keeps
/// as text (`☃`), which joins the run of text it is next to.
fn is_text_like(value: &str) -> bool {
    recovers_text(value)
}

/// Write the text of a styled run, each piece in its style, quoted (with
/// `"` and `\` escaped) or bare. Returns whether anything was written.
fn write_styled_run<'a>(
    out: &mut dyn UnicodeSink,
    texts: impl Iterator<Item = (TextStyle, &'a str)>,
    quoted: bool,
) -> bool {
    // Avoid an empty pair of quotes when every character was dropped.
    let mut texts = texts
        .skip_while(|(_, s)| s.chars().all(is_unwritten_control))
        .peekable();
    if texts.peek().is_none() {
        return false;
    }
    let start = out.len();
    if quoted {
        open_quote(out);
    }
    for (text_style, text) in texts {
        for c in text.chars() {
            if quoted && matches!(c, '"' | '\\') {
                out.push('\\');
            }
            out.push(crate::unicode::fonts::styled_char(c, text_style).unwrap_or(c));
        }
    }
    if quoted {
        out.close_list('\"', start, OperandKind::Text);
    }
    out.len() > start
}

/// How a node of a list meets a script on nothing before it: the reader
/// makes such a script a leading script of the node after it, unless that
/// node is itself a script on nothing, has leading scripts, closes, or is a
/// space (see `can_be_led_math` in normalization).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LeadKind {
    /// A group of switches and a script on nothing (see
    /// [`switched_empty_base_script`]).
    Switched,
    /// A script on nothing.
    Script,
    /// Written as nothing: a switch, or a group of nothing but switches.
    Switch,
    /// Takes no leading script.
    Apart,
    /// Takes a leading script.
    Led,
}

fn lead_kind(node: &MathNode) -> LeadKind {
    match node {
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. }
            if matches!(&**base, MathNode::Row(c) if c.is_empty()) =>
        {
            LeadKind::Script
        },
        MathNode::Row(children) if switched_empty_base_script(children) => LeadKind::Switched,
        MathNode::StyleSwitch(_) | MathNode::SizeSwitch(_) => LeadKind::Switch,
        MathNode::Row(children)
            if children.iter().all(|child| {
                matches!(child, MathNode::StyleSwitch(_) | MathNode::SizeSwitch(_))
            }) =>
        {
            LeadKind::Switch
        },
        MathNode::PreScripts { .. }
        | MathNode::Symbol(SymbolKind::Close, _)
        | MathNode::Space(_)
        | MathNode::ExplicitSpace { .. }
        | MathNode::LineBreak => LeadKind::Apart,
        _ => LeadKind::Led,
    }
}

fn lead_kind_c(arena: &AstArena, id: NodeId) -> LeadKind {
    match *arena.node(id) {
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
            if matches!(*arena.node(base), CompactNode::Row(span) if span.is_empty()) =>
        {
            LeadKind::Script
        },
        CompactNode::Row(span) if switched_empty_base_script_c(arena, span) => LeadKind::Switched,
        CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) => LeadKind::Switch,
        CompactNode::Row(span)
            if arena.children(span).iter().all(|&child| {
                matches!(
                    *arena.node(child),
                    CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_)
                )
            }) =>
        {
            LeadKind::Switch
        },
        CompactNode::PreScripts { .. }
        | CompactNode::Symbol(SymbolKind::Close, _)
        | CompactNode::Space(_)
        | CompactNode::Newline => LeadKind::Apart,
        _ => LeadKind::Led,
    }
}

/// Whether `id` may be a script on nothing to group (see
/// [`groups_script_c`]): a script on an empty base, or a group that starts
/// or ends with a switch.
#[inline]
fn may_group_script_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => {
            matches!(*arena.node(base), CompactNode::Row(span) if span.is_empty())
        },
        // A group of switches and one script has a switch at one end.
        CompactNode::Row(span) => {
            let children = arena.children(span);
            let switch = |id: &NodeId| {
                matches!(
                    *arena.node(*id),
                    CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_)
                )
            };
            children.len() > 1
                && (children.first().is_some_and(switch) || children.last().is_some_and(switch))
        },
        _ => false,
    }
}

/// Whether the node at `index` of `children` is a script on nothing written
/// in a group of its own (see [`grouped_scripts`], which finds only those),
/// found for the whole list (`grouped`) when the first is asked about.
#[inline(never)]
fn groups_script_c(
    arena: &AstArena,
    children: &[NodeId],
    index: usize,
    grouped: &mut Option<SmallVec<[usize; 2]>>,
) -> bool {
    next_grouped(
        grouped.get_or_insert_with(|| {
            let kinds: SmallVec<[LeadKind; 8]> =
                children.iter().map(|&id| lead_kind_c(arena, id)).collect();
            grouped_scripts(&kinds)
        }),
        index,
    )
}

/// How a list wrote its last node, for whether it ends in a null side.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LastWritten {
    Plain,
    /// A side or separator of a pair of delimiters of fixed size.
    Paired,
    /// Primes between null sides (see [`fence_primes`]).
    FencedPrimes,
}

/// Whether the list still follows an n-ary operator with an operator
/// n-aryand after `id` (see [`is_operator_nary`]): `id` is primes written
/// between null sides (`primes`), another such n-ary, or a group of
/// switches written as nothing.
#[cold]
#[inline(never)]
fn stays_after_operator_nary_c(arena: &AstArena, id: NodeId, primes: bool) -> bool {
    primes || is_operator_nary_c(arena, id) || writes_nothing_c(arena, id)
}

/// Whether `node` is a group of switches, written as nothing.
#[cold]
#[inline(never)]
fn writes_nothing(node: &MathNode) -> bool {
    lead_kind(node) == LeadKind::Switch
}

/// [`writes_nothing`] in the compact AST.
#[cold]
#[inline(never)]
fn writes_nothing_c(arena: &AstArena, id: NodeId) -> bool {
    lead_kind_c(arena, id) == LeadKind::Switch
}

/// The script on nothing of a group of switches written as that script
/// (see [`group_script`]).
#[cold]
#[inline(never)]
fn grouped_row_script(children: &[MathNode]) -> Option<&MathNode> {
    children
        .iter()
        .find(|child| lead_kind(child) == LeadKind::Script)
}

/// [`grouped_row_script`] in the compact AST.
#[cold]
#[inline(never)]
fn grouped_row_script_c(arena: &AstArena, span: crate::ast::compact::NodeSpan) -> Option<NodeId> {
    arena
        .children(span)
        .iter()
        .copied()
        .find(|&child| lead_kind_c(arena, child) == LeadKind::Script)
}

/// Whether `index` is the next of the indices `grouped` (in decreasing
/// order, as [`grouped_scripts`] finds them), asked in increasing order:
/// those before it are dropped, so a list is gone through once.
#[inline]
fn next_grouped(grouped: &mut SmallVec<[usize; 2]>, index: usize) -> bool {
    while let Some(&last) = grouped.last() {
        if last > index {
            return false;
        }
        grouped.pop();
        if last == index {
            return true;
        }
    }
    false
}

/// Give the script on nothing written from `start` on, in a run of a math
/// alphabet with `rest` after it, a base of its own (see [`group_script`]),
/// ended by a blank where that base is two empty atoms, or where text is
/// next, as a list sets text apart from a group before it (`〖〖〗^2〗 "t"`).
/// Returns whether that base is a group around the script, which ends as
/// a group does.
#[cold]
#[inline(never)]
fn group_styled_script(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    start: usize,
    rest: &[NodeId],
) -> bool {
    let base = grouped_base(out, arena);
    let text_next = || {
        rest.iter()
            .map(|&id| arena.node(id))
            .find(|node| {
                !matches!(
                    node,
                    CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_)
                )
            })
            .is_some_and(|node| matches!(node, CompactNode::Text(..)))
    };
    let empty_atoms = group_script(out, start, base == GroupedBase::EmptyAtoms);
    if empty_atoms || text_next() {
        out.push(' ');
    }
    !empty_atoms
}

/// Write a script on nothing in a group of its own (see
/// [`grouped_scripts`]), written at `out[start..]` (`〖〗^m`),
/// with a base of two empty atoms (`〖\u{200B}\u{200B}〗^m`): the script
/// then leads nothing after it and is spaced as an ordinary atom, where a
/// group around it (`〖〖〗^m〗`) would nest the script deeper. Returns
/// whether the script was so written, not grouped.
#[cold]
#[inline(never)]
fn group_script(out: &mut dyn UnicodeSink, start: usize, base: bool) -> bool {
    if base && out[start..].starts_with("〖〗") {
        out.insert_str(start + '〖'.len_utf8(), "\u{200B}\u{200B}");
        true
    } else {
        out.insert(start, '〖');
        out.push('〗');
        false
    }
}

/// [`ends_in_script_on_nothing_c`] of a heap node.
fn ends_in_script_on_nothing(mut node: &MathNode) -> bool {
    loop {
        match node {
            MathNode::Row(children) => {
                let Some(last) = children
                    .iter()
                    .rev()
                    .find(|child| !matches!(child, MathNode::StyleSwitch(_)))
                else {
                    return false;
                };
                node = last;
            },
            MathNode::Subscript { base, .. }
            | MathNode::Superscript { base, .. }
            | MathNode::SubSup { base, .. } => {
                return matches!(&**base, MathNode::Row(c) if c.is_empty());
            },
            _ => return false,
        }
    }
}

/// Whether the group `id` ends, as written in line, with a script on nothing:
/// its last node that is not a switch, or a group's in turn.
#[cold]
#[inline(never)]
fn ends_in_script_on_nothing_c(arena: &AstArena, mut id: NodeId) -> bool {
    loop {
        match *arena.node(id) {
            CompactNode::Row(span) => {
                let Some(&last) = arena.children(span).iter().rev().find(|&&child| {
                    !matches!(
                        *arena.node(child),
                        CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_)
                    )
                }) else {
                    return false;
                };
                id = last;
            },
            _ => return is_script_on_nothing_c(arena, id),
        }
    }
}

/// Whether the first node in `rest` that is not a switch is written
/// starting with a letter, digit or function name (`y`, `2`, `sin`, `y^2`),
/// which the writer sets apart from an n-aryand with a space.
fn starts_alphanumeric_after_c(arena: &AstArena, rest: &[NodeId]) -> bool {
    let Some(&first) = rest
        .iter()
        .find(|&&id| lead_kind_c(arena, id) != LeadKind::Switch)
    else {
        return false;
    };
    let mut id = first;
    loop {
        match *arena.node(id) {
            CompactNode::Identifier(_) | CompactNode::Number(_) | CompactNode::Operator { .. } => {
                return true;
            },
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. } => id = base,
            _ => return false,
        }
    }
}

/// Whether the first of `rest`, the nodes after one in a list, that is
/// written as something takes a script on nothing before it as its leading
/// script (see [`LeadKind`]).
#[cold]
#[inline(never)]
fn leads_after_c(arena: &AstArena, rest: &[NodeId]) -> bool {
    rest.iter()
        .map(|&id| lead_kind_c(arena, id))
        .find(|&kind| kind != LeadKind::Switch)
        == Some(LeadKind::Led)
}

/// Whether a symbol of a list is written as its glyph: not a literal
/// (`\/`), a name to quote, a separator glyph (see [`fixed_middle`]) or an
/// ordinary run of operator glyphs (see [`is_ordinary_glyph_run`]).
#[inline]
fn writes_bare_symbol(kind: SymbolKind, glyph: &str) -> bool {
    !is_literal_symbol(glyph)
        && (kind != SymbolKind::Ordinary
            || fixed_middle(kind, glyph).is_none() && !is_ordinary_glyph_run(kind, glyph))
        && !quotes_name(glyph)
}

/// The pairs of delimiters of fixed size of a list around its nodes, asked
/// of each in order (see [`PairsAround::within`]).
#[derive(Default)]
struct PairsAround {
    /// The sides of the pairs followed, in order.
    sides: usize,
    /// The pairs open after them.
    open: usize,
}

impl PairsAround {
    /// Whether the node at `index` of `ids`, at or past every node asked
    /// before, is between a pair of delimiters of fixed size of `paired`,
    /// the pairs of the list. Each side is followed once.
    #[cold]
    #[inline(never)]
    fn within(&mut self, arena: &AstArena, ids: &[NodeId], paired: &Pairs, index: usize) -> bool {
        while let Some(&side) = paired.get(self.sides)
            && side < index
        {
            if fixed_delimiter_c(arena, ids[side]).is_some_and(|side| side.opens == Some(true)) {
                self.open += 1;
            } else {
                self.open = self.open.saturating_sub(1);
            }
            self.sides += 1;
        }
        self.open > 0
    }
}

/// Whether a symbol of a list, between a pair of delimiters of fixed size,
/// is written with its separator mark (`║+`), as [`write_symbol_c`] does.
fn marks_in_pair(kind: SymbolKind, glyph: &str) -> bool {
    // Not written as its glyph (see `writes_bare_symbol`) unless ordinary.
    (kind == SymbolKind::Ordinary || is_literal_symbol(glyph) || quotes_name(glyph))
        && pair_middle(kind, glyph).is_some()
}

/// Write a symbol of a list that is not written as its glyph: in a pair of
/// delimiters of fixed size (`within`) a separator glyph with its mark
/// (`║0`), which is reported, and otherwise as [`write_node_c`] does.
#[cold]
#[inline(never)]
fn write_symbol_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
    within: bool,
) -> bool {
    if within
        && let CompactNode::Symbol(kind, sid) = *arena.node(id)
        && let Some(glyph) = pair_middle(kind, arena.str_val(sid))
    {
        out.push('║');
        out.push(glyph);
        return true;
    }
    write_node_c(out, arena, id, style);
    false
}

/// The indices of the scripts on nothing of a list (`kinds`) to write in a
/// group of their own. A group of dropped switches around one (`{\tiny{}^m}`)
/// is written as the script alone, which would lead what follows
/// (`{\tiny{}^m}a`), so it is grouped when what follows is written as
/// something it would lead (`〖〖〗^m〗 a`). That group would in turn be led
/// by a script on nothing before it, which is then grouped too, and so on
/// back. A group of nothing but switches is written as nothing.
#[cold]
#[inline(never)]
fn grouped_scripts(kinds: &[LeadKind]) -> SmallVec<[usize; 2]> {
    let mut grouped = SmallVec::new();
    // Whether what follows, as written, takes a leading script, and whether
    // it is a group written for a switched script.
    let mut led = false;
    let mut wrapped_next = false;
    for (index, &kind) in kinds.iter().enumerate().rev() {
        let wrap = match kind {
            LeadKind::Switch => continue,
            LeadKind::Switched => led,
            LeadKind::Script => wrapped_next,
            LeadKind::Apart | LeadKind::Led => false,
        };
        if wrap {
            grouped.push(index);
        }
        led = wrap || kind == LeadKind::Led;
        // A group written for a script is itself led by a script on nothing
        // before it (`〖〖〗^i〗〖〖〗^j〗〖〖〗^m〗 a`).
        wrapped_next = wrap;
    }
    grouped
}

/// Whether `children` are style or size switches, which are not written,
/// and one script on an empty base: written alone in a list it is the
/// prescript of the operand that follows (`{\tiny{}^m}a`), so there it is
/// grouped (`〖〖〗^m〗a`), and not before another script on nothing, which
/// it stays apart from (`〖〗^m〖〗^n`).
fn switched_empty_base_script(children: &[MathNode]) -> bool {
    let mut switched = false;
    let mut written = None;
    for child in children {
        match child {
            MathNode::StyleSwitch(_) | MathNode::SizeSwitch(_) => switched = true,
            _ if written.is_some() => return false,
            child => written = Some(child),
        }
    }
    switched
        && matches!(written, Some(
            MathNode::Subscript { base, .. }
            | MathNode::Superscript { base, .. }
            | MathNode::SubSup { base, .. }
        ) if matches!(&**base, MathNode::Row(c) if c.is_empty()))
}

fn switched_empty_base_script_c(arena: &AstArena, span: crate::NodeSpan) -> bool {
    let mut switched = false;
    let mut written = None;
    for &child in arena.children(span) {
        match *arena.node(child) {
            CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) => switched = true,
            _ if written.is_some() => return false,
            _ => written = Some(child),
        }
    }
    switched
        && written.is_some_and(|id| match *arena.node(id) {
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. } => {
                matches!(*arena.node(base), CompactNode::Row(span) if span.is_empty())
            },
            _ => false,
        })
}

fn parenthesized(out: &mut dyn UnicodeSink, write: impl FnOnce(&mut dyn UnicodeSink)) {
    let start = out.open_list('(');
    write(out);
    out.close_list(')', start, OperandKind::Parentheses);
}

fn invisible_group(out: &mut dyn UnicodeSink, write: impl FnOnce(&mut dyn UnicodeSink)) {
    let start = out.open_list('〖');
    write(out);
    out.close_list('〗', start, OperandKind::Invisible);
}

// A parenthesized radical is complete. A bare one may still take
// letters that follow it (√xy), so leave those in the same count.
fn close_radical(out: &mut dyn UnicodeSink, start: usize) {
    let root = &out[start..];
    if root.starts_with("√(") || root.starts_with("∛(") || root.starts_with("∜(") {
        out.closed(start, OperandKind::Root);
    }
}

// Operator names are written verbatim. A separator in one can change
// a matrix's shape.
#[inline]
fn write_verbatim(out: &mut dyn UnicodeSink, name: &str) {
    // Most names hold only letters, digits and points.
    if name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.') {
        out.push_str(name);
    } else {
        write_verbatim_syntax(out, name);
    }
}

#[cold]
#[inline(never)]
fn write_verbatim_syntax(out: &mut dyn UnicodeSink, name: &str) {
    if name.chars().any(|c| {
        matches!(c, '@' | '&' | '"' | '\\' | '├' | '┤')
            || crate::reader::unicode_math::is_literal_delimiter(c)
    }) {
        out.verbatim_syntax();
    }
    out.push_str(name);
}

fn write_node(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    if out.stopped() {
        return;
    }
    match node {
        MathNode::Number(s) => push_word(out, s),
        MathNode::Identifier(s) => write_identifier(out, s),
        MathNode::Operator(attr) => write_verbatim(out, &attr.name),
        // A literal solidus is quoted: `/` alone is the fraction operator
        // (UTN #28 sections 2.1 and 3.2).
        MathNode::Symbol(_, s) if is_literal_symbol(s) => write_literal(out, s),
        // As a name (`′\┤0`).
        MathNode::Symbol(_, s) if quotes_name(s) => write_quoted_text(out, s),
        MathNode::Symbol(kind, s) if fixed_middle(*kind, s).is_some() => write_lone_middle(out, s),
        MathNode::Symbol(kind, s) if is_ordinary_glyph_run(*kind, s) => {
            write_glyph_run_group(out, s)
        },
        MathNode::Symbol(_, s) => out.push_str(s),
        MathNode::Text(_, s) => write_quoted_text(out, s),
        MathNode::StyleSwitch(_) | MathNode::SizeSwitch(_) | MathNode::LineBreak => {},
        MathNode::Attributed { content, .. } => write_node(out, content, style),
        MathNode::Space(r) => {
            write_unicode_space(out, *r);
        },
        MathNode::ExplicitSpace { width, basis } => {
            write_unicode_space(
                out,
                crate::ast::style::local_space_width(*width, Some(*basis), style),
            );
        },
        MathNode::Rule { .. } => {},

        MathNode::Row(children) => write_nodes_with_style(out, children, style),
        // Plain text, then each possible argument in parentheses.
        MathNode::UndefinedCommand { name, arguments } => {
            write_undefined_command_name(out, name);
            for argument in arguments {
                parenthesized(out, |out| write_nodes_with_style(out, argument, style));
            }
        },

        MathNode::Fenced {
            open,
            close,
            content,
        } => {
            if open == "{"
                && close.is_empty()
                && let Some(array) = cases_array(content)
            {
                // UTN #28's cases operator keeps the table structure while
                // avoiding the unmatched left brace that the LaTeX shape
                // uses internally (`Ⓒ(value&condition@…)`).
                write_heap_table(out, array, 'Ⓒ');
                return;
            }
            let explicit = !is_bracket_pair(open, close);
            let fence = out.len();
            write_fence_side(out, explicit.then_some('├'), open);
            let start = out.len();
            let mut segment: SmallVec<[&MathNode; 8]> = SmallVec::new();
            for item in content {
                match item {
                    FencedItem::Element(node) => segment.push(node),
                    // A `\middle` delimiter starts a new segment, with the
                    // fence's style.
                    FencedItem::Middle(delim) => {
                        write_nodes_tracking(out, &segment, style, None);
                        segment.clear();
                        write_middle(out, delim);
                    },
                }
            }
            write_nodes_tracking(out, &segment, style, None);
            if let Some(FencedItem::Element(first)) = content.first()
                && operand_edge(first) == OperandEdge::Fraction
            {
                separate_bar_content(out, start);
            }
            write_fence_side(out, explicit.then_some('┤'), close);
            if !explicit || writes_explicit_side(open) && writes_explicit_side(close) {
                out.closed(fence, OperandKind::Parentheses);
            }
        },

        MathNode::Subscript { base, sub } => {
            write_script_base(out, base, style);
            if has_forced_operator_limits(base, style) {
                out.push('┬');
            } else {
                out.push('_');
            }
            write_script_arg(out, sub, style.sub());
        },

        MathNode::Superscript { base, sup } => {
            write_script_base(out, base, style);
            if !has_forced_operator_limits(base, style)
                && let Some((primes, rest)) = prime_superscript(base, sup)
            {
                // UTN #28 section 3.10: `x′`, `x′′`, `x′^c` (LaTeX `x'^c`).
                for prime in primes {
                    write_node(out, prime, style.sup());
                }
                if let Some(rest) = rest {
                    out.push('^');
                    write_script_arg(out, rest, style.sup());
                }
                return;
            }
            out.push(if has_forced_operator_limits(base, style) {
                '┴'
            } else {
                '^'
            });
            write_script_arg(out, sup, style.sup());
        },

        MathNode::SubSup { base, sub, sup } => {
            // `x′_1^(n-1)`: primes inside the superscript would merge into
            // its row.
            if !has_forced_operator_limits(base, style)
                && let Some((primes, Some(rest))) = prime_superscript(base, sup)
                && !matches!(
                    select_mathchoice(rest, style),
                    MathNode::Identifier(_) | MathNode::Number(_) | MathNode::Symbol(..)
                )
            {
                write_script_base(out, base, style);
                for prime in primes {
                    write_node(out, prime, style.sup());
                }
                out.push('_');
                write_script_arg(out, sub, style.sub());
                out.push('^');
                write_script_arg(out, rest, style.sup());
                return;
            }
            write_script_base(out, base, style);
            out.push(if has_forced_operator_limits(base, style) {
                '┬'
            } else {
                '_'
            });
            write_script_arg(out, sub, style.sub());
            out.push(if has_forced_operator_limits(base, style) {
                '┴'
            } else {
                '^'
            });
            write_script_arg(out, sup, style.sup());
        },

        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            // UTN #28 section 3.3: `(_sub^sup)base`.
            out.push('(');
            if let Some(sub) = pre_sub {
                out.push('_');
                write_script_arg(out, sub, style.sub());
            }
            if let Some(sup) = pre_sup {
                out.push('^');
                write_script_arg(out, sup, style.sup());
            }
            out.push(')');
            // The reader takes one operand as the base: group a word, a row
            // or a fraction (`(_1)〖xy〗`), and `(_1)` with nothing after it
            // is not a prescript.
            let grouped = match select_mathchoice(base, style) {
                MathNode::Identifier(name) => name.chars().nth(1).is_some(),
                MathNode::Row(children) => !children.is_empty(),
                // `(_1)a/b` is a fraction with a prescripted numerator.
                MathNode::Fraction { .. } => true,
                _ => false,
            };
            let start = out.len();
            if grouped {
                out.push('〖');
            }
            // Its n-aryand must end with the base (`(^′)∑ 〖log〗 x`).
            let selected = select_mathchoice(base, style);
            if matches!(selected, MathNode::Nary { .. }) {
                write_nary(out, selected, style, true);
            } else {
                write_node(out, base, style);
            }
            if grouped {
                out.push('〗');
            } else {
                group_null_operand(out, start, false);
            }
        },

        // UTN #28 section 3.8: a brace is a prefix operator (`⏞(a+b)`).
        MathNode::Overscript {
            base,
            over: mark,
            movable_limits: false,
        } if heap_brace(mark, true) => {
            write_brace(out, mark, base, style);
        },
        MathNode::Underscript {
            base,
            under: mark,
            movable_limits: false,
        } if heap_brace(mark, false) => {
            write_brace(out, mark, base, style);
        },
        MathNode::Overscript {
            base,
            over,
            movable_limits,
        } => {
            write_bound_base(out, base, style);
            write_bound(
                out,
                AccentPosition::Above,
                *movable_limits,
                is_overunder_line_node(over),
                |out| write_script_arg(out, over, style.sup()),
            );
        },
        MathNode::Underscript {
            base,
            under,
            movable_limits,
        } => {
            write_bound_base(out, base, style);
            write_bound(
                out,
                AccentPosition::Below,
                *movable_limits,
                is_overunder_line_node(under),
                |out| write_script_arg(out, under, style.sub()),
            );
        },
        MathNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => {
            write_bound_base(out, base, style);
            write_bound(
                out,
                AccentPosition::Below,
                *movable_limits,
                is_overunder_line_node(under),
                |out| write_script_arg(out, under, style.sub()),
            );
            write_bound(
                out,
                AccentPosition::Above,
                *movable_limits,
                is_overunder_line_node(over),
                |out| write_script_arg(out, over, style.sup()),
            );
        },

        MathNode::Fraction {
            num,
            den,
            kind,
            thickness,
        } => {
            let style = kind.forced_style().unwrap_or(style);
            let kind = crate::ast::length::without_thickness(*kind, *thickness).0;
            write_fraction_arg(out, num, style.fracnum());
            out.push(fraction_operator(kind));
            let start = out.len();
            write_fraction_arg(out, den, style.fracden());
            group_negatable(out, start);
        },

        MathNode::Sqrt(inner) => {
            let root = out.len();
            out.push('\u{221A}');
            write_paren_if_complex(out, inner, style.cramped());
            close_radical(out, root);
        },

        MathNode::Root { index, radicand } => {
            let root = out.len();
            // Use cube root symbol for index=3, fourth root for index=4
            match index.as_ref() {
                MathNode::Number(s) if s == "3" => {
                    out.push('\u{221B}');
                    write_paren_if_complex(out, radicand, style.cramped());
                },
                MathNode::Number(s) if s == "4" => {
                    out.push('\u{221C}');
                    write_paren_if_complex(out, radicand, style.cramped());
                },
                _ => {
                    // General nth root: √(n&radicand) notation
                    out.push('\u{221A}');
                    out.push('(');
                    let start = out.len();
                    write_node(out, index, style.sup().sup());
                    group_null_operand(out, start, false);
                    out.closed(start, OperandKind::Part);
                    out.push('&');
                    let start = out.len();
                    write_node(out, radicand, style.cramped());
                    group_null_operand(out, start, false);
                    out.closed(start, OperandKind::Part);
                    out.push(')');
                },
            }
            close_radical(out, root);
        },

        MathNode::Nary { .. } => write_nary(out, node, style, false),

        MathNode::Accent {
            base,
            accent,
            position,
            ..
        } => {
            let start = out.len();
            write_accent_base(out, base, style);
            if out.len() == start {
                out.push_str("〖〗");
            }
            if !is_unicode_combining_accent(*accent) {
                out.push(match position {
                    AccentPosition::Above => '┴',
                    AccentPosition::Below => '┬',
                });
            }
            out.push(*accent);
        },

        MathNode::Array { .. } | MathNode::Matrix { .. } | MathNode::NativeArray { .. } => {
            write_heap_table(
                out,
                node,
                if is_equation_array_heap(node) {
                    '█'
                } else {
                    '■'
                },
            );
        },

        MathNode::Phantom(inner, kind) => {
            out.push(phantom_sign(*kind));
            write_paren_if_complex(out, inner, style);
        },

        MathNode::Boxed {
            content,
            bg_color,
            border_color,
            shape,
            ..
        } if crate::css_colors::paint::omit_transparent_box(
            bg_color.as_deref().unwrap_or(""),
            border_color.as_deref().unwrap_or(""),
            *shape,
        ) =>
        {
            write_node(out, content, style);
        },
        MathNode::Boxed { content: inner, .. } => {
            out.push('\u{25AD}'); // rectangle
            write_paren_if_complex(out, inner, style);
        },
        MathNode::Actuarial { content: inner, .. } => {
            let start = out.len();
            out.push('\u{25AD}');
            out.push('(');
            out.push_str("6&");
            write_node(out, inner, style);
            out.close_list(')', start, OperandKind::Box);
        },

        MathNode::Cancel { stroke, content } => {
            let start = out.len();
            write_masked_open(out, cancel_mask(*stroke));
            write_node(out, content, style);
            out.close_list(')', start, OperandKind::Box);
        },

        // A delimiter of a TeX size is written `├1(┤ `; any other scaled
        // content is written at its own size.
        MathNode::Scaled { content, .. } => match fixed_delimiter(node) {
            Some(delimiter) => delimiter.write(out, true),
            None => write_node(out, content, style),
        },
        MathNode::RaiseBox { content, .. } => {
            write_node(out, content, style);
        },

        MathNode::Styled(text_style, children) => {
            // Apply Unicode math alphabet mapping
            write_styled_children(out, children, *text_style, style);
        },
        MathNode::Color { color, content } if is_unicode_math_color(color) => {
            let start = out.len();
            write_color_open(out, color);
            write_node(out, content, style);
            out.close_list(')', start, OperandKind::Box);
        },
        MathNode::Color { content, .. } => write_node(out, content, style),
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            let branch = style.choose(display, text, script, script_script);
            write_node(out, branch, style);
        },
        // A group, and an inner atom, are written in an explicit invisible
        // group, which reads back as TeX's group: without its brackets the
        // content would merge into what is around it (`〖+〗`).
        MathNode::MathAtom { atom_type, content } if bracketed_atom(*atom_type, content) => {
            invisible_group(out, |out| write_node(out, content, style));
        },
        // A grouped space is read back as an ordinary atom around it.
        MathNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } if matches!(**content, MathNode::Space(_)) => {
            invisible_group(out, |out| write_node(out, content, style));
        },
        MathNode::MathAtom { atom_type, content } => {
            let start = out.len();
            write_node(out, content, style);
            // An empty ordinary atom keeps what is around it apart.
            if *atom_type == MathAtomType::Ord && out.len() == start {
                out.push(ZERO_WIDTH_SPACE);
            }
        },
        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            write_node(out, content, style)
        },
        MathNode::StructuredOperator { content, .. } => {
            // UnicodeMath's invisible grouping delimiters preserve the
            // operator body as one script base. The form itself is carried by
            // the ordinary or forced script markers emitted by the parent.
            let grouped = structured_content_needs_group(content);
            if grouped {
                out.push('〖');
            }
            write_structured_content(out, content, style);
            if grouped {
                out.push('〗');
            }
        },
        MathNode::Reflect { content, .. } => write_node(out, content, style),
    }
}

fn structured_content_needs_group(node: &MathNode) -> bool {
    match node {
        MathNode::Row(children) => children.len() > 1,
        MathNode::Styled(_, children) => children.len() > 1,
        MathNode::Color { content, .. }
        | MathNode::MathAtom { content, .. }
        | MathNode::StructuredOperator { content, .. } => structured_content_needs_group(content),
        MathNode::Accent { accent, .. } => !is_unicode_combining_accent(*accent),
        MathNode::Overscript { over, .. } => !is_overunder_line_node(over),
        MathNode::Underscript { under, .. } => !is_overunder_line_node(under),
        MathNode::UnderOver { .. } => true,
        MathNode::Fraction { .. }
        | MathNode::Subscript { .. }
        | MathNode::Superscript { .. }
        | MathNode::SubSup { .. } => false,
        _ => false,
    }
}

fn write_structured_nodes_with_style(
    out: &mut dyn UnicodeSink,
    nodes: &[MathNode],
    style: MathStyle,
) {
    let mut current_style = style;
    let mut wrote_node = false;
    let mut previous_operator = false;
    let mut takes_prime = false;
    // The node written last, asked lazily whether it takes a prime and
    // whether it ends in a null fence side.
    let mut last = None;
    let mut edge = OperandEdge::Break;
    let mut identifier_run = String::new();
    for (index, node) in nodes.iter().enumerate() {
        if let MathNode::StyleSwitch(value) = node {
            if !identifier_run.is_empty() {
                write_structured_identifier_run(out, &identifier_run);
                identifier_run.clear();
                wrote_node = true;
                previous_operator = false;
                takes_prime = true;
                last = None;
                edge = OperandEdge::Operand;
            }
            current_style = MathStyle::branch_from_switch(*value);
            continue;
        }
        if let MathNode::Identifier(value) = node {
            identifier_run.push_str(value);
            continue;
        }
        if !identifier_run.is_empty() {
            write_structured_identifier_run(out, &identifier_run);
            identifier_run.clear();
            wrote_node = true;
            previous_operator = false;
            takes_prime = true;
            last = None;
            edge = OperandEdge::Operand;
        }
        if wrote_node
            && !matches!(node, MathNode::Text(_, _))
            && !after_opening(out)
            && needs_space_before_with_style(node, current_style)
        {
            out.push(' ');
        }
        let start = out.len();
        write_structured_content(out, node, current_style);
        if grouped_point(node, &nodes[index + 1..]) {
            group_point(out);
        }
        let current = operand_edge(select_mathchoice(node, current_style));
        separate_following_operand(
            out,
            start,
            || previous_operator,
            || takes_prime && last.is_none_or(|(node, _)| takes_prime_after(node)),
            || last.is_some_and(|(node, style)| ends_in_null_side(node, false, style)),
            || {
                (
                    last.is_some_and(|(node, _)| ends_in_ordinary_point(node)),
                    is_ordinary_point(node),
                )
            },
            edge,
            current,
        );
        previous_operator = needs_operator_terminator(node, current_style);
        takes_prime = true;
        last = Some((node, current_style));
        edge = current;
        wrote_node = true;
    }
    if !identifier_run.is_empty() {
        write_structured_identifier_run(out, &identifier_run);
    }
}

fn write_structured_identifier_run(out: &mut dyn UnicodeSink, value: &str) {
    // Normalization can turn a row of letters into one Identifier. Both
    // representations must remain one operand when a decoration follows.
    if value.is_empty() {
        return;
    }
    let single = value.chars().nth(1).is_none();
    let function = || {
        crate::unicode::symbols::unicode_math_operator_prefix(value)
            .is_some_and(|(word, _)| word == value)
    };
    let styled = || {
        !value.is_ascii()
            && value
                .chars()
                .all(|ch| crate::unicode::fonts::unstyled_char(ch).is_some())
    };
    if single || function() || styled() {
        out.push_str(value);
    } else {
        open_quote(out);
        out.push_str(value);
        out.push('"');
    }
}

fn write_accent(
    out: &mut dyn UnicodeSink,
    base: &MathNode,
    accent: char,
    position: AccentPosition,
    style: MathStyle,
) {
    if !is_unicode_combining_accent(accent) {
        write_structured_decorated_base(out, base, style);
        out.push(match position {
            AccentPosition::Above => '┴',
            AccentPosition::Below => '┬',
        });
        out.push(accent);
    } else {
        write_structured_decorated_base(out, base, style);
        out.push(accent);
    }
}

fn is_unicode_combining_accent(accent: char) -> bool {
    matches!(accent, '\u{0300}'..='\u{036F}' | '\u{20D0}'..='\u{20FF}')
}

fn structured_decorated_base_needs_group(node: &MathNode) -> bool {
    match node {
        MathNode::Row(children) | MathNode::Styled(_, children) => children.len() > 1,
        MathNode::Fraction { .. }
        | MathNode::Subscript { .. }
        | MathNode::Superscript { .. }
        | MathNode::SubSup { .. }
        | MathNode::Underscript { .. }
        | MathNode::Overscript { .. }
        | MathNode::UnderOver { .. }
        | MathNode::Accent { .. }
        | MathNode::StructuredOperator { .. } => true,
        MathNode::MathAtom { atom_type, content } if bracketed_atom(*atom_type, content) => false,
        // Parentheses before an accent or a bound would group its content
        // (UTN #28 section 3.10).
        MathNode::Fenced { open, close, .. } => open == "(" && close == ")",
        MathNode::Color { color, .. } if is_unicode_math_color(color) => false,
        MathNode::Color { content, .. } | MathNode::MathAtom { content, .. } => {
            structured_decorated_base_needs_group(content)
        },
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => [display, text, script, script_script]
            .into_iter()
            .any(|branch| structured_decorated_base_needs_group(branch)),
        _ => false,
    }
}

fn write_structured_decorated_base(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    if structured_decorated_base_needs_group(node) {
        invisible_group(out, |out| write_structured_content(out, node, style));
    } else {
        write_structured_content(out, node, style);
    }
}

/// Write a bound in a structured body. A run of letters and digits is one
/// script operand (UTN #28 section 2.2) and is written as is (`┴nⅆx`), not
/// quoted as text.
fn write_structured_bound(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    match node {
        MathNode::Identifier(name) if reads_as_script_run(name) => out.push_str(name),
        MathNode::Row(children) if write_simple_script(out, script_items(children)) => {},
        MathNode::Row(children) if children.len() > 1 => write_script_arg(out, node, style),
        MathNode::Subscript { .. }
        | MathNode::Superscript { .. }
        | MathNode::SubSup { .. }
        | MathNode::Underscript { .. }
        | MathNode::Overscript { .. }
        | MathNode::UnderOver { .. } => write_script_arg(out, node, style),
        _ => write_structured_content(out, node, style),
    }
}

/// Compact counterpart of [`write_structured_bound`].
fn write_structured_bound_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
) {
    match *arena.node(id) {
        CompactNode::Identifier(sid) if reads_as_script_run(arena.str_val(sid)) => {
            out.push_str(arena.str_val(sid));
        },
        CompactNode::Row(span) if write_simple_script(out, script_items_c(arena, span)) => {},
        CompactNode::Row(span) if arena.children(span).len() > 1 => {
            write_script_arg_c(out, arena, id, style);
        },
        CompactNode::Subscript { .. }
        | CompactNode::Superscript { .. }
        | CompactNode::SubSup { .. }
        | CompactNode::Underscript { .. }
        | CompactNode::Overscript { .. }
        | CompactNode::UnderOver { .. } => write_script_arg_c(out, arena, id, style),
        _ => write_structured_content_c(out, arena, id, style),
    }
}

/// Write a structured operator's body without introducing the literal
/// parentheses used by ordinary UnicodeMath grouping. Decorations and nested
/// rows remain linear and can be recovered by the UnicodeMath parser.
fn write_structured_content(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    match node {
        MathNode::Identifier(value) => write_structured_identifier_run(out, value),
        MathNode::Row(children) => write_structured_nodes_with_style(out, children, style),
        // UTN #28 section 3.8: a brace is a prefix operator (`⏞("rate")`).
        MathNode::Overscript {
            base,
            over: mark,
            movable_limits: false,
        }
        | MathNode::Underscript {
            base,
            under: mark,
            movable_limits: false,
        } if heap_brace(mark, matches!(node, MathNode::Overscript { .. })) => {
            if let MathNode::Symbol(_, glyph) = &**mark {
                out.push_str(glyph);
            }
            parenthesized(out, |out| write_structured_content(out, base, style));
        },
        MathNode::Overscript {
            base,
            over,
            movable_limits,
        } => {
            if is_overunder_line_node(over) || ends_in_bound(base) {
                write_structured_decorated_base(out, base, style);
            } else {
                write_structured_content(out, base, style);
            }
            write_bound(
                out,
                AccentPosition::Above,
                *movable_limits,
                is_overunder_line_node(over),
                |out| {
                    write_structured_bound(out, over, style.sup());
                },
            );
        },
        MathNode::Underscript {
            base,
            under,
            movable_limits,
        } => {
            if is_overunder_line_node(under) || ends_in_bound(base) {
                write_structured_decorated_base(out, base, style);
            } else {
                write_structured_content(out, base, style);
            }
            write_bound(
                out,
                AccentPosition::Below,
                *movable_limits,
                is_overunder_line_node(under),
                |out| {
                    write_structured_bound(out, under, style.sub());
                },
            );
        },
        MathNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => {
            if ends_in_bound(base) {
                write_structured_decorated_base(out, base, style);
            } else {
                write_structured_content(out, base, style);
            }
            write_bound(
                out,
                AccentPosition::Below,
                *movable_limits,
                is_overunder_line_node(under),
                |out| {
                    write_structured_bound(out, under, style.sub());
                },
            );
            write_bound(
                out,
                AccentPosition::Above,
                *movable_limits,
                is_overunder_line_node(over),
                |out| {
                    write_structured_bound(out, over, style.sup());
                },
            );
        },
        MathNode::Accent {
            base,
            accent,
            position,
            ..
        } => {
            write_accent(out, base, *accent, *position, style);
        },
        MathNode::Styled(text_style, children) => {
            let mut current_style = style;
            for child in children {
                if let MathNode::StyleSwitch(value) = child {
                    current_style = MathStyle::branch_from_switch(*value);
                    continue;
                }
                match child {
                    MathNode::Identifier(s) | MathNode::Number(s) | MathNode::Text(_, s) => {
                        for ch in s.chars() {
                            out.push(
                                crate::unicode::fonts::styled_char(ch, *text_style).unwrap_or(ch),
                            );
                        }
                    },
                    _ => write_structured_content(out, child, current_style),
                }
            }
        },
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => write_structured_content(
            out,
            style.choose(display, text, script, script_script),
            style,
        ),
        MathNode::MathAtom { atom_type, content } if bracketed_atom(*atom_type, content) => {
            out.push('〖');
            // The group already keeps a word one operand: no quotes.
            if let MathNode::Identifier(word) = &**content {
                out.push_str(word);
            } else {
                write_structured_content(out, content, style);
            }
            out.push('〗');
        },
        MathNode::Color { content, .. }
        | MathNode::MathAtom { content, .. }
        | MathNode::StructuredOperator { content, .. } => {
            write_structured_content(out, content, style);
        },
        _ => write_node(out, node, style),
    }
}

fn needs_side_group(name: &str, limits: LimitStyle) -> bool {
    limits == LimitStyle::SubSup
        && crate::unicode::symbols::unicode_math_operator_prefix(name)
            .is_some_and(|(word, default)| word == name && default != LimitStyle::SubSup)
}

/// A compound `\mathop{...}` body must be an invisible UnicodeMath group
/// before a script. Without it, `Res_x` is parsed as a subscript on only the
/// final `s` of the operator name.
fn operator_body_needs_group(node: &MathNode, style: MathStyle) -> bool {
    match select_mathchoice(node, style) {
        MathNode::Identifier(name) | MathNode::Symbol(_, name) => name.chars().nth(1).is_some(),
        MathNode::Number(_) | MathNode::Operator(_) => false,
        MathNode::Styled(_, children) | MathNode::Row(children) => {
            children.len() != 1 || operator_body_needs_group(&children[0], style)
        },
        MathNode::Color { content, .. }
        | MathNode::MathAtom { content, .. }
        | MathNode::StructuredOperator { content, .. } => operator_body_needs_group(content, style),
        _ => true,
    }
}

fn operator_body_needs_group_c(arena: &AstArena, id: NodeId, style: MathStyle) -> bool {
    match *arena.node(select_mathchoice_c(arena, id, style)) {
        CompactNode::Identifier(sid) | CompactNode::Symbol(_, sid) => {
            arena.str_val(sid).chars().nth(1).is_some()
        },
        CompactNode::Number(_) | CompactNode::Operator { .. } => false,
        CompactNode::Styled(_, span) | CompactNode::Row(span) => {
            let children = arena.children(span);
            children.len() != 1 || operator_body_needs_group_c(arena, children[0], style)
        },
        CompactNode::Color { content, .. }
        | CompactNode::MathAtom { content, .. }
        | CompactNode::StructuredOperator { content, .. } => {
            operator_body_needs_group_c(arena, content, style)
        },
        _ => true,
    }
}

fn write_base(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    if let MathNode::MathAtom {
        atom_type: MathAtomType::Op,
        content,
    } = node
        && operator_body_needs_group(content, style)
    {
        invisible_group(out, |out| write_node(out, node, style));
        return;
    }
    match select_mathchoice(node, style) {
        MathNode::Operator(attr) if needs_side_group(&attr.name, attr.limit_style) => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        // A combining overline or low line ends its operand, which the
        // script after it takes as its base (`x̅^2`); a group around it
        // would read back as a group.
        MathNode::Overscript { over: line, .. } | MathNode::Underscript { under: line, .. }
            if is_overunder_line_node(line) =>
        {
            write_node(out, node, style);
        },
        MathNode::Subscript { .. }
        | MathNode::Superscript { .. }
        | MathNode::SubSup { .. }
        | MathNode::Underscript { .. }
        | MathNode::Overscript { .. }
        | MathNode::UnderOver { .. } => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        // The reader takes no other fence than brackets as one (`〖|x|〗^2`).
        MathNode::Fenced { open, close, .. } if !is_bracket_pair(open, close) => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        // A script after a prescripted base would be the base's own.
        MathNode::PreScripts { .. } => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        // A compound base is an invisible group: `()` would read back as
        // visible parentheses (`〖a+b〗^2` is LaTeX `{a+b}^2`, `x〖〗_1` is
        // `x{}_1`).
        MathNode::Row(_) | MathNode::Fraction { .. } => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        // A styled run of more than one character (`𝐀𝐁`) would give the
        // script its last character only.
        MathNode::Styled(_, children) if !is_one_character(children) => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        // The script would join the n-aryand.
        MathNode::Nary { body, .. } if !matches!(&**body, MathNode::Row(children) if children.is_empty()) =>
        {
            invisible_group(out, |out| write_node(out, node, style));
        },
        _ => write_node(out, node, style),
    }
}

/// Write the base of a combining accent, grouped when the accent would take
/// only the last part of what it writes.
fn write_accent_base(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    // TeX's empty atom: U+200B would leave the accent on nothing.
    if matches!(node, MathNode::MathAtom { atom_type: MathAtomType::Ord, content }
        if matches!(&**content, MathNode::Row(children) if children.is_empty()))
    {
        out.push_str("〖〖〗〗");
        return;
    }
    let grouped = match select_mathchoice(node, style) {
        MathNode::Identifier(name) => name.chars().nth(1).is_some(),
        MathNode::Row(children) => !children.is_empty(),
        MathNode::Styled(_, children) => children.len() > 1,
        MathNode::Space(_) | MathNode::ExplicitSpace { .. } => true,
        // A group the accent would take the glyphs of (`〖〖==〗〗̂`).
        MathNode::Symbol(kind, glyph) => is_ordinary_glyph_run(*kind, glyph),
        MathNode::Subscript { .. }
        | MathNode::Superscript { .. }
        | MathNode::SubSup { .. }
        | MathNode::Underscript { .. }
        | MathNode::Overscript { .. }
        | MathNode::UnderOver { .. }
        | MathNode::PreScripts { .. }
        | MathNode::Fraction { .. }
        | MathNode::Sqrt(_)
        | MathNode::Root { .. }
        | MathNode::Boxed { .. }
        | MathNode::Phantom(..)
        | MathNode::Nary { .. } => true,
        // Parentheses would group the accent's base (UTN #28 section 3.10).
        MathNode::Fenced { open, close, .. } => {
            !is_bracket_pair(open, close) || (open == "(" && close == ")")
        },
        _ => false,
    };
    let grouped = grouped || ends_in_bound(node);
    if grouped {
        out.push('〖');
    }
    write_node(out, node, style);
    if grouped {
        out.push('〗');
    }
}

/// Compact counterpart of [`write_accent_base`].
fn write_accent_base_c(out: &mut dyn UnicodeSink, arena: &AstArena, id: NodeId, style: MathStyle) {
    // TeX's empty atom: U+200B would leave the accent on nothing.
    if matches!(*arena.node(id), CompactNode::MathAtom { atom_type: MathAtomType::Ord, content }
        if matches!(*arena.node(content), CompactNode::Row(span) if span.is_empty()))
    {
        out.push_str("〖〖〗〗");
        return;
    }
    let grouped = match *arena.node(select_mathchoice_c(arena, id, style)) {
        CompactNode::Identifier(sid) => arena.str_val(sid).chars().nth(1).is_some(),
        CompactNode::Row(span) => !span.is_empty(),
        CompactNode::Styled(_, span) => arena.children(span).len() > 1,
        CompactNode::Space(_) => true,
        // A group the accent would take the glyphs of (`〖〖==〗〗̂`).
        CompactNode::Symbol(kind, sid) => is_ordinary_glyph_run(kind, arena.str_val(sid)),
        CompactNode::Subscript { .. }
        | CompactNode::Superscript { .. }
        | CompactNode::SubSup { .. }
        | CompactNode::Underscript { .. }
        | CompactNode::Overscript { .. }
        | CompactNode::UnderOver { .. }
        | CompactNode::PreScripts { .. }
        | CompactNode::Fraction { .. }
        | CompactNode::Sqrt(_)
        | CompactNode::Root { .. }
        | CompactNode::Boxed { .. }
        | CompactNode::Phantom(..)
        | CompactNode::Nary { .. } => true,
        // Parentheses would group the accent's base (UTN #28 section 3.10).
        CompactNode::Fenced { open, close, .. } => {
            let (open, close) = (arena.str_val(open), arena.str_val(close));
            !is_bracket_pair(open, close) || (open == "(" && close == ")")
        },
        _ => false,
    };
    let grouped = grouped || ends_in_bound_c(arena, id);
    if grouped {
        out.push('〖');
    }
    write_node_c(out, arena, id, style);
    if grouped {
        out.push('〗');
    }
}

/// The base of a bound. An accent is itself written with a bound's mark
/// (`x┴⎴`), which a second one would join (`x┴(⎴┴n)`).
fn write_bound_base(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    if ends_in_bound(node)
        || matches!(node, MathNode::Fenced { open, close, .. } if open == "(" && close == ")")
    {
        invisible_group(out, |out| write_node(out, node, style));
    } else {
        write_script_base(out, node, style);
    }
}

/// Whether `node` is written as an accent with a bound's mark.
fn ends_in_bound(node: &MathNode) -> bool {
    match node {
        MathNode::Accent { accent, .. } => !is_unicode_combining_accent(*accent),
        MathNode::Row(children) | MathNode::Styled(_, children) => {
            matches!(children.as_slice(), [only] if ends_in_bound(only))
        },
        MathNode::Color { color, .. } if is_unicode_math_color(color) => false,
        MathNode::Color { content, .. } | MathNode::Attributed { content, .. } => {
            ends_in_bound(content)
        },
        MathNode::MathAtom { content, atom_type } => {
            !bracketed_atom(*atom_type, content) && ends_in_bound(content)
        },
        _ => false,
    }
}

/// Compact counterpart of [`write_bound_base`].
fn write_bound_base_c(out: &mut dyn UnicodeSink, arena: &AstArena, id: NodeId, style: MathStyle) {
    if ends_in_bound_c(arena, id)
        || matches!(*arena.node(id), CompactNode::Fenced { open, close, .. }
            if arena.str_val(open) == "(" && arena.str_val(close) == ")")
    {
        invisible_group(out, |out| write_node_c(out, arena, id, style));
    } else {
        write_script_base_c(out, arena, id, style);
    }
}

/// Compact counterpart of [`ends_in_bound`].
fn ends_in_bound_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Accent { accent, .. } => !is_unicode_combining_accent(accent),
        CompactNode::Row(span) | CompactNode::Styled(_, span) => {
            matches!(*arena.children(span), [only] if ends_in_bound_c(arena, only))
        },
        CompactNode::Color { color, content } if !is_unicode_math_color(arena.str_val(color)) => {
            ends_in_bound_c(arena, content)
        },
        CompactNode::MathAtom { content, atom_type } => {
            !bracketed_atom_c(arena, atom_type, content) && ends_in_bound_c(arena, content)
        },
        _ => false,
    }
}

/// Write the base of a subscript or superscript. A word is grouped: the
/// script would take only its last letter (`〖ab〗_1` is `{ab}_1`, `ab_1`
/// is `a b_1`).
fn write_script_base(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    match select_mathchoice(node, style) {
        MathNode::Identifier(name) if name.chars().nth(1).is_some() => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        MathNode::Symbol(_, glyph) if glyph.chars().nth(1).is_some() => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        // A space takes no script of its own (`〖\u{2009}〗′`).
        MathNode::Space(_) | MathNode::ExplicitSpace { .. } => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        // TeX's empty atom (`{{}}^f`): U+200B or `〖〗` before a script is
        // the script's empty base, which leads what follows.
        MathNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } if matches!(&**content, MathNode::Row(children) if children.is_empty()) => {
            out.push_str("〖〖〗〗");
        },
        _ => write_base(out, node, style),
    }
}

use crate::reader::unicode_math::{
    breaks_naryand, breaks_operand_at, delimiter_kind, is_alphanumeric, is_nary_char,
    is_prime as is_prime_char, is_run_char, number_across, opening_fence, pair_bars_at, pairs_bars,
    phantom_sign, reads_as_naryand, reads_as_script_run, reads_as_text,
    starts_signed_script_operand, symbol_takes_prime, takes_box_operand,
};

/// Whether the reader would give the primes right after `node` to it: not
/// after a symbol of primes alone, which it never gives primes as a
/// superscript (one that ends in something else, `′\〖`, would give them to
/// that), nor after a name or symbol ending in a character it keeps as text
/// (`x(`, `☃`).
fn takes_prime_after(node: &MathNode) -> bool {
    match node {
        MathNode::Identifier(name) | MathNode::Number(name) => takes_prime_after_name(name),
        MathNode::Symbol(_, glyph) => !is_prime_run(glyph) && takes_prime_after_name(glyph),
        // What is written as its last node ends as that does, if that
        // recovers text.
        MathNode::Row(children) => children
            .iter()
            .rfind(|child| !matches!(child, MathNode::StyleSwitch(_)))
            .is_none_or(takes_prime_after_wrapped),
        // A styled run that ends in text ends in a run of text, quoted or
        // letters and digits (see `styled_text_run`).
        MathNode::Styled(_, children) => {
            let mut nodes = children
                .iter()
                .filter(|child| !matches!(child, MathNode::StyleSwitch(_)));
            let Some(last) = nodes.next_back() else {
                return true;
            };
            std::iter::once(last)
                .chain(nodes.rev())
                .map_while(|node| match node {
                    MathNode::Text(..) => Some(true),
                    MathNode::Identifier(value) | MathNode::Number(value) if quotes_name(value) => {
                        Some(true)
                    },
                    MathNode::Identifier(value) | MathNode::Number(value) => {
                        is_text_like(value).then_some(false)
                    },
                    MathNode::Symbol(_, value) if !is_literal_symbol(value) => {
                        is_text_like(value).then_some(false)
                    },
                    _ => None,
                })
                .any(|is_text| is_text)
                || takes_prime_after_styled_end(last)
        },
        MathNode::MathAtom { atom_type, content } if !bracketed_atom(*atom_type, content) => {
            takes_prime_after_wrapped(content)
        },
        MathNode::Color { color, content } if !is_unicode_math_color(color) => {
            takes_prime_after_wrapped(content)
        },
        _ => true,
    }
}

/// [`takes_prime_after`] for the last node of a wrapper: primes alone end
/// what the wrapper is in no differently (`∑+〖′〗` is not `∑+′`).
fn takes_prime_after_wrapped(node: &MathNode) -> bool {
    match node {
        MathNode::Symbol(_, glyph) if is_prime_run(glyph) => true,
        _ => takes_prime_after(node),
    }
}

/// [`takes_prime_after`] for a node of a styled run, which writes a name
/// bare (`(`, not `\(`).
fn takes_prime_after_styled(node: &MathNode) -> bool {
    match node {
        MathNode::Identifier(name) | MathNode::Number(name) => !is_text_like(name),
        _ => takes_prime_after(node),
    }
}

/// [`takes_prime_after_styled`] for the last node of a styled run, as
/// [`takes_prime_after_wrapped`].
fn takes_prime_after_styled_end(node: &MathNode) -> bool {
    match node {
        MathNode::Symbol(_, glyph) if is_prime_run(glyph) => true,
        _ => takes_prime_after_styled(node),
    }
}

/// Compact counterpart of [`takes_prime_after_styled`].
fn takes_prime_after_styled_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Identifier(sid) | CompactNode::Number(sid) => {
            !is_text_like(arena.str_val(sid))
        },
        _ => takes_prime_after_c(arena, id),
    }
}

/// Compact counterpart of [`takes_prime_after_styled_end`].
fn takes_prime_after_styled_end_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Symbol(_, sid) if is_prime_run(arena.str_val(sid)) => true,
        _ => takes_prime_after_styled_c(arena, id),
    }
}

/// Compact counterpart of [`takes_prime_after`].
fn takes_prime_after_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        // A list writes a number as a word (`\(`).
        CompactNode::Identifier(sid) | CompactNode::Number(sid) => {
            takes_prime_after_name(arena.str_val(sid))
        },
        CompactNode::Symbol(_, sid) => {
            let glyph = arena.str_val(sid);
            !is_prime_run(glyph) && takes_prime_after_name(glyph)
        },
        CompactNode::Row(span) => arena
            .children(span)
            .iter()
            .rfind(|&&child| !matches!(*arena.node(child), CompactNode::StyleSwitch(_)))
            .is_none_or(|&last| takes_prime_after_wrapped_c(arena, last)),
        CompactNode::Styled(_, span) => {
            let mut nodes = arena
                .children(span)
                .iter()
                .copied()
                .filter(|&child| !matches!(*arena.node(child), CompactNode::StyleSwitch(_)));
            let Some(last) = nodes.next_back() else {
                return true;
            };
            std::iter::once(last)
                .chain(nodes.rev())
                .map_while(|node| match *arena.node(node) {
                    CompactNode::Text(..) => Some(true),
                    CompactNode::Identifier(sid) | CompactNode::Number(sid) => {
                        let name = arena.str_val(sid);
                        if quotes_name(name) {
                            Some(true)
                        } else {
                            is_text_like(name).then_some(false)
                        }
                    },
                    CompactNode::Symbol(_, sid) if !is_literal_symbol(arena.str_val(sid)) => {
                        is_text_like(arena.str_val(sid)).then_some(false)
                    },
                    _ => None,
                })
                .any(|is_text| is_text)
                || takes_prime_after_styled_end_c(arena, last)
        },
        CompactNode::MathAtom { atom_type, content }
            if !bracketed_atom_c(arena, atom_type, content) =>
        {
            takes_prime_after_wrapped_c(arena, content)
        },
        CompactNode::Color { color, content } if !is_unicode_math_color(arena.str_val(color)) => {
            takes_prime_after_wrapped_c(arena, content)
        },
        _ => true,
    }
}

/// Compact counterpart of [`takes_prime_after_wrapped`].
fn takes_prime_after_wrapped_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Symbol(_, sid) if is_prime_run(arena.str_val(sid)) => true,
        _ => takes_prime_after_c(arena, id),
    }
}

/// Text in a styled run is written as it is: the reader takes the primes
/// after it only where it ends in a letter or digit (`a′`); after anything
/// else it keeps the text, and a space there would be drawn (`☃′`).
fn text_takes_prime(text: &str) -> bool {
    text.chars().next_back().is_some_and(is_run_char)
}

/// A name is written as it is (one character that is syntax as a literal,
/// `\(`). The reader takes the primes after it unless a character of it
/// starts text it recovers (`x(`, `☃`, `┤1`): that text goes on through the
/// primes, where a space before them would be drawn. After anything it reads
/// (`x!`, `x½`, the literal `\┤`) they need the space.
fn takes_prime_after_name(name: &str) -> bool {
    is_literal_symbol(name) || quotes_name(name) || !recovers_text(name)
}

/// Whether the reader recovers text from a character of `name`, written
/// bare: one it reads nothing from (`☃`), or a bracket the name does not
/// pair (`x(`, but not `x(x)`). Syntax (`^`, `/`) is not text there.
fn recovers_text(name: &str) -> bool {
    // Most names are letters and digits.
    if name.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return false;
    }
    recovers_mixed_text(name)
}

#[inline(never)]
fn recovers_mixed_text(name: &str) -> bool {
    use crate::reader::unicode_math::{is_literal_delimiter, is_literal_operator};
    let mut open = Vec::new();
    let mut chars = name.chars();
    while let Some(c) = chars.next() {
        // A backslash makes an operator or bracket after it a literal (`\[`).
        if c == '\\'
            && chars
                .clone()
                .next()
                .is_some_and(|next| is_literal_operator(next) || is_literal_delimiter(next))
        {
            chars.next();
            continue;
        }
        let closes = match c {
            // Quoted text, which takes primes as any operand does.
            '"' => {
                if chars.by_ref().any(|c| c == '"') {
                    continue;
                }
                return true;
            },
            '(' | '[' | '{' | '〖' => {
                open.push(c);
                continue;
            },
            ')' => '(',
            ']' => '[',
            '}' => '{',
            '〗' => '〖',
            c if is_run_char(c) || !reads_as_text(c) => continue,
            _ => return true,
        };
        if open.pop() != Some(closes) {
            return true;
        }
    }
    !open.is_empty()
}

fn is_prime_run(glyph: &str) -> bool {
    !glyph.is_empty() && glyph.chars().all(is_prime_char)
}

/// The primes `node` is written starting with: primes, or the base of
/// scripts on them (`′_a`).
#[cold]
#[inline(never)]
fn leading_primes(node: &MathNode) -> Option<&str> {
    let base = match node {
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. } => base,
        node => node,
    };
    match base {
        MathNode::Symbol(_, glyph) if is_prime_run(glyph) => Some(glyph),
        _ => None,
    }
}

/// [`leading_primes`] in the compact AST.
#[cold]
#[inline(never)]
fn leading_primes_c(arena: &AstArena, id: NodeId) -> Option<&str> {
    let base = match *arena.node(id) {
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => base,
        _ => id,
    };
    match *arena.node(base) {
        CompactNode::Symbol(_, sid) if is_prime_run(arena.str_val(sid)) => Some(arena.str_val(sid)),
        _ => None,
    }
}

/// Put `primes`, written at `out[start..]` first, between null sides of fixed
/// size, which the reader drops (`∑ +├0 ║′┤0 `, `∑ +├0 ║′┤0 _a`; see
/// [`is_operator_nary`]). A group would read as an ordinary atom of its own
/// (`∑ +〖′〗`), and around scripts it would nest them deeper.
/// Returns whether the output ends with the null side: when the primes have
/// no script.
#[cold]
#[inline(never)]
fn fence_primes(out: &mut dyn UnicodeSink, start: usize, primes: &str) -> bool {
    if !out[start..].starts_with(primes) {
        out.insert(start, '〖');
        out.push('〗');
        return false;
    }
    let end = start + primes.len();
    let bare = end == out.len();
    let mut fenced = String::with_capacity(primes.len() + 16);
    fenced.push_str("├0 ║");
    fenced.push_str(primes);
    fenced.push_str("┤0 ");
    out.replace_range(start..end, &fenced);
    bare
}

/// Whether the last node of `children` is primes written between null sides
/// (see [`fence_primes`]), as a list writes them.
fn ends_in_fenced_primes(children: &[MathNode]) -> bool {
    let mut after_operator_nary = false;
    let mut fenced = false;
    for child in children {
        if matches!(child, MathNode::StyleSwitch(_)) {
            continue;
        }
        if lead_kind(child) == LeadKind::Switch {
            fenced = false;
            continue;
        }
        let primes = after_operator_nary && leading_primes(child).is_some();
        fenced = primes && matches!(child, MathNode::Symbol(..));
        after_operator_nary = primes || is_operator_nary(child);
    }
    fenced
}

/// Compact counterpart of [`ends_in_fenced_primes`].
fn ends_in_fenced_primes_c(arena: &AstArena, children: &[NodeId]) -> bool {
    let mut after_operator_nary = false;
    let mut fenced = false;
    for &child in children {
        if matches!(*arena.node(child), CompactNode::StyleSwitch(_)) {
            continue;
        }
        if lead_kind_c(arena, child) == LeadKind::Switch {
            fenced = false;
            continue;
        }
        let primes = after_operator_nary && leading_primes_c(arena, child).is_some();
        fenced = primes && matches!(*arena.node(child), CompactNode::Symbol(..));
        after_operator_nary = primes || is_operator_nary_c(arena, child);
    }
    fenced
}

/// Whether `node` is an n-ary operator whose n-aryand is an operator
/// (`∑ +`). The reader would take primes after it as the n-ary's superscript
/// (`〖∑ +〗^′`), so in a list they and the primes that follow them are
/// written between null sides (`∑ +├0 ║′┤0 ├0 ║′┤0 _a`; see
/// [`fence_primes`]).
fn is_operator_nary(node: &MathNode) -> bool {
    matches!(node, MathNode::Nary { body, .. } if matches!(
        &**body,
        MathNode::Symbol(SymbolKind::BinaryOp | SymbolKind::Relation, _)
    ))
}

/// [`is_operator_nary`] in the compact AST.
#[inline]
fn is_operator_nary_c(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::Nary { body, .. } if matches!(
        *arena.node(body),
        CompactNode::Symbol(SymbolKind::BinaryOp | SymbolKind::Relation, _)
    ))
}

/// Whether a superscript symbol `glyph` is a prime written as one, after
/// its base (`x′`). A literal apostrophe is written escaped (`\'`), which
/// the reader takes for the apostrophe itself, not a prime: it stays a
/// superscript (`h^\'`).
fn is_prime_glyph(glyph: &str) -> bool {
    let mut chars = glyph.chars();
    chars.next().is_some_and(is_prime_char) && chars.next().is_none() && !is_literal_symbol(glyph)
}

/// Heap counterpart of [`prime_superscript_c`].
fn prime_superscript<'a>(
    base: &MathNode,
    sup: &'a MathNode,
) -> Option<(&'a [MathNode], Option<&'a MathNode>)> {
    let is_prime = |node: &MathNode| matches!(node, MathNode::Symbol(SymbolKind::Ordinary, glyph) if is_prime_glyph(glyph));
    // A group base is written in its group (`{-}′` as `〖−〗′`).
    let base = select_mathchoice(base, MathStyle::Text);
    // Primes right after an n-ary operator are its limit.
    if matches!(base, MathNode::Nary { .. }) {
        return None;
    }
    // The reader gives such a base the primes after it (not `′′` or `+′`).
    if matches!(base, MathNode::Symbol(_, glyph) if !symbol_takes_prime(glyph)) {
        return None;
    }
    if is_prime(sup) {
        return Some((std::slice::from_ref(sup), None));
    }
    let MathNode::Row(children) = sup else {
        return None;
    };
    let primes = children.iter().take_while(|node| is_prime(node)).count();
    match &children[primes..] {
        _ if primes == 0 => None,
        [] => Some((children, None)),
        // An n-ary operator whose n-aryand is a space is written with the
        // space after it (`∫ \u{2009}`), which the reader takes for two
        // nodes. In the group of a superscript after primes
        // (`x′^(∫ \u{2009})`) they are an ordinary atom of their own (as
        // TeX's `x'^{\int\,}`), not the operator beside the primes it was:
        // the primes stay in the superscript (`x^(′∫ \u{2009})`).
        [MathNode::Nary { body, .. }]
            if matches!(**body, MathNode::Space(_) | MathNode::ExplicitSpace { .. }) =>
        {
            None
        },
        [rest] => Some((&children[..primes], Some(rest))),
        _ => None,
    }
}

/// Write a script argument. One that writes as nothing is an empty group:
/// `x^` or `(_1)` alone reads back as text.
fn write_script_arg(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    let start = out.len();
    write_script_arg_unguarded(out, node, style);
    group_stacked_script(out, start);
    let fenced = matches!(select_mathchoice(node, style), MathNode::Fenced { .. });
    group_null_operand(out, start, !fenced);
}

fn write_script_arg_unguarded(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    match select_mathchoice(node, style) {
        // The reader skips a space after `^`; in parentheses it is content.
        MathNode::Identifier(name) => write_script_word(out, name),
        MathNode::Space(_) | MathNode::ExplicitSpace { .. } => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        MathNode::Row(children) if write_simple_script(out, script_items(children)) => {},
        MathNode::Row(children) if children.len() > 1 => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        // The reader takes no other fence than brackets as one operand, and
        // scripts after a prescripted operand as its own.
        MathNode::Fenced { open, close, .. } if !is_bracket_pair(open, close) => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        MathNode::PreScripts { .. } => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        // An accent on more than an atom or a group: the script would end
        // before it.
        MathNode::Accent { base, .. }
            if !(matches!(select_mathchoice(base, style),
                MathNode::Symbol(_, glyph) if !needs_script_group(glyph))
                || matches!(
                    select_mathchoice(base, style),
                    MathNode::Identifier(_)
                        | MathNode::Number(_)
                        | MathNode::Operator(_)
                        | MathNode::MathAtom { .. }
                        | MathNode::Accent { .. }
                )) =>
        {
            let start = out.len();
            write_node(out, node, style);
            if !out[start..].starts_with('〖') {
                out.insert(start, '(');
                out.push(')');
            }
        },
        // A line on an atom is a combining mark (`x_max̅`), as an accent.
        MathNode::Overscript {
            base, over: line, ..
        }
        | MathNode::Underscript {
            base, under: line, ..
        } if is_overunder_line_node(line)
            && matches!(
                select_mathchoice(base, style),
                MathNode::Identifier(_)
                    | MathNode::Number(_)
                    | MathNode::Operator(_)
                    | MathNode::MathAtom { .. }
                    | MathNode::Accent { .. }
            ) =>
        {
            let start = out.len();
            write_node(out, node, style);
            group_spaced_script(out, start);
        },
        // A symbol of several characters, or a quoted solidus.
        MathNode::Symbol(_, glyph) if needs_script_group(glyph) => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        // The reader drops parentheses around a whole operand.
        MathNode::Fenced { open, close, .. } if open == "(" && close == ")" => {
            let start = out.len();
            write_node(out, node, style);
            // It keeps empty ones.
            if &out[start..] != "()" {
                out.insert(start, '(');
                out.push(')');
            }
        },
        MathNode::Sqrt(_)
        | MathNode::Root { .. }
        | MathNode::Fraction { .. }
        | MathNode::Subscript { .. }
        | MathNode::Superscript { .. }
        | MathNode::SubSup { .. }
        | MathNode::Underscript { .. }
        | MathNode::Overscript { .. }
        | MathNode::UnderOver { .. }
        | MathNode::Phantom(..)
        | MathNode::Boxed { .. }
        | MathNode::Actuarial { .. }
        | MathNode::Reflect { .. } => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        _ => {
            let start = out.len();
            write_node(out, node, style);
            group_spaced_script(out, start);
        },
    }
}

/// Put a script argument written from `start` in parentheses when it stacks
/// with `┴` or `┬` outside any group (`a_(q┴→)`): the script ends before
/// the bar, which then stacks on the scripted base.
fn group_stacked_script(out: &mut dyn UnicodeSink, start: usize) {
    if has_open_stack(&out[start..]) {
        out.insert(start, '(');
        out.push(')');
    }
}

/// Whether `written` holds `┴` or `┬` outside parentheses, `〖〗` and text.
fn has_open_stack(written: &str) -> bool {
    if !written.contains(['┴', '┬']) {
        return false;
    }
    let mut depth = 0_usize;
    let mut chars = written.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            },
            '"' => {
                for t in chars.by_ref() {
                    if t == '"' {
                        break;
                    }
                }
            },
            '(' | '〖' => depth += 1,
            ')' | '〗' => depth = depth.saturating_sub(1),
            '┴' | '┬' if depth == 0 => return true,
            _ => {},
        }
    }
    false
}

/// A sign the reader takes as the start of a script operand (`e^-x`).
fn is_script_sign(glyph: &str) -> bool {
    matches!(glyph, "-" | "+" | "\u{2212}")
}

/// A child of a script argument row, as [`write_simple_script`] sees it.
enum ScriptItem<'a> {
    Word(&'a str),
    Number(&'a str),
    Symbol(&'a str),
    Other,
}

fn script_items(children: &[MathNode]) -> impl Iterator<Item = ScriptItem<'_>> {
    children.iter().map(|child| match child {
        MathNode::Identifier(name) => ScriptItem::Word(name),
        MathNode::Number(digits) => ScriptItem::Number(digits),
        MathNode::Symbol(_, glyph) => ScriptItem::Symbol(glyph),
        _ => ScriptItem::Other,
    })
}

/// Compact counterpart of [`script_items`].
fn script_items_c(
    arena: &AstArena,
    span: crate::ast::compact::NodeSpan,
) -> impl Iterator<Item = ScriptItem<'_>> {
    arena
        .children(span)
        .iter()
        .map(|&child| match *arena.node(child) {
            CompactNode::Identifier(sid) => ScriptItem::Word(arena.str_val(sid)),
            CompactNode::Number(sid) => ScriptItem::Number(arena.str_val(sid)),
            CompactNode::Symbol(_, sid) => ScriptItem::Symbol(arena.str_val(sid)),
            _ => ScriptItem::Other,
        })
}

/// Write a script argument row if it is an operand the reader takes whole
/// without parentheses (UTN #28 section 2.2, appendix A `soperand`): letters
/// and digits (`a_ij`, `x^2y`), possibly after a sign (`e^-x`, `x^-1`), or a
/// signed infinity (`∑_(n=-∞)`, `x^-∞`). Otherwise nothing is written.
fn write_simple_script<'a>(
    out: &mut dyn UnicodeSink,
    items: impl Iterator<Item = ScriptItem<'a>>,
) -> bool {
    let start = out.len();
    let mut run = start;
    let mut after_number = false;
    let mut items = items.enumerate().peekable();
    let mut simple = true;
    let mut infinity = false;
    while let Some((index, item)) = items.next() {
        match item {
            ScriptItem::Symbol(sign) if index == 0 && is_script_sign(sign) => {
                out.push_str(sign);
                run = out.len();
                continue;
            },
            ScriptItem::Symbol("\u{221E}")
                if index == 1 && run > start && items.peek().is_none() =>
            {
                out.push('\u{221E}');
                infinity = true;
            },
            // A word is letters that normalization joined (`aaa`).
            ScriptItem::Word(name)
                if !name.is_empty()
                    && name.chars().all(|c| is_run_char(c) && !c.is_ascii_digit()) =>
            {
                out.push_str(name);
                after_number = false;
            },
            // Adjacent numbers would read as one.
            ScriptItem::Number(digits)
                if !after_number
                    && digits.starts_with(|c: char| c.is_ascii_digit())
                    && digits.chars().all(|c| c.is_ascii_digit() || c == '.') =>
            {
                out.push_str(digits);
                after_number = true;
            },
            _ => {
                simple = false;
                break;
            },
        }
    }
    simple &= infinity || reads_as_script_run(&out[run..]);
    if !simple {
        out.truncate(start);
    }
    simple
}

/// Write a word as a script operand: as it is when the reader takes it
/// whole, else grouped if a space has to break it (`x_(m ax)`).
fn write_script_word(out: &mut dyn UnicodeSink, name: &str) {
    let start = out.len();
    if reads_as_script_run(name) {
        out.push_str(name);
    } else {
        write_identifier(out, name);
        if out[start..].contains(' ') {
            out.insert(start, '(');
            out.push(')');
        }
    }
}

/// Replace an operand written as nothing from `start` on, or as nothing but
/// dropped spaces (`x^{\!}`), by an empty group. `grouping`: parentheses
/// around it are the writer's.
#[inline(always)]
fn group_null_operand(out: &mut dyn UnicodeSink, start: usize, grouping: bool) {
    // Most operands start with a letter, a digit or an operator.
    if out[start..].starts_with(|c: char| c != '(' && c.is_ascii()) {
        return;
    }
    let written = &out[start..];
    let inner = written
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .filter(|_| grouping);
    if written.is_empty() || is_null_operand(inner.unwrap_or(written)) || inner == Some("") {
        let end = out.len();
        out.replace_range(start..end, "〖〗");
    }
}

/// Parenthesize a denominator whose operator the fraction bar would negate
/// (`x/(∣⃗)`).
fn group_negatable(out: &mut dyn UnicodeSink, start: usize) {
    let first = out[start..].chars().next();
    if first.is_some_and(|c| crate::unicode::symbols::precomposed_negation(c).is_some()) {
        out.insert(start, '(');
        out.push(')');
    }
}

/// Whether the reader takes a fence of `open` and `close` as one group.
fn is_bracket_pair(open: &str, close: &str) -> bool {
    matches!((open, close), ("(", ")") | ("[", "]") | ("{", "}"))
}

/// A LaTeX cases/numcases fence is represented in the shared AST as a
/// one-sided left brace around one table. UnicodeMath has a dedicated
/// operator for exactly that shape; return the table when this is the shape
/// we can spell without losing the fence's structure.
fn cases_array(content: &[FencedItem]) -> Option<&MathNode> {
    let [FencedItem::Element(node)] = content else {
        return None;
    };
    matches!(
        node,
        MathNode::Array { .. } | MathNode::Matrix { .. } | MathNode::NativeArray { .. }
    )
    .then_some(node)
}

/// Whether a heap table has the native equation-array column pattern from
/// UTN 28 section 3.19.
fn is_equation_array_heap(node: &MathNode) -> bool {
    let (columns, rows, native_ok) = match node {
        MathNode::Array {
            columns,
            rows,
            arraystretch,
            add_jot,
        } => (columns, rows, arraystretch.is_none() && !add_jot),
        MathNode::NativeArray {
            columns,
            rows,
            arraystretch,
            add_jot,
            array_style,
            col_seps,
            row_seps,
            dashed_col_seps,
            dashed_row_seps,
        } => (
            columns,
            rows,
            arraystretch.is_none()
                && !add_jot
                && !array_style
                && *col_seps == 0
                && *row_seps == 0
                && *dashed_col_seps == 0
                && *dashed_row_seps == 0,
        ),
        _ => return false,
    };
    native_ok
        && columns.len() >= 2
        && columns.iter().enumerate().all(|(index, align)| {
            *align
                == if index % 2 == 0 {
                    ColumnAlign::Right
                } else {
                    ColumnAlign::Left
                }
        })
        && !rows.iter().flatten().flatten().any(|node| {
            matches!(
                node,
                MathNode::AlignedCell { .. } | MathNode::SpannedCell { .. }
            )
        })
}

/// Write a heap table using the requested UnicodeMath marker. Ordinary
/// matrices use U+25A0; cases use U+24B8 and share this exact body formatter.
fn write_heap_table(out: &mut dyn UnicodeSink, node: &MathNode, marker: char) {
    let rows = match node {
        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => rows,
        _ => return,
    };
    let start = out.len();
    out.push(marker);
    out.push('(');
    // A merged cell projects to its content followed by empty columns. Match
    // the compact rectangle so later operands retain their logical column
    // even when the source was ragged.
    let expanded = rows.iter().flatten().any(|cell| table_cell_span(cell) > 1);
    let width = if expanded {
        let declared = match node {
            MathNode::Array { columns, .. } | MathNode::NativeArray { columns, .. } => {
                columns.len()
            },
            _ => 0,
        };
        rows.iter()
            .map(|r| table_row_width(r))
            .max()
            .unwrap_or(0)
            .max(declared)
    } else {
        0
    };
    let mut widest = 1;
    let mut row_start = 0;
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            out.push('@');
        }
        row_start = out.len();
        let mut column = 0;
        for cell in row {
            if column != 0 {
                out.push('&');
            }
            let cell_start = out.len();
            write_nodes_with_style(out, cell, MathStyle::Text);
            // The table takes one slot in its parent. No need to
            // retain a summary for each of its short cells.
            if out.len() - cell_start > AstArena::MAX_CHILDREN {
                out.closed(cell_start, OperandKind::Part);
            }
            let span = table_cell_span(cell);
            out.repeat_char('&', span - 1);
            column += span;
        }
        widest = widest.max(column).max(width);
        out.repeat_char('&', width.saturating_sub(column.max(1)));
    }
    // The reader drops an empty last row that no at-sign ends.
    if !rows.is_empty() && out.len() == row_start {
        out.push('@');
    }
    out.push(')');
    out.table(start, rows.len(), widest);
}

/// Compact counterpart of cases_array.
fn cases_array_c(arena: &AstArena, content: crate::ast::compact::NodeSpan) -> Option<NodeId> {
    let [id] = arena.children(content) else {
        return None;
    };
    matches!(*arena.node(*id), CompactNode::Array { .. }).then_some(*id)
}

fn is_equation_array_c(arena: &AstArena, id: NodeId) -> bool {
    let CompactNode::Array {
        col_aligns,
        cells,
        arraystretch_pct,
        add_jot,
        array_style,
        col_seps,
        row_seps,
        ..
    } = *arena.node(id)
    else {
        return false;
    };
    let columns = arena.children(col_aligns);
    let rows = arena.children(cells);
    arraystretch_pct == 100
        && !add_jot
        && !array_style
        && col_seps == 0
        && row_seps == 0
        && columns.len() >= 2
        && columns.iter().enumerate().all(|(index, &column)| {
            matches!(
                *arena.node(column),
                CompactNode::ColAlign(alignment)
                    if alignment
                        == if index % 2 == 0 {
                            ColumnAlign::Right
                        } else {
                            ColumnAlign::Left
                        }
            )
        })
        && !rows.iter().any(|&cell| {
            matches!(
                *arena.node(cell),
                CompactNode::AlignedCell { .. } | CompactNode::SpannedCell { .. }
            )
        })
}

/// Write a compact table using the requested UnicodeMath marker. The body is
/// shared by ordinary matrices and cases, so nested cases are emitted once
/// while their cells are traversed.
fn write_compact_table(out: &mut dyn UnicodeSink, arena: &AstArena, id: NodeId, marker: char) {
    let CompactNode::Array {
        cells, num_cols, ..
    } = *arena.node(id)
    else {
        return;
    };
    let start = out.len();
    out.push(marker);
    out.push('(');
    let cell_ids = arena.children(cells);
    let stride = usize::from(num_cols.max(1));
    let authored_rows = arena
        .array_environment(id)
        .is_none()
        .then(|| {
            arena.table_metadata(id).and_then(|metadata| {
                (!metadata.row_lengths.is_empty()).then_some(metadata.row_lengths.as_ref())
            })
        })
        .flatten();
    let mut row_start = 0;
    for (i, row) in cell_ids.chunks(stride).enumerate() {
        if i > 0 {
            out.push('@');
        }
        row_start = out.len();
        let authored_target = authored_rows
            .and_then(|rows| rows.get(i))
            .copied()
            .map_or(usize::MAX, usize::from);
        let mut authored_count = 0usize;
        let mut j = 0usize;
        while j < row.len() && authored_count < authored_target {
            let cell_id = row[j];
            if j > 0 {
                out.push('&');
            }
            let cell_start = out.len();
            if let CompactNode::Row(cell_span) = *arena.node(cell_id) {
                write_nodes_c_with_style(out, arena, cell_span, MathStyle::Text);
            } else {
                write_node_c(out, arena, cell_id, MathStyle::Text);
            }
            // The table takes one slot in its parent. No need to
            // retain a summary for each of its short cells.
            if out.len() - cell_start > AstArena::MAX_CHILDREN {
                out.closed(cell_start, OperandKind::Part);
            }
            authored_count += 1;
            j += 1;
        }
        if authored_rows.is_none() {
            out.repeat_char('&', stride - row.len());
        }
    }
    // The reader drops an empty last row that no at-sign ends.
    if !cell_ids.is_empty() && out.len() == row_start {
        out.push('@');
    }
    out.push(')');
    out.table(start, cell_ids.len().div_ceil(stride), stride);
}

/// A symbol that is no script operand by itself: of several characters, a
/// quoted solidus, or one the reader takes an operand after.
fn needs_script_group(glyph: &str) -> bool {
    let mut chars = glyph.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => {
            matches!(c, '/' | '√' | '∛' | '∜' | '\u{2308}' | '\u{230A}')
                || takes_box_operand(c)
                || pairs_bars(c)
                || is_nary_char(c)
        },
        (first, _) => first.is_some(),
    }
}

/// Parenthesize a script operand written with a space outside brackets,
/// which would end it (`x_(∑ a)`).
fn group_spaced_script(out: &mut dyn UnicodeSink, start: usize) {
    if out[start..].contains(' ') && !continues_naryand(out, start, &[]) {
        out.insert(start, '(');
        out.push(')');
    }
}

/// Whether `written` is only the zero-width spaces of dropped spaces.
fn is_null_operand(written: &str) -> bool {
    !written.is_empty() && written.chars().all(|c| c == ZERO_WIDTH_SPACE)
}

/// Whether [`write_identifier`] breaks `name`: a function name ends it or is
/// in it.
fn breaks_word(name: &str) -> bool {
    name.char_indices().any(|(index, _)| {
        crate::unicode::symbols::unicode_math_operator_prefix(&name[index..]).is_some()
    })
}

/// Push a letter or a word of a list; a bracket or an operator character as
/// a letter (`<mi>(</mi>`) is a literal, or the reader would build with it.
#[inline]
fn push_word(out: &mut dyn UnicodeSink, word: &str) {
    // Most words are a letter or a digit.
    if let [byte] = word.as_bytes()
        && byte.is_ascii_alphanumeric()
    {
        out.push(char::from(*byte));
    } else {
        push_longer_word(out, word);
    }
}

#[inline(never)]
fn push_longer_word(out: &mut dyn UnicodeSink, word: &str) {
    if quotes_name(word) {
        write_quoted_text(out, word);
        return;
    }
    if is_literal_symbol(word) {
        out.push('\\');
    }
    out.push_str(word);
}

/// A name of several characters with an operator a backslash makes literal
/// (`"`, `\`, `^`, `├`, …) is quoted: written bare, the operator would
/// build with what is around it (`x_1`, `├1(x┤1`) or make the character
/// after it a literal (`\┤`).
#[inline]
fn quotes_name(name: &str) -> bool {
    // Most names are one character, or letters and digits.
    let mut chars = name.chars();
    chars.next();
    !chars.as_str().is_empty()
        && !name.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && quotes_mixed_name(name)
}

#[cold]
#[inline(never)]
fn quotes_mixed_name(name: &str) -> bool {
    name.chars()
        .any(crate::reader::unicode_math::is_literal_operator)
}

/// Write a word, broken by a space where it would read as a function name
/// (the word `inf` is `i nf`, not the function inf). The reader joins the
/// letters into one word again.
fn write_identifier(out: &mut dyn UnicodeSink, name: &str) {
    if quotes_name(name) {
        write_quoted_text(out, name);
        return;
    }
    if name.len() == 1 {
        // A bracket or an operator character as a letter (`<mi>(</mi>`) is
        // a literal, or the reader would build with it.
        if is_literal_symbol(name) {
            out.push('\\');
        }
        out.push_str(name);
        return;
    }
    let mut chars = name.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        out.push(c);
        if chars.peek().is_some()
            && crate::unicode::symbols::unicode_math_operator_prefix(&name[index..]).is_some()
        {
            out.push(' ');
        }
    }
}

/// The letter a prescripted base ends in, which the letters after it would
/// spell a function name with (`(_1)s in`).
fn prescripted_letter(node: &MathNode, style: MathStyle) -> Option<&str> {
    match select_mathchoice(node, style) {
        MathNode::PreScripts { base, .. } => match select_mathchoice(base, style) {
            MathNode::Identifier(name) if name.chars().nth(1).is_none() => Some(name),
            base => prescripted_letter(base, style),
        },
        _ => None,
    }
}

/// Compact counterpart of [`prescripted_letter`].
fn prescripted_letter_c(arena: &AstArena, id: NodeId, style: MathStyle) -> Option<&str> {
    match *arena.node(select_mathchoice_c(arena, id, style)) {
        CompactNode::PreScripts { base, .. } => {
            match *arena.node(select_mathchoice_c(arena, base, style)) {
                CompactNode::Identifier(sid) => {
                    Some(arena.str_val(sid)).filter(|name| name.chars().nth(1).is_none())
                },
                _ => prescripted_letter_c(arena, base, style),
            }
        },
        _ => None,
    }
}

/// A symbol struck through (LaTeX `\not`): one character where there is one,
/// else with the combining solidus after it.
fn negated_glyph(glyph: &str) -> Option<String> {
    let mut chars = glyph.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    // A mark is not struck: the solidus is written on its own (`║̸║́`).
    if marks_previous(c) {
        return None;
    }
    Some(match crate::unicode::symbols::precomposed_negation(c) {
        Some(negated) => negated.to_string(),
        None => format!("{c}\u{0338}"),
    })
}

/// Follow the letters of adjacent words: `word` is where they start. The
/// node written from `start` on ends them unless it is a word itself.
fn track_word(out: &mut dyn UnicodeSink, word: &mut Option<usize>, start: usize, is_word: bool) {
    if is_word {
        word.get_or_insert(start);
    } else if let Some(from) = word.take() {
        break_function_names(out, from, start);
    }
}

/// Whether `node` writes as letters and digits only: a word, or a row of
/// them that only normalization joins (`{max}y`).
fn is_word(node: &MathNode) -> bool {
    match node {
        MathNode::Identifier(_) => true,
        MathNode::Row(children) => {
            !children.is_empty()
                && children
                    .iter()
                    .all(|child| matches!(child, MathNode::Identifier(_) | MathNode::Number(_)))
                && !children
                    .windows(2)
                    .any(|pair| matches!(pair, [MathNode::Number(_), MathNode::Number(_)]))
        },
        _ => false,
    }
}

/// Compact counterpart of [`is_word`].
fn is_word_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Identifier(_) => true,
        CompactNode::Row(span) => {
            let number = |id: NodeId| matches!(*arena.node(id), CompactNode::Number(_));
            let children = arena.children(span);
            !children.is_empty()
                && children
                    .iter()
                    .all(|&id| number(id) || matches!(*arena.node(id), CompactNode::Identifier(_)))
                && !children
                    .windows(2)
                    .any(|pair| number(pair[0]) && number(pair[1]))
        },
        _ => false,
    }
}

/// Write a node that is a word ([`is_word`]) as it is.
fn write_word(out: &mut dyn UnicodeSink, node: &MathNode) {
    match node {
        MathNode::Identifier(text) | MathNode::Number(text) => push_word(out, text),
        MathNode::Row(children) => children.iter().for_each(|child| write_word(out, child)),
        _ => {},
    }
}

/// Compact counterpart of [`write_word`].
fn write_word_c(out: &mut dyn UnicodeSink, arena: &AstArena, id: NodeId) {
    match *arena.node(id) {
        // As the heap writer: a bracket as a letter is a literal (`\(`).
        CompactNode::Identifier(sid) | CompactNode::Number(sid) => {
            push_word(out, arena.str_val(sid))
        },
        CompactNode::Row(span) => {
            for &child in arena.children(span) {
                write_word_c(out, arena, child);
            }
        },
        _ => {},
    }
}

/// Break the letters `out[from..to]`, written by adjacent identifiers, where
/// they would read as a function name with what follows (`i nf(x)`).
#[inline]
fn break_function_names(out: &mut dyn UnicodeSink, from: usize, to: usize) {
    // A name has two letters at least; a one-letter word may make one with
    // the letters written after it (`l` before `n_2`).
    if to.saturating_sub(from) >= 2
        || (to > from && out.as_bytes().get(to).is_some_and(u8::is_ascii_alphabetic))
    {
        break_function_names_in(out, from, to);
    }
}

#[inline(never)]
fn break_function_names_in(out: &mut dyn UnicodeSink, from: usize, to: usize) {
    // A sink stopped at its output limit keeps less than was written to it.
    let mut to = to.min(out.len());
    let mut start = from;
    while start < to {
        // A quoted name is text.
        if out.as_bytes()[start] == b'"' {
            let bytes = &out.as_bytes()[..to];
            let mut escaped = false;
            start += 1;
            while start < to && (escaped || bytes[start] != b'"') {
                escaped = !escaped && bytes[start] == b'\\';
                start += 1;
            }
            start += 1;
            continue;
        }
        let letters = |bytes: &[u8]| bytes.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        let mut end = start + letters(&out.as_bytes()[start..]);
        if end - start > 1 {
            let breaks = function_name_breaks(out, start, end, to);
            if !breaks.is_empty() {
                let mut broken = String::with_capacity(end - start + breaks.len());
                let mut at = start;
                for &index in &breaks {
                    broken.push_str(&out[at..index]);
                    broken.push(' ');
                    at = index;
                }
                broken.push_str(&out[at..end]);
                out.replace_range(start..end, &broken);
                to += breaks.len();
                end += breaks.len();
            }
        }
        // What ends the letters is passed over, unless it opens a quoted
        // name (`l"n^"`).
        start = if end > start && out.as_bytes().get(end) == Some(&b'"') {
            end
        } else {
            end + 1
        };
        while start < to && !out.is_char_boundary(start) {
            start += 1;
        }
    }
}

/// Where to break the letters `out[start..end]` (before which index, in
/// increasing order) so that the reader takes no function name from them: it
/// takes the name a run of letters ends with (`Hlimin` is `Hli min`), so no
/// letters between breaks may end with a name. The fewest breaks are found
/// left to right over the break positions (`Hlimin` is broken `Hlimi n`,
/// `cosecosecos` `cosecoseco s`); of as few, the earliest segment start is
/// taken, so one name is broken after its first letter (`xs in`).
#[cold]
#[inline(never)]
fn function_name_breaks(
    out: &dyn UnicodeSink,
    start: usize,
    end: usize,
    to: usize,
) -> SmallVec<[usize; 2]> {
    // The start of the last name the letters `out[from..at]` end with, the
    // latest when names end there nested (`arcsin`, `sin`). A name ends where
    // its letters do and has at most 8. Where the letters end at a break,
    // the space put there ends them. Letters from `to` on are written after
    // these (the function name in `exp lim`): a name that starts there is
    // that one.
    let last_name = |from: usize, at: usize| {
        (from.max(at.saturating_sub(8))..at.saturating_sub(1).min(to))
            .rev()
            .find(|&index| {
                let name = if at == end {
                    &out[index..]
                } else {
                    &out[index..at]
                };
                crate::unicode::symbols::unicode_math_operator_prefix(name).is_some()
            })
    };
    let mut breaks = SmallVec::<[usize; 2]>::new();
    if last_name(start, end).is_none() {
        return breaks;
    }
    // `fewest[at - start]`: the fewest breaks before `at` with one at `at`,
    // and where the letters before it start; a break goes no later than `to`.
    let limit = to.min(end - 1);
    let mut fewest = vec![(u32::MAX, start); end - start + 1];
    fewest[0].0 = 0;
    for at in start + 1..=end {
        if at > limit && at != end {
            continue;
        }
        // Letters from `from` on end with no name if they start after the
        // last name (at most 7 starts), and from the start, with no break
        // before, if none ends here.
        let best = match last_name(start, at) {
            Some(name) => (name + 1..at)
                .filter(|&from| fewest[from - start].0 != u32::MAX)
                .min_by_key(|&from| fewest[from - start].0),
            None => Some(start),
        };
        if let Some(from) = best {
            let count = fewest[from - start].0 + u32::from(at != end);
            fewest[at - start] = (count, from);
        }
    }
    if fewest[end - start].0 == u32::MAX {
        return breaks;
    }
    let mut at = fewest[end - start].1;
    while at > start {
        breaks.push(at);
        at = fewest[at - start].1;
    }
    breaks.reverse();
    breaks
}

/// Whether `written` ends with a script that is only a sign (`x^-`), which
/// the reader would make the sign of an operand right after it (`x^-y`).
fn ends_with_script_sign(written: &str) -> bool {
    let mut chars = written.chars().rev();
    chars
        .next()
        .is_some_and(|c| matches!(c, '-' | '+' | '\u{2212}'))
        && chars
            .next()
            .is_some_and(|c| matches!(c, '_' | '^' | '┬' | '┴'))
}

/// The UnicodeMath operator between a fraction's numerator and denominator:
/// `¦` stacks them without a bar (`\atop`), and the fraction slash `⁄` builds
/// a skewed fraction (UTN #28 section 2.1).
fn fraction_operator(kind: FractionKind) -> char {
    match kind {
        FractionKind::NoBar => '\u{A6}',
        FractionKind::Skewed => '\u{2044}',
        _ => '/',
    }
}

fn is_closing_fence(glyph: &str) -> bool {
    let mut chars = glyph.chars();
    chars.next().is_some_and(|c| opening_fence(c).is_some()) && chars.next().is_none()
}

/// Whether `node` is a closing fence symbol, possibly with scripts.
fn ends_in_fence(node: &MathNode) -> bool {
    match node {
        MathNode::Symbol(_, glyph) => is_closing_fence(glyph),
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. }
        | MathNode::Accent { base, .. } => ends_in_fence(base),
        _ => false,
    }
}

/// Compact counterpart of [`ends_in_fence`].
fn ends_in_fence_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Symbol(_, sid) => is_closing_fence(arena.str_val(sid)),
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
        | CompactNode::Accent { base, .. } => ends_in_fence_c(arena, base),
        _ => false,
    }
}

/// Whether a script is attached to an empty n-ary operator. The operator's
/// own scripts are unambiguous, but a following fraction bar would otherwise
/// be taken as part of its n-aryand.
fn is_scripted_empty_nary(node: &MathNode, style: MathStyle) -> bool {
    let base = match select_mathchoice(node, style) {
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. } => base,
        _ => return false,
    };
    matches!(
        select_mathchoice(base, style),
        MathNode::Nary { body, .. }
            if matches!(&**body, MathNode::Row(children) if children.is_empty())
    )
}

/// Compact counterpart of [`is_scripted_empty_nary`].
fn is_scripted_empty_nary_c(arena: &AstArena, id: NodeId, style: MathStyle) -> bool {
    let base = match *arena.node(select_mathchoice_c(arena, id, style)) {
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => base,
        _ => return false,
    };
    matches!(
        *arena.node(select_mathchoice_c(arena, base, style)),
        CompactNode::Nary { body, .. }
            if matches!(*arena.node(body), CompactNode::Row(span) if span.is_empty())
    )
}

/// Write a fraction operand. The reader drops parentheses around one
/// (UTN #28 section 2.1), so a compound operand is parenthesized and so is a
/// parenthesized one (`((a+b))/c` keeps its parentheses); an operand that
/// writes as nothing is an empty group (`〖〗/y`).
fn write_fraction_arg(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    let start = out.len();
    match select_mathchoice(node, style) {
        MathNode::Row(children) if children.len() > 1 => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        // A styled run with a symbol in it (`\mathrm{1,000}`) is a row too.
        MathNode::Styled(_, children)
            if children.len() > 1
                && children.iter().any(|child| {
                    !matches!(child, MathNode::Identifier(_) | MathNode::Number(_))
                }) =>
        {
            parenthesized(out, |out| write_node(out, node, style));
        },
        MathNode::Fraction { .. } => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        MathNode::Fenced { open, close, .. } if open == "(" || !is_bracket_pair(open, close) => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        // An empty n-ary operator with scripts needs an invisible group as a
        // whole fraction operand (`〖∑_i〗/x`). Without it the slash becomes
        // part of the n-aryand and the operator absorbs the denominator.
        node if is_scripted_empty_nary(node, style) => {
            invisible_group(out, |out| write_node(out, node, style));
        },
        // An operator alone is not an operand (`(+)/2`), and an n-ary
        // operator would take the fraction as its n-aryand (`(∑ a)/b`).
        // A closing fence would take the run from its opening one.
        node if matches!(node, MathNode::Nary { .. })
            || operand_edge(node) == OperandEdge::NaryOperator
            || operand_edge(node) == OperandEdge::Break
            || ends_in_fence(node) =>
        {
            parenthesized(out, |out| write_node(out, node, style));
        },
        _ => write_node(out, node, style),
    }
    let word = out[start..].contains(' ')
        && matches!(select_mathchoice(node, style), MathNode::Identifier(_));
    // A broken word is one operand (`(i nf)/2`), and so is a literal
    // symbol, which is no operand of a fraction alone (`(\()/2`).
    if word || out[start..].starts_with('\\') {
        out.insert(start, '(');
        out.push(')');
    }
    group_null_operand(out, start, true);
}

/// Write a radical or enclosure operand, parenthesized unless it is one
/// letter or digit. One that writes as nothing is an empty group (`√〖〗`):
/// `√()` reads back as visible parentheses.
fn write_paren_if_complex(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    let start = out.len();
    write_paren_if_complex_unguarded(out, node, style);
    group_null_operand(out, start, true);
}

fn write_paren_if_complex_unguarded(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle) {
    match select_mathchoice(node, style) {
        // Already bracketed.
        MathNode::MathAtom { atom_type, content } if bracketed_atom(*atom_type, content) => {
            write_node(out, node, style)
        },
        MathNode::Row(children) if children.len() > 1 => {
            parenthesized(out, |out| write_node(out, node, style));
        },
        MathNode::Identifier(s) if s.chars().count() == 1 => {
            write_node(out, node, style);
        },
        MathNode::Number(s) if s.chars().count() == 1 => {
            write_node(out, node, style);
        },
        _ => {
            parenthesized(out, |out| write_node(out, node, style));
        },
    }
}

/// Whether an atom of `atom_type` around `content` is written in `〖…〗`: an
/// inner atom, and TeX's group, an ordinary atom, which the reader reads
/// `〖…〗` as (UTN #28 section 3.18). TeX's empty atom is written U+200B, and
/// a grouped space (`〖\u{2009}〗`) is written apart.
fn bracketed_atom(atom_type: MathAtomType, content: &MathNode) -> bool {
    match atom_type {
        MathAtomType::Inner => true,
        MathAtomType::Ord => {
            // The brace is already grouped for its label. If the whole
            // stack takes another script, write_base supplies its group.
            !crate::ast::atoms::brace_label_math(content)
                && !matches!(content, MathNode::Space(_))
                && !matches!(content, MathNode::Row(children) if children.is_empty())
                && !matches!(content, MathNode::Symbol(_, glyph) if is_blank_glyph(glyph))
        },
        _ => false,
    }
}

/// Whether `glyph` is blanks, which the reader skips in a group (`〖 〗` is
/// empty): an ordinary atom around them is written as they are.
fn is_blank_glyph(glyph: &str) -> bool {
    !glyph.is_empty() && glyph.chars().all(crate::reader::unicode_math::is_blank)
}

/// [`bracketed_atom`] for compact trees.
fn bracketed_atom_c(arena: &AstArena, atom_type: MathAtomType, content: NodeId) -> bool {
    match atom_type {
        MathAtomType::Inner => true,
        MathAtomType::Ord => {
            !crate::ast::atoms::brace_label(arena, content)
                && !matches!(*arena.node(content), CompactNode::Space(_))
                && !matches!(*arena.node(content), CompactNode::Row(span) if span.is_empty())
                && !matches!(*arena.node(content), CompactNode::Symbol(_, sid)
                    if is_blank_glyph(arena.str_val(sid)))
        },
        _ => false,
    }
}

fn select_mathchoice(node: &MathNode, style: MathStyle) -> &MathNode {
    let mut node = node;
    loop {
        match node {
            MathNode::MathChoice {
                display,
                text,
                script,
                script_script,
            } => node = style.choose(display, text, script, script_script),
            // A row of one child writes as the child; only normalization
            // removes it (`\hat{\max}` from the builder).
            MathNode::Row(children) if children.len() == 1 => node = &children[0],
            // These write as their content.
            MathNode::MathAtom { atom_type, content }
                if !bracketed_atom(*atom_type, content)
                    && !matches!(&**content, MathNode::Row(children) if children.is_empty())
                    && !matches!(&**content, MathNode::Space(_)) =>
            {
                node = content;
            },
            // A color UnicodeMath spells and a cancellation write as `✎(…)`
            // and `▭(…)`.
            MathNode::Color { color, content } if !is_unicode_math_color(color) => {
                node = content;
            },
            // A delimiter of a TeX size is written `├1(┤ `.
            MathNode::Scaled { .. } if fixed_delimiter(node).is_some() => return node,
            MathNode::Scaled { content, .. }
            | MathNode::RaiseBox { content, .. }
            | MathNode::Reflect { content, .. } => node = content,
            _ => return node,
        }
    }
}

fn write_nodes_with_style(out: &mut dyn UnicodeSink, nodes: &[MathNode], style: MathStyle) {
    write_nodes_tracking(out, nodes, style, None);
}

/// Write `nodes`; with `applied`, record the offsets of the spaces written
/// between a function name and its argument (see [`continues_naryand`]).
fn write_nodes_tracking<N: std::borrow::Borrow<MathNode>>(
    out: &mut dyn UnicodeSink,
    nodes: &[N],
    style: MathStyle,
    mut applied: Option<&mut SmallVec<[usize; 4]>>,
) {
    let mut current_style = style;
    let mut wrote_node = false;
    let mut previous = None;
    // Whether the node written last is a point of punctuation.
    let mut point = false;
    let mut takes_prime = false;
    // The node written last, asked lazily whether it takes a prime and
    // whether it ends in a null fence side.
    let mut last = None;
    let mut function = false;
    let mut edge = OperandEdge::Break;
    // Start of the letters of the identifiers written last.
    let mut word = None;
    let mut struck = false;
    // How many pairs of delimiters of fixed size are open.
    let mut within = 0_usize;
    // Scripts on nothing written in a group of their own, found when the
    // first script on nothing is written: most lists have none.
    let mut grouped_at: Option<SmallVec<[usize; 2]>> = None;
    // Whether what was written last is an n-ary operator with an operator
    // n-aryand, or primes written between null sides after it (see
    // [`is_operator_nary`]), and whether the output ends with that side.
    let mut after_operator_nary = false;
    let mut fenced = false;
    let paired = fixed_pairs(nodes, |node, pending| match node.borrow() {
        node @ (MathNode::Symbol(SymbolKind::Open, _)
        | MathNode::Scaled { .. }
        | MathNode::MathAtom { .. }) => fixed_delimiter(node)?.opens,
        node @ MathNode::Symbol(SymbolKind::Close, _) if pending => fixed_delimiter(node)?.opens,
        MathNode::Superscript { base, .. }
        | MathNode::Subscript { base, .. }
        | MathNode::SubSup { base, .. }
            if pending =>
        {
            scripted_close(base).map(|_| false)
        },
        _ => None,
    });
    for (index, node) in nodes.iter().enumerate() {
        let node = node.borrow();
        if let MathNode::StyleSwitch(value) = node {
            current_style = MathStyle::branch_from_switch(*value);
            continue;
        }
        if std::mem::take(&mut struck) {
            continue;
        }
        if let MathNode::Symbol(_, glyph) = node
            && glyph == "\u{0338}"
            && let Some(next) = nodes.get(index + 1).map(std::borrow::Borrow::borrow)
            && let MathNode::Symbol(_, next) = select_mathchoice(next, current_style)
            && let Some(negated) = negated_glyph(next)
        {
            let end = out.len();
            track_word(out, &mut word, end, false);
            out.push_str(&negated);
            edge = symbol_edge(next);
            previous = None;
            takes_prime = true;
            last = None;
            function = false;
            wrote_node = true;
            struck = true;
            after_operator_nary = false;
            continue;
        }
        let selected = select_mathchoice(node, current_style);
        let identifier = is_word(selected);
        let mut before = out.len();
        if wrote_node && !after_opening(out) && needs_space_before_with_style(node, current_style) {
            out.push(' ');
        }
        let mut start = out.len();
        let next = || {
            nodes[index + 1..]
                .iter()
                .map(std::borrow::Borrow::borrow)
                .find(|node| match node {
                    MathNode::StyleSwitch(_) => false,
                    MathNode::Row(children) => !children.is_empty(),
                    _ => true,
                })
        };
        let open = matches!(node, MathNode::Nary { .. }) && ends_in_function(node, current_style);
        let grouped = open && next().is_some_and(|next| splits_naryand(next, current_style));
        // The opening side of a pair opens a group: a prime after it is
        // the first of its content, written with no space (`├0(′┤0)`).
        let mut opened = false;
        let paired_here = !paired.is_empty() && paired.binary_search(&index).is_ok();
        // A separator glyph written in a pair (`║0`), which ends in no blank.
        let mut middle = false;
        let mut prime_grouped = false;
        let mut fenced_here = false;
        // A script on nothing whose base is written as a group of its own
        // (see [`group_script`]): it ends as the script does.
        let mut script_grouped = false;
        let mut grouped_script = None;
        // Within a list a word is broken once what follows it is written.
        if identifier {
            write_word(out, selected);
        } else if paired_here {
            match fixed_delimiter(node) {
                Some(delimiter) => {
                    opened = delimiter.opens == Some(true);
                    delimiter.write(out, false);
                },
                None => write_scripted_close(out, |out| write_node(out, node, current_style)),
            }
            if opened {
                within += 1;
            } else {
                within = within.saturating_sub(1);
            }
        } else if after_operator_nary && let Some(primes) = leading_primes(selected) {
            prime_grouped = true;
            write_node(out, selected, current_style);
            fenced_here = fence_primes(out, start, primes);
        } else if within > 0
            && let MathNode::Symbol(kind, glyph) = selected
            && let Some(glyph) = pair_middle(*kind, glyph)
        {
            middle = true;
            out.push('║');
            out.push(glyph);
        } else if matches!(
            node,
            MathNode::Row(_)
                | MathNode::Subscript { .. }
                | MathNode::Superscript { .. }
                | MathNode::SubSup { .. }
        ) && matches!(lead_kind(node), LeadKind::Script | LeadKind::Switched)
            && next_grouped(
                grouped_at.get_or_insert_with(|| {
                    let kinds: SmallVec<[LeadKind; 8]> =
                        nodes.iter().map(|node| lead_kind(node.borrow())).collect();
                    grouped_scripts(&kinds)
                }),
                index,
            )
        {
            write_node(out, selected, current_style);
            script_grouped = group_script(out, start, true);
        } else if grouped {
            write_nary(out, node, current_style, true);
        } else {
            write_node(out, node, current_style);
        }
        if grouped_point(selected, &nodes[index + 1..]) {
            group_point(out);
        }
        // A group of switches, written as nothing, leaves it.
        after_operator_nary = prime_grouped
            || is_operator_nary(selected)
            || (after_operator_nary && writes_nothing(selected));
        if matches!(selected, MathNode::Row(row) if row.len() > 1)
            && index > 0
            && matches!(nodes[index - 1].borrow(), MathNode::Symbol(_, s) if s == "\u{2061}")
        {
            start = group_argument(out, start);
            before = before.min(start);
        }
        let current = operand_edge(selected);
        let current = if open && !grouped && current == OperandEdge::Naryand {
            OperandEdge::NaryandFunction
        } else {
            current
        };
        // Asked only where it matters: it follows the previous node down.
        let previous_operator =
            || previous.is_some_and(|(node, style)| needs_operator_terminator(node, style));
        // As in `write_nodes_c_tracking`: a row written without a group.
        let (first, current) = match selected {
            // Of switches and a script on nothing, written as the script.
            MathNode::Row(children) if script_grouped => {
                grouped_script = grouped_row_script(children);
                let edge = grouped_script.map_or(current, operand_edge);
                (edge, edge)
            },
            MathNode::Row(children) if !out[start..].starts_with('〖') => {
                row_edges(children).unwrap_or((current, current))
            },
            _ => (current, current),
        };
        separate_following_operand(
            out,
            start,
            previous_operator,
            || takes_prime && last.is_none_or(|(node, _, _)| takes_prime_after(node)),
            || {
                fenced
                    || last
                        .is_some_and(|(node, paired, style)| ends_in_null_side(node, paired, style))
            },
            || {
                (
                    last.is_some_and(|(node, _, _)| ends_in_ordinary_point(node)),
                    is_ordinary_point(selected),
                )
            },
            edge,
            first,
        );
        // As in `write_nodes_c_tracking`: a point of punctuation.
        if std::mem::replace(
            &mut point,
            matches!(selected, MathNode::Symbol(SymbolKind::Punctuation, _)),
        ) {
            separate_point(out, start);
        }
        if let Some(applied) = applied.as_deref_mut() {
            record_applied_space(applied, out, before, function);
        }
        // A node written as nothing separates nothing.
        if out.len() == before {
            continue;
        }
        track_word(out, &mut word, start, identifier);
        if matches!(selected, MathNode::PreScripts { .. })
            && let Some(letter) = prescripted_letter(selected, current_style)
            && out.ends_with(letter)
        {
            word = Some(out.len() - letter.len());
        }
        previous = Some((grouped_script.unwrap_or(node), current_style));
        takes_prime = !opened;
        last = Some((node, paired_here || middle, current_style));
        fenced = fenced_here;
        function = applied.is_some() && is_function_head(selected);
        edge = current;
        wrote_node = true;
    }
    if let Some(from) = word {
        let end = out.len();
        break_function_names(out, from, end);
    }
}

/// Whether `node` writes as a function name the reader takes the operand
/// after as the argument of (`sin`, `sin^2`, `lim_(n→∞)`; UTN #28 section
/// 3.5).
fn is_function_head(node: &MathNode) -> bool {
    match node {
        MathNode::Operator(attr) => is_unicode_function(&attr.name),
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. }
        | MathNode::Underscript { base, .. }
        | MathNode::Overscript { base, .. }
        | MathNode::UnderOver { base, .. } => is_function_head(base),
        _ => false,
    }
}

/// Compact counterpart of [`is_function_head`].
fn is_function_head_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Operator { name, .. } => is_unicode_function(arena.str_val(name)),
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
        | CompactNode::Underscript { base, .. }
        | CompactNode::Overscript { base, .. }
        | CompactNode::UnderOver { base, .. } => is_function_head_c(arena, base),
        _ => false,
    }
}

/// Record the space at the start of `out[before..]`, written between two
/// n-aryand factors, when the reader goes on past it (UTN #28 sections 3.4
/// and 3.5): after a function name (`∑ log k`) and before a differential
/// (`∫ x^2 ⅆx`).
fn record_applied_space(
    applied: &mut SmallVec<[usize; 4]>,
    out: &str,
    before: usize,
    function: bool,
) {
    let written = &out[before..];
    let Some(next) = written.strip_prefix(' ') else {
        return;
    };
    // As the reader decides: not at a closing fence, quoted text, an
    // operator or white space.
    let continues = next.starts_with(['\u{2145}', '\u{2146}'])
        || (function
            && next.starts_with(|c: char| {
                !c.is_whitespace()
                    && !breaks_naryand(c)
                    && !matches!(c, '"' | ')' | ']' | '}' | '|' | '\u{2016}' | '〗')
            }));
    if continues {
        applied.push(before);
    }
}

/// Whether the n-aryand written at `out[start..]` is read back whole: it has
/// no space outside brackets but those of `applied` (in increasing order).
/// Spaces inside a balanced bracket pair are read with the group.
fn continues_naryand(out: &str, start: usize, applied: &[usize]) -> bool {
    let mut applied = applied.iter().peekable();
    let mut closers = SmallVec::<[char; 8]>::new();
    for (index, c) in out[start..].char_indices() {
        match c {
            '(' => closers.push(')'),
            '[' => closers.push(']'),
            '{' => closers.push('}'),
            '〖' => closers.push('〗'),
            ')' | ']' | '}' | '〗' => {
                if closers.pop() != Some(c) {
                    return false;
                }
            },
            // Quoted text may hold anything.
            '"' => return false,
            ' ' if closers.is_empty() && applied.next_if_eq(&&(start + index)).is_none() => {
                return false;
            },
            _ => {},
        }
    }
    closers.is_empty()
}

/// Insert an ignored source separator where the reader would otherwise
/// join the node written from `start` on to what precedes it: an operand
/// after a named function, a digit after a digit, and a prime after a node
/// that takes it as a superscript (UTN #28 reads `y′` as `y` primed, so the
/// sibling prime of LaTeX `y{'}` is written `y ′`).
#[allow(clippy::too_many_arguments)]
fn separate_following_operand(
    out: &mut dyn UnicodeSink,
    start: usize,
    previous_operator: impl FnOnce() -> bool,
    takes_prime: impl FnOnce() -> bool,
    null_side: impl FnOnce() -> bool,
    ordinary_points: impl FnOnce() -> (bool, bool),
    previous: OperandEdge,
    current: OperandEdge,
) {
    let Some(first) = out[start..].chars().next() else {
        return;
    };
    // A null fence side takes one space as its blank (`├1(┤ `, `├(x┤1 `),
    // as the writer recorded: another ends the operand, so that what follows
    // is not joined to the fence (`├1(┤  a/b` is not `├1(┤ a` over `b`) and
    // a prime is not its script (`├1 ┤1  ′`). After a closing side of a pair
    // an operand reads apart already (`├1(x┤1 a/b`), but not after a
    // separator between sides of no size, which the reader drops
    // (`├0 ║0┤0  a/b`).
    if out[..start].ends_with(' ')
        && !first.is_whitespace()
        && (is_prime_char(first) || out[..start].ends_with("┤ ") || out[..start].ends_with("┤0 "))
        && null_side()
    {
        out.insert(start, ' ');
        return;
    }
    let alphanumeric = is_alphanumeric(first);
    let signed = !alphanumeric
        && (starts_signed_script_operand(first)
            || pairs_bars(first)
            || matches!(first, '\u{2308}' | '\u{230A}'));
    let previous_operator = (alphanumeric || signed || first == '.') && previous_operator();
    // Adjacent numbers would read as one (`1 12′` is not `112′`, `𝟏 𝟐` is
    // not `𝟏𝟐`, `0 .1′` is not `0.1′`, `2. 5′` is not `2.5′`, `b. .5′` is
    // not `b..5′`), as the reader's number lexer says. A separate
    // ordinary point before a number is already grouped (`〖.〗5`).
    let digits = out.number_across(start).is_some_and(|taken| {
        // A point still written bare can join an adjacent number
        // (`2._x`). A point of punctuation does not
        // (`.5 .(2)`, and see `separate_point`), nor a number that starts
        // with its point (`b. .5′`).
        // A bound or an accent on the digits would go on the number
        // (`2. 2┬x`); a script on its last digit is drawn the same.
        let (previous_point, current_point) = ordinary_points();
        let decorated = out[start + taken..]
            .starts_with(|c: char| matches!(c, '┬' | '┴') || is_unicode_combining_accent(c));
        decorated
            || !((previous_point && first.is_ascii_digit())
                || (current_point && first == '.' && taken == 1))
    });
    // A point would go on with the number that ends a script, a denominator
    // or an n-aryand (`x^2 .5` is not `x^2.5`).
    let point = first == '.';
    // A fraction's numerator and denominator are whole operands (UTN #28
    // section 2.1): a fraction after an operand (`a b/c`) and a factor
    // after a fraction (`a/b c`, `a/b (c)`) are set apart.
    let fraction = (current == OperandEdge::Fraction
        && (previous != OperandEdge::Break || out[..start].ends_with('.')))
        || (matches!(previous, OperandEdge::Fraction | OperandEdge::Naryand)
            && (alphanumeric || matches!(first, '(' | '〖' | '!' | '.')))
        // An n-aryand goes on at anything but an operator or a closing
        // fence (`∑ a [b]`, `∑ a/b ∞`).
        || (previous == OperandEdge::NaryandFunction && alphanumeric)
        || (previous == OperandEdge::Naryand
            && !first.is_whitespace()
            && match first {
                // An opening bar or bra goes on with it, a closing one does
                // not (`|∑ a|`).
                '|' | '\u{2016}' => !in_open_bar(&out[..start]),
                '\u{27E8}' => true,
                '"' | ')' | ']' | '}' | '〗' | '\u{27E9}' | '\u{2309}' | '\u{230B}' => false,
                _ => !breaks_naryand(first),
            });
    // A digit immediately after an n-ary glyph is a UTN 28 placement control
    // when it is adjacent to that glyph. Keep an independently scripted (or
    // plain) numeric sibling separate from an empty n-ary operator.
    let nary_control = previous == OperandEdge::NaryOperator && first.is_ascii_digit();
    // A script that is only a sign takes an operand after it (`x^- y` is
    // not `x^-y`, UTN #28 appendix A `soperand`).
    let sign = previous_operator
        && (signed || starts_signed_script_operand(first))
        && ends_with_script_sign(&out[..start]);
    // A radical or box sign written alone (not a radical, which writes its
    // radicand) would take the operand after it (`√ y` is not `√y`).
    let before = &out[..start];
    let prefix = before.as_bytes().last().is_some_and(|byte| *byte >= 0x80)
        && before.ends_with(|c| matches!(c, '√' | '∛' | '∜') || takes_box_operand(c))
        && !first.is_whitespace();
    let joins = prefix
        || (previous_operator && (alphanumeric || point))
        || (is_prime_char(first) && takes_prime())
        || digits
        || fraction
        || nary_control
        || sign;
    if joins && !out[..start].ends_with(' ') {
        out.insert(start, ' ');
    }
}

/// A number that would absorb a bare point. Syntax in a number is quoted.
fn starts_with_digit(number: &str) -> bool {
    number.as_bytes().first().is_some_and(u8::is_ascii_digit) && !quotes_name(number)
}

/// A point stored separately from the digits is an ordinary symbol. A
/// blank would turn it into punctuation. The point may itself be the
/// preceding operator's body (`\sum {.}5`).
fn grouped_point(node: &MathNode, following: &[impl std::borrow::Borrow<MathNode>]) -> bool {
    let mut point = node;
    while let MathNode::Nary { op, body, .. } = point
        && is_nary_char(*op)
    {
        point = body;
    }
    matches!(point, MathNode::Symbol(SymbolKind::Ordinary, glyph) if glyph == ".")
        && matches!(following.first().map(std::borrow::Borrow::borrow),
            Some(MathNode::Number(n)) if starts_with_digit(n))
}

fn grouped_point_c(arena: &AstArena, id: NodeId, following: &[NodeId]) -> bool {
    let mut point = arena.node(id);
    while let CompactNode::Nary { op, body, .. } = *point
        && is_nary_char(op)
    {
        point = arena.node(body);
    }
    matches!(*point, CompactNode::Symbol(SymbolKind::Ordinary, sid) if arena.str_val(sid) == ".")
        && matches!(following.first().map(|&next| arena.node(next)),
            Some(CompactNode::Number(sid)) if starts_with_digit(arena.str_val(*sid)))
}

fn group_point(out: &mut dyn UnicodeSink) {
    if !out.stopped() && out.ends_with('.') {
        let start = out.len() - 1;
        out.insert(start, '〖');
        out.close_list('〗', start, OperandKind::Invisible);
    }
}

/// Whether `node` is an ordinary point (TeX's `.`, which its numbers have),
/// not one of punctuation (`\ldotp`), or one with scripts.
fn is_ordinary_point(node: &MathNode) -> bool {
    match node {
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. } => is_ordinary_point(base),
        MathNode::Symbol(kind, glyph) => glyph == "." && *kind != SymbolKind::Punctuation,
        _ => false,
    }
}

/// [`is_ordinary_point`] for compact trees.
fn is_ordinary_point_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => is_ordinary_point_c(arena, base),
        CompactNode::Symbol(kind, sid) => {
            kind != SymbolKind::Punctuation && arena.str_val(sid) == "."
        },
        _ => false,
    }
}

/// Whether `node` is written ending in an ordinary point: the point, or an
/// n-aryand, a prescripts' base or a row ending in one (`∑ .`, `(_2).`).
fn ends_in_ordinary_point(node: &MathNode) -> bool {
    match node {
        MathNode::Nary { body, .. } | MathNode::PreScripts { base: body, .. } => {
            ends_in_ordinary_point(body)
        },
        MathNode::Row(children) => children.last().is_some_and(ends_in_ordinary_point),
        _ => is_ordinary_point(node),
    }
}

/// [`ends_in_ordinary_point`] for compact trees.
fn ends_in_ordinary_point_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Nary { body, .. } | CompactNode::PreScripts { base: body, .. } => {
            ends_in_ordinary_point_c(arena, body)
        },
        CompactNode::Row(span) => arena
            .children(span)
            .last()
            .is_some_and(|&last| ends_in_ordinary_point_c(arena, last)),
        _ => is_ordinary_point_c(arena, id),
    }
}

/// Set what is at `out[start..]` apart from the point of punctuation before
/// it, which the reader would take into a number (`. 5`, `b. .5`).
fn separate_point(out: &mut dyn UnicodeSink, start: usize) {
    if out[..start].ends_with('.') && out.number_across(start).is_some() {
        out.insert(start, ' ');
    }
}

/// Set the fence content at `out[start..]`, which starts with a fraction, apart
/// from an opening bar that the reader would not pair with the closing one
/// (`| a/b+|`, `|a| b/c||`).
fn separate_bar_content(out: &mut dyn UnicodeSink, start: usize) {
    let Some(bar) = out[..start].chars().next_back().filter(|&c| is_bar(c)) else {
        return;
    };
    let open = start - bar.len_utf8();
    // Its bracket level up to it, or as much of it as is near.
    let mut level = 0;
    let mut depth = 0_usize;
    for (read, (index, c)) in out[..open].char_indices().rev().enumerate() {
        match c {
            ')' | ']' | '}' | '〗' => depth += 1,
            '(' | '[' | '{' | '〖' if depth == 0 => level = index + c.len_utf8(),
            '(' | '[' | '{' | '〖' => depth -= 1,
            _ if read == 128 => level = index,
            _ => {},
        }
        if level > 0 {
            break;
        }
    }
    let written = &out[level..];
    let pairs = |after: &str| {
        let text = format!("{written}{bar}{after}");
        pair_bars_at(&text, open - level) == Some(written.len())
    };
    if written.len() > 2048 || !pairs("") || !pairs("x") {
        out.insert(start, ' ');
    }
}

fn is_bar(c: char) -> bool {
    matches!(c, '|' | '\u{2016}')
}

/// Whether an odd number of bars are at the bracket level that `before` ends
/// in.
fn in_open_bar(before: &str) -> bool {
    let mut depth = 0_usize;
    let mut bars = 0_usize;
    for c in before.chars().rev().take(64) {
        match c {
            ')' | ']' | '}' | '〗' => depth += 1,
            '(' | '[' | '{' | '〖' if depth == 0 => break,
            '(' | '[' | '{' | '〖' => depth -= 1,
            '|' | '\u{2016}' if depth == 0 => bars += 1,
            _ => {},
        }
    }
    bars % 2 == 1
}

/// Separate the sibling written from `start` on from a script before it
/// that would take it (`x_i y`, not `x_iy`), in a list written without
/// [`write_nodes_with_style`] (a fence or a styled run).
fn separate_after_script(
    out: &mut dyn UnicodeSink,
    start: usize,
    previous_operator: bool,
    takes_prime: impl FnOnce() -> bool,
    null_side: impl FnOnce() -> bool,
) {
    separate_following_operand(
        out,
        start,
        || previous_operator,
        takes_prime,
        null_side,
        || (false, false),
        OperandEdge::Break,
        OperandEdge::Break,
    );
}

/// Write an n-ary operator. `grouped`: group an n-aryand that ends in a
/// function name, which the reader would give the operand after it.
fn write_nary(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle, grouped: bool) {
    if let MathNode::Nary {
        op,
        sub,
        sup,
        body,
        limits,
    } = node
    {
        out.push(*op);
        if let Some(control) = nary_control(*op, *limits, style, sub.is_some() || sup.is_some()) {
            out.push(control);
        }
        if let Some(s) = sub {
            out.push('_');
            write_script_arg(out, s, style.sub());
        }
        if let Some(s) = sup {
            out.push('^');
            write_script_arg(out, s, style.sup());
        }
        out.push(' ');
        write_naryand(out, body, style, grouped);
    }
}

/// Whether `node` is an n-aryand whose last factor is a function name.
fn ends_in_function(node: &MathNode, style: MathStyle) -> bool {
    let node = select_mathchoice(node, style);
    match node {
        MathNode::Row(children) => children
            .last()
            .is_some_and(|last| is_function_head(select_mathchoice(last, style))),
        MathNode::Nary { body, .. } => ends_in_function(body, style),
        _ => is_function_head(node),
    }
}

/// Whether the n-aryand before `next` must be kept from taking it: a script
/// with no base of its own joins what it follows there (`∏ 〖cos〗 〖〗_i`).
fn splits_naryand(next: &MathNode, style: MathStyle) -> bool {
    match select_mathchoice(next, style) {
        MathNode::Row(children) | MathNode::Styled(_, children) => children
            .first()
            .is_none_or(|first| splits_naryand(first, style)),
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. } => splits_naryand(base, style),
        MathNode::PreScripts { .. } => true,
        _ => false,
    }
}

/// Compact counterpart of [`write_nary`].
fn write_nary_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
    grouped: bool,
) {
    if let CompactNode::Nary {
        op,
        sub,
        sup,
        body,
        limits,
    } = *arena.node(id)
    {
        out.push(op);
        if let Some(control) = nary_control(op, limits, style, sub.is_some() || sup.is_some()) {
            out.push(control);
        }
        if sub.is_some() {
            out.push('_');
            write_script_arg_c(out, arena, sub, style.sub());
        }
        if sup.is_some() {
            out.push('^');
            write_script_arg_c(out, arena, sup, style.sup());
        }
        out.push(' ');
        write_naryand_c(out, arena, body, style, grouped);
    }
}

/// Emit a UTN 28 n-ary placement control only when it differs from the
/// operator's native default. This keeps ordinary sums and integrals in the
/// familiar spelling while making `\nolimits` and integral `\limits`
/// unambiguous. Unsupported higher control flags are diagnosed by the reader.
/// Movable limits (LaTeX `\sum_i`) are drawn as scripts outside display
/// style, where the reader's above/below default for a sum would move them:
/// they are written as scripts (`∑2_i`).
fn nary_control(op: char, limits: LimitStyle, style: MathStyle, has_limits: bool) -> Option<char> {
    match (is_integral_op(op), limits) {
        (true, LimitStyle::AboveBelow) => Some('1'),
        (false, LimitStyle::SubSup) => Some('2'),
        (false, LimitStyle::Default) if has_limits && !style.is_display() => Some('2'),
        _ => None,
    }
}

#[inline]
fn is_integral_op(op: char) -> bool {
    matches!(op, '\u{222B}'..='\u{2233}' | '\u{2A0B}'..='\u{2A1C}')
}

/// Compact counterpart of [`ends_in_function`].
fn ends_in_function_c(arena: &AstArena, id: NodeId, style: MathStyle) -> bool {
    let id = select_mathchoice_c(arena, id, style);
    match *arena.node(id) {
        CompactNode::Row(span) => arena.children(span).last().is_some_and(|&last| {
            is_function_head_c(arena, select_mathchoice_c(arena, last, style))
        }),
        CompactNode::Nary { body, .. } => ends_in_function_c(arena, body, style),
        _ => is_function_head_c(arena, id),
    }
}

/// Compact counterpart of [`splits_naryand`].
fn splits_naryand_c(arena: &AstArena, next: NodeId, style: MathStyle) -> bool {
    match *arena.node(select_mathchoice_c(arena, next, style)) {
        CompactNode::Row(span) | CompactNode::Styled(_, span) => arena
            .children(span)
            .first()
            .is_none_or(|&first| splits_naryand_c(arena, first, style)),
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => splits_naryand_c(arena, base, style),
        CompactNode::PreScripts { .. } => true,
        _ => false,
    }
}

/// Write an n-ary operator's n-aryand, which the reader takes as the
/// operand after the operator (UTN #28 section 3.4): a row of factors as is
/// (`∑_i a_i b_i`), and anything else that is not one operand, or that is
/// written with a space, in an invisible group (`∑ 〖a+b〗`): the reader
/// keeps parentheses around an n-aryand (`∏_k (1+x_k)`).
fn write_naryand(out: &mut dyn UnicodeSink, node: &MathNode, style: MathStyle, grouped: bool) {
    let node = select_mathchoice(node, style);
    let plain = match node {
        // A fraction is a factor too (`∑ log 1/k`, `∫ f/x ⅆx`); the spaces
        // that would set it apart are checked below.
        MathNode::Row(children) => children.iter().all(|child| {
            !matches!(child, MathNode::StyleSwitch(_))
                && matches!(
                    operand_edge(select_mathchoice(child, style)),
                    OperandEdge::Operand | OperandEdge::Fraction
                )
                // A script on nothing ends an n-aryand (`∑ 〖〗^n⌉`), as a
                // group of the n-aryand ending in one does.
                && !ends_in_script_on_nothing(child)
        }),
        // The reader takes no text as an n-aryand, even with scripts.
        MathNode::Text(..) => false,
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. }
            if matches!(**base, MathNode::Text(..)) =>
        {
            false
        },
        // A word broken by a space (`i nf`) is not one operand.
        MathNode::Identifier(name) => !breaks_word(name),
        // A nested n-ary operator is a whole n-aryand (`∫∫ f`); a lone
        // symbol (LaTeX `\sum (`) has no better spelling.
        _ => true,
    };
    let start = out.len();
    let mut applied = SmallVec::new();
    if let MathNode::Row(children) = node {
        write_nodes_tracking(out, children, style, Some(&mut applied));
    } else if matches!(node, MathNode::Nary { .. }) {
        write_nary(out, node, style, grouped);
    } else if let MathNode::Symbol(kind, glyph) = node
        && is_ordinary_glyph_run(*kind, glyph)
        && naryand_run_written_bare(glyph)
    {
        out.push_str(glyph);
    } else {
        write_node(out, node, style);
    }
    // A space would end the n-aryand early (`∑ 〖y′ sin x〗`), but for one
    // after a function name (`∑ log k`) or before a differential.
    // An operator in a fence the reader does not take as one ends the
    // n-aryand (`∮ 〖|⋅|〗`).
    let is_bars = |node: &MathNode| {
        matches!(select_mathchoice(node, style), MathNode::Fenced { open, close, .. }
            if !is_bracket_pair(open, close))
    };
    let bars = match node {
        MathNode::Row(children) => children.iter().any(is_bars),
        node => is_bars(node),
    } && out[start..].contains(|c| c == ' ' || breaks_naryand(c));
    if reads_whole_with_bars(out, start, grouped) {
        return;
    }
    if bars
        || !plain
        || (matches!(node, MathNode::Row(_)) && splits_at_bar(&out[start..]))
        || (grouped && is_function_head(node))
        || (matches!(node, MathNode::Row(_))
            && (!continues_naryand(out, start, &applied)
                || (grouped && ends_in_function(node, style))))
    {
        out.insert(start, '〖');
        out.push('〗');
    }
}

/// Whether the n-aryand written at `out[start..]` starts with a bar or a
/// bracket that pairs and needs no group (`∑_n |n⟩⟨n|`): the reader takes it whole, and no bar around it
/// pairs with its bars.
fn reads_whole_with_bars(out: &str, start: usize, grouped: bool) -> bool {
    let written = &out[start..];
    !grouped
        && written.starts_with(|c| pairs_bars(c) || matches!(c, '\u{2308}' | '\u{230A}'))
        && written.len() > 4
        && written.len() <= 256
        && !in_open_bar(&out[..start])
        && reads_as_naryand(written)
}

/// Whether the reader would end the n-aryand written `text` at a bar in it
/// that pairs with none there (`∑ 〖a|〗`, not `∑ a|`).
fn splits_at_bar(text: &str) -> bool {
    text.contains(['|', '\u{2016}']) && (text.len() > 256 || !reads_as_naryand(text))
}

/// A script whose base is empty, written `〖〗_2`.
fn is_script_on_nothing_c(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id),
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
            if matches!(*arena.node(base), CompactNode::Row(span) if span.is_empty()))
}

/// Whether `id` is a group of leading scripts on an atom of another class
/// alone (see [`crate::ast::normalize::is_classed_prescripts`]), which the
/// group makes an ordinary atom.
fn is_classed_prescripts_group_c(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::Row(span)
        if matches!(*arena.children(span), [only]
            if crate::ast::normalize::is_classed_prescripts(arena, only)))
}

/// Compact counterpart of [`write_naryand`].
fn write_naryand_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
    grouped: bool,
) {
    // Leading scripts on an atom of another class in their group are an
    // ordinary atom (`∫〖_2,〗`); written bare, the reader takes the scripts
    // on nothing for the n-aryand and the atom for what follows it
    // (`∫ (_2),`), so the group is kept (`∫ 〖(_2),〗`).
    let mut chosen = id;
    while let CompactNode::MathChoice {
        display,
        text,
        script,
        script_script,
    } = *arena.node(chosen)
    {
        chosen = style.choose(display, text, script, script_script);
    }
    let classed = is_classed_prescripts_group_c(arena, chosen);
    let id = select_mathchoice_c(arena, id, style);
    let plain = !classed
        && match *arena.node(id) {
            // A fraction is a factor too (`∑ log 1/k`, `∫ f/x ⅆx`); the spaces
            // that would set it apart are checked below.
            CompactNode::Row(span) => arena.children(span).iter().all(|&child| {
                !matches!(*arena.node(child), CompactNode::StyleSwitch(_))
                && matches!(
                    operand_edge_c(arena, select_mathchoice_c(arena, child, style)),
                    OperandEdge::Operand | OperandEdge::Fraction
                )
                // A script on nothing ends an n-aryand (`∑ 〖〗^n⌉`), as a
                // group of the n-aryand ending in one does (`∫ sin
                // x〖〖〗^n〗` reads back as `∫ 〖sin x〖〗^n〗`).
                && !ends_in_script_on_nothing_c(arena, child)
            }),
            // The reader takes no text as an n-aryand, even with scripts.
            CompactNode::Text(..) => false,
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. }
                if matches!(*arena.node(base), CompactNode::Text(..)) =>
            {
                false
            },
            // A word broken by a space (`i nf`) is not one operand.
            CompactNode::Identifier(sid) => !breaks_word(arena.str_val(sid)),
            // A nested n-ary operator is a whole n-aryand (`∫∫ f`); a lone
            // symbol (LaTeX `\sum (`) has no better spelling.
            _ => true,
        };
    let start = out.len();
    let mut applied = SmallVec::new();
    let row = if let CompactNode::Row(span) = *arena.node(id) {
        write_nodes_c_tracking(out, arena, arena.children(span), style, Some(&mut applied));
        true
    } else if matches!(*arena.node(id), CompactNode::Nary { .. }) {
        write_nary_c(out, arena, id, style, grouped);
        false
    } else if let Some(glyph) = naryand_glyph_run(arena, id, style)
        && naryand_run_written_bare(glyph)
    {
        out.push_str(glyph);
        false
    } else {
        write_node_c(out, arena, id, style);
        false
    };
    // A space would end the n-aryand early (`∑ 〖y′ sin x〗`), but for one
    // after a function name (`∑ log k`) or before a differential.
    // An operator in a fence the reader does not take as one ends the
    // n-aryand (`∮ 〖|⋅|〗`).
    let is_bars = |id: NodeId| {
        matches!(*arena.node(select_mathchoice_c(arena, id, style)),
            CompactNode::Fenced { open, close, .. }
                if !is_bracket_pair(arena.str_val(open), arena.str_val(close)))
    };
    let bars = match *arena.node(id) {
        CompactNode::Row(span) => arena.children(span).iter().any(|&child| is_bars(child)),
        _ => is_bars(id),
    } && out[start..].contains(|c| c == ' ' || breaks_naryand(c));
    if !classed && reads_whole_with_bars(out, start, grouped) {
        return;
    }
    if bars
        || !plain
        || (matches!(*arena.node(id), CompactNode::Row(_)) && splits_at_bar(&out[start..]))
        || (grouped && is_function_head_c(arena, id))
        || (row
            && (!continues_naryand(out, start, &applied)
                || (grouped && ends_in_function_c(arena, id, style))))
    {
        out.insert(start, '〖');
        out.push('〗');
    }
}

/// How a written node meets the operand around it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OperandEdge {
    /// An operator, punctuation, an opening delimiter, a big operator or a
    /// space: it ends the operand before it (as the reader's
    /// `breaks_operand`).
    Break,
    /// An n-ary operator with no n-aryand. A following digit must be
    /// separated because UnicodeMath uses digits immediately after an n-ary
    /// glyph for its placement control (`∮ 1^x`, rather than `∮1^x`).
    NaryOperator,
    /// A factor of an operand.
    Operand,
    /// A fraction: its operands are whole, so it is not a factor of the
    /// operand around it.
    Fraction,
    /// An n-ary operator ending in its n-aryand, a whole operand that a
    /// factor after it would join.
    Naryand,
    /// An n-ary operator whose n-aryand ends in a function name: the reader
    /// gives it the operand after it, spaced or not.
    NaryandFunction,
}

fn is_bar_glyph(glyph: &str) -> bool {
    matches!(glyph, "|" | "\u{2016}")
}

fn symbol_edge(glyph: &str) -> OperandEdge {
    // The reader knows only the glyph, whatever the symbol's class here: an
    // ordinary minus (`\mathord{-}`) reads back as the operator, and `△`
    // (`\vartriangle`) as an ordinary symbol.
    // An opening bracket starts a group, where an operand starts too.
    let breaks = |c| breaks_operand_at(c) || matches!(c, '(' | '[' | '{');
    if !glyph.is_empty() && glyph.chars().all(breaks) {
        OperandEdge::Break
    } else {
        OperandEdge::Operand
    }
}

fn operand_edge(node: &MathNode) -> OperandEdge {
    match node {
        MathNode::Fraction { .. } => OperandEdge::Fraction,
        MathNode::Symbol(SymbolKind::LargeOp, glyph)
            if glyph.chars().next().is_some_and(is_nary_char) && glyph.chars().nth(1).is_none() =>
        {
            OperandEdge::NaryOperator
        },
        MathNode::Symbol(_, glyph) => symbol_edge(glyph),
        // Leading scripts end where their base ends.
        MathNode::PreScripts { base, .. } => operand_edge(base),
        // So is an n-ary operator with its n-aryand.
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. }
            if matches!(select_mathchoice(base, MathStyle::Text), MathNode::Nary { body, .. }
                if !matches!(&**body, MathNode::Row(children) if children.is_empty())) =>
        {
            OperandEdge::Operand
        },
        // So is a base with scripts of its own.
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. }
            if matches!(
                select_mathchoice(base, MathStyle::Text),
                MathNode::Subscript { .. }
                    | MathNode::Superscript { .. }
                    | MathNode::SubSup { .. }
                    | MathNode::Underscript { .. }
                    | MathNode::Overscript { .. }
                    | MathNode::UnderOver { .. }
            ) =>
        {
            OperandEdge::Operand
        },
        // A space is grouped to take a script, and so is a base with
        // leading scripts (`〖(_2)⟨〗^−1`).
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. }
            if matches!(
                select_mathchoice(base, MathStyle::Text),
                MathNode::Space(_) | MathNode::PreScripts { .. } | MathNode::ExplicitSpace { .. }
            ) =>
        {
            OperandEdge::Operand
        },
        // A scripted operator is still an operator, as in the reader.
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. } => match operand_edge(base) {
            OperandEdge::Break => OperandEdge::Break,
            _ => OperandEdge::Operand,
        },
        // A bar it opens with goes on to its closing one (`∑ |a|`).
        MathNode::Nary { body, .. } if matches!(&**body, MathNode::Symbol(_, glyph) if is_bar_glyph(glyph)) => {
            OperandEdge::Operand
        },
        // A nested one ends as it does.
        MathNode::Nary { body, .. } if matches!(&**body, MathNode::Nary { .. }) => {
            match operand_edge(body) {
                OperandEdge::Operand => OperandEdge::Operand,
                _ => OperandEdge::Naryand,
            }
        },
        // An n-ary operator ends with its n-aryand, a whole operand that a
        // factor after it would join (`∑_i a_i b`), like a denominator.
        // (A lone operator symbol body, as LaTeX `\sum (` gives, does not.)
        MathNode::Nary { body, .. }
            if !matches!(&**body, MathNode::Row(c) if c.is_empty())
                && operand_edge(body) != OperandEdge::Break =>
        {
            OperandEdge::Naryand
        },
        // A dropped space is an operand character (U+200B).
        MathNode::Space(width) | MathNode::ExplicitSpace { width, .. } if width.as_f64() <= 0.0 => {
            OperandEdge::Operand
        },
        MathNode::Nary { body, .. } if matches!(&**body, MathNode::Row(children) if children.is_empty()) => {
            OperandEdge::NaryOperator
        },
        MathNode::Nary { .. } | MathNode::Space(_) | MathNode::ExplicitSpace { .. } => {
            OperandEdge::Break
        },
        _ => OperandEdge::Operand,
    }
}

fn operand_edge_c(arena: &AstArena, id: NodeId) -> OperandEdge {
    match *arena.node(id) {
        CompactNode::Fraction { .. } => OperandEdge::Fraction,
        CompactNode::Symbol(SymbolKind::LargeOp, sid)
            if arena.str_val(sid).chars().next().is_some_and(is_nary_char)
                && arena.str_val(sid).chars().nth(1).is_none() =>
        {
            OperandEdge::NaryOperator
        },
        CompactNode::Symbol(_, sid) => symbol_edge(arena.str_val(sid)),
        // Leading scripts end where their base ends, and a group base
        // (`〖〗^2∑ x`) as what it holds.
        CompactNode::PreScripts { base, .. } => match *arena.node(base) {
            CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                ..
            } => operand_edge_c(arena, select_mathchoice_c(arena, base, MathStyle::Text)),
            _ => operand_edge_c(arena, base),
        },
        // So is an n-ary operator with its n-aryand.
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
            if matches!(*arena.node(select_mathchoice_c(arena, base, MathStyle::Text)), CompactNode::Nary { body, .. }
                if !matches!(*arena.node(body), CompactNode::Row(span) if span.is_empty())) =>
        {
            OperandEdge::Operand
        },
        // So is a base with scripts of its own.
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
            if matches!(
                *arena.node(select_mathchoice_c(arena, base, MathStyle::Text)),
                CompactNode::Subscript { .. }
                    | CompactNode::Superscript { .. }
                    | CompactNode::SubSup { .. }
                    | CompactNode::Underscript { .. }
                    | CompactNode::Overscript { .. }
                    | CompactNode::UnderOver { .. }
            ) =>
        {
            OperandEdge::Operand
        },
        // A space is grouped to take a script, and so is a base with
        // leading scripts (`〖(_2)⟨〗^−1`).
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
            if matches!(
                *arena.node(select_mathchoice_c(arena, base, MathStyle::Text)),
                CompactNode::Space(_) | CompactNode::PreScripts { .. }
            ) =>
        {
            OperandEdge::Operand
        },
        // A scripted operator is still an operator, as in the reader.
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => match operand_edge_c(arena, base) {
            OperandEdge::Break => OperandEdge::Break,
            _ => OperandEdge::Operand,
        },
        // An n-ary operator ends with its n-aryand, a whole operand that a
        // factor after it would join (`∑_i a_i b`), like a denominator.
        // (A lone operator symbol body, as LaTeX `\sum (` gives, does not.)
        // A bar it opens with goes on to its closing one (`∑ |a|`).
        CompactNode::Nary { body, .. }
            if matches!(*arena.node(body), CompactNode::Symbol(_, sid)
                if is_bar_glyph(arena.str_val(sid))) =>
        {
            OperandEdge::Operand
        },
        // A nested one ends as it does.
        CompactNode::Nary { body, .. } if matches!(*arena.node(body), CompactNode::Nary { .. }) => {
            match operand_edge_c(arena, body) {
                OperandEdge::Operand => OperandEdge::Operand,
                _ => OperandEdge::Naryand,
            }
        },
        CompactNode::Nary { body, .. }
            if !matches!(*arena.node(body), CompactNode::Row(span) if span.is_empty())
                && operand_edge_c(arena, body) != OperandEdge::Break =>
        {
            OperandEdge::Naryand
        },
        // A dropped space is an operand character (U+200B).
        CompactNode::Space(width) if width.as_f64() <= 0.0 => OperandEdge::Operand,
        CompactNode::Nary { body, .. } if matches!(*arena.node(body), CompactNode::Row(span) if span.is_empty()) => {
            OperandEdge::NaryOperator
        },
        CompactNode::Nary { .. } | CompactNode::Space(_) => OperandEdge::Break,
        _ => OperandEdge::Operand,
    }
}

fn is_unicode_function(name: &str) -> bool {
    crate::unicode::symbols::unicode_math_operator_prefix(name)
        .is_some_and(|(word, _)| word == name)
}

fn needs_operator_terminator(node: &MathNode, style: MathStyle) -> bool {
    match select_mathchoice(node, style) {
        MathNode::Operator(attr) => is_unicode_function(&attr.name),
        // A radicand goes on through letters and digits (`√x y`).
        MathNode::Root { index, .. } if !matches!(&**index, MathNode::Number(s) if s == "3" || s == "4") => {
            false
        },
        MathNode::Sqrt(radicand) | MathNode::Root { radicand, .. } => matches!(
            select_mathchoice(radicand, style),
            MathNode::Identifier(_) | MathNode::Number(_)
        ),
        // A line is a combining mark (`x̅`), as an accent: it takes nothing.
        MathNode::Overscript { over: line, .. } | MathNode::Underscript { under: line, .. }
            if is_overunder_line_node(line) =>
        {
            false
        },
        MathNode::Subscript { .. }
        | MathNode::Superscript { .. }
        | MathNode::SubSup { .. }
        | MathNode::Underscript { .. }
        | MathNode::Overscript { .. }
        | MathNode::UnderOver { .. } => true,
        // A group is bracketed: nothing joins it.
        MathNode::MathAtom { atom_type, content } if bracketed_atom(*atom_type, content) => false,
        MathNode::Color { content, .. }
        | MathNode::MathAtom { content, .. }
        | MathNode::StructuredOperator { content, .. }
        | MathNode::AlignedCell { content, .. }
        | MathNode::SpannedCell { content, .. } => needs_operator_terminator(content, style),
        // Its n-aryand ends it (`∑ =^m a`).
        MathNode::Nary { body, .. } => needs_operator_terminator(body, style),
        MathNode::Cancel { content, .. }
        | MathNode::Scaled { content, .. }
        | MathNode::RaiseBox { content, .. }
        | MathNode::Reflect { content, .. } => needs_operator_terminator(content, style),
        MathNode::Row(children) | MathNode::Styled(_, children) => children
            .last()
            .is_some_and(|last| needs_operator_terminator(last, style)),
        // `(_1)lim b`: the prescripted base ends the written node.
        MathNode::PreScripts { base, .. } => needs_operator_terminator(base, style),
        // A denominator would take a digit or letter after it (`x/y^3 2`).
        MathNode::Fraction { .. } => true,
        _ => false,
    }
}

/// Whether `out` ends in an opening bracket, after which a name or text
/// needs no space: the reader drops one there.
fn after_opening(out: &str) -> bool {
    out.ends_with(['(', '[', '{', '⟨', '〖'])
}

fn needs_space_before_with_style(node: &MathNode, style: MathStyle) -> bool {
    match select_mathchoice(node, style) {
        // A name the reader takes as letters needs no space: it reads back
        // as the letters either way.
        MathNode::Operator(attr) => is_unicode_function(&attr.name),
        MathNode::Text(_, _) => true,
        MathNode::Row(children) => {
            let mut current_style = style;
            for child in children {
                match child {
                    MathNode::StyleSwitch(value) => {
                        current_style = MathStyle::branch_from_switch(*value);
                        continue;
                    },
                    // An empty row writes nothing: what follows is first.
                    MathNode::Row(row) if row.is_empty() => continue,
                    _ => {},
                }
                return needs_space_before_with_style(child, current_style);
            }
            false
        },
        MathNode::Styled(_, children) => {
            let mut current_style = style;
            for child in children {
                if let MathNode::StyleSwitch(value) = child {
                    current_style = MathStyle::branch_from_switch(*value);
                    continue;
                }
                return needs_space_before_with_style(child, current_style);
            }
            false
        },
        MathNode::MathAtom { atom_type, content } if bracketed_atom(*atom_type, content) => false,
        MathNode::MathAtom { content, .. } | MathNode::StructuredOperator { content, .. } => {
            needs_space_before_with_style(content, style)
        },
        _ => false,
    }
}

// ── Compact arena-based write helpers ────────────────────────────────

// Performance note: the compact UnicodeMath writer is measurably slower than
// the legacy one (~147 ns vs ~111 ns on the quadratic formula), the only
// compact writer that does not beat its legacy counterpart. This is *not*
// avoidable redundant work: the dispatch (`match *arena.node(id)`) and the
// parenthesization logic are identical to the other compact writers and to the
// legacy path. The gap is the fixed arena-indirection cost (`arena.node` /
// `arena.str_val` lookups) showing through on the *cheapest* writer — the
// legacy UnicodeMath writer just appends `&str`s with almost no other work, so
// it has nothing to amortize the indirection against, unlike the LaTeX / MathML
// / OMML writers (whose legacy paths pay for escaping and tag construction).
// The absolute cost is sub-150 ns; closing the gap would require restructuring
// the recursive helpers to thread `&CompactNode` instead of `NodeId`, which is
// not worth the churn/regression risk for this format.

/// True when an over/under decoration node is the stretchy overline/underline
/// rule (U+203E), as produced by `\overline`/`\underline`/`\bar`. Such nodes are
/// rendered as a combining overline/underline; any other over/under content
/// (`\overset`, `\overbrace`, arrows, …) must be emitted, not dropped.
fn is_overunder_line(arena: &AstArena, id: NodeId) -> bool {
    matches!(arena.node(id), CompactNode::Symbol(_, sid) if arena.str_val(*sid) == "\u{203E}")
}

fn is_overunder_line_node(node: &MathNode) -> bool {
    matches!(node, MathNode::Symbol(_, text) if text == "\u{203E}")
}

fn has_forced_operator_limits(node: &MathNode, style: MathStyle) -> bool {
    match node {
        MathNode::Operator(attr) => attr.limit_style == LimitStyle::AboveBelow,
        MathNode::StructuredOperator { form, .. } => {
            form.limit_style() == LimitStyle::AboveBelow
                || (style.is_display()
                    && matches!(form, OperatorNameForm::Starred(LimitStyle::Default)))
        },
        MathNode::MathAtom {
            atom_type: MathAtomType::Op,
            content,
        } => has_forced_operator_limits(content, style),
        MathNode::Row(children) if children.len() == 1 => {
            has_forced_operator_limits(&children[0], style)
        },
        _ => false,
    }
}

#[inline(never)]
fn has_forced_operator_limits_c(arena: &AstArena, id: NodeId, style: MathStyle) -> bool {
    match *arena.node(id) {
        CompactNode::Operator { limits, .. } => limits == LimitStyle::AboveBelow,
        CompactNode::StructuredOperator { form, .. } => {
            form.limit_style() == LimitStyle::AboveBelow
                || (style.is_display()
                    && matches!(form, OperatorNameForm::Starred(LimitStyle::Default)))
        },
        CompactNode::MathAtom {
            atom_type: MathAtomType::Op,
            content,
        } => has_forced_operator_limits_c(arena, content, style),
        CompactNode::Row(span) if arena.children(span).len() == 1 => {
            has_forced_operator_limits_c(arena, arena.children(span)[0], style)
        },
        _ => false,
    }
}

/// What a styled run wrote last (see [`write_styled_children_c`]).
#[derive(Clone, Copy)]
enum StyledLast {
    Nothing,
    Run(bool),
    Node(NodeId, MathStyle),
}

fn write_styled_children_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    children: &[NodeId],
    text_style: TextStyle,
    style: MathStyle,
) {
    let mut current_style = style;
    let mut previous_operator = false;
    // What was written last, asked about only where a prime or a blank
    // follows: nothing, a run of text that takes a prime after it or not,
    // or a node at its style.
    let mut last = StyledLast::Nothing;
    let takes_prime = |last: StyledLast| match last {
        StyledLast::Nothing => false,
        StyledLast::Run(takes) => takes,
        StyledLast::Node(id, _) => match *arena.node(id) {
            CompactNode::Text(_, sid) => text_takes_prime(arena.str_val(sid)),
            _ => takes_prime_after_styled_c(arena, id),
        },
    };
    let styled_null = |last: StyledLast| match last {
        StyledLast::Node(id, style) => ends_in_null_side_c(arena, id, false, style),
        _ => false,
    };
    let mut index = 0;
    while let Some(&child_id) = children.get(index) {
        let child = *arena.node(child_id);
        if let CompactNode::StyleSwitch(value) = child {
            current_style = MathStyle::branch_from_switch(value);
            index += 1;
            continue;
        }
        let start = out.len();
        // As in `write_styled_children`.
        let leaf = |id: &NodeId| match *arena.node(*id) {
            CompactNode::Text(_, sid) => Some((true, arena.str_val(sid))),
            CompactNode::Identifier(sid) | CompactNode::Number(sid) => {
                let name = arena.str_val(sid);
                Some((quotes_name(name), name))
            },
            CompactNode::Symbol(_, sid) if !is_literal_symbol(arena.str_val(sid)) => {
                Some((false, arena.str_val(sid)))
            },
            _ => None,
        };
        // A name of letters and digits starts no run of text.
        let plain = match child {
            CompactNode::Identifier(sid)
            | CompactNode::Number(sid)
            | CompactNode::Symbol(_, sid) => arena
                .str_val(sid)
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric()),
            CompactNode::Text(..) => false,
            _ => true,
        };
        let run = if plain {
            StyledTextRun {
                len: 1,
                quoted: false,
                takes_prime: true,
            }
        } else {
            styled_text_run(&children[index..], leaf)
        };
        if run.len > 1 || run.quoted {
            let texts = children[index..index + run.len]
                .iter()
                .filter_map(|id| leaf(id).map(|(_, text)| (text_style, text)));
            let written = write_styled_run(out, texts, run.quoted);
            separate_after_script(
                out,
                start,
                previous_operator,
                || takes_prime(last),
                || styled_null(last),
            );
            previous_operator = false;
            if written {
                last = StyledLast::Run(run.quoted || run.takes_prime);
            }
            index += run.len;
            continue;
        }
        let mut terminates = needs_operator_terminator_c(arena, child_id, current_style);
        match child {
            CompactNode::Identifier(sid) | CompactNode::Number(sid) | CompactNode::Text(_, sid) => {
                for ch in arena.str_val(sid).chars() {
                    let styled = crate::unicode::fonts::styled_char(ch, text_style).unwrap_or(ch);
                    out.push(styled);
                }
            },
            CompactNode::Row(span) => {
                write_styled_children_c(out, arena, arena.children(span), text_style, current_style)
            },
            CompactNode::Styled(nested_style, span) => write_styled_children_c(
                out,
                arena,
                arena.children(span),
                nested_style,
                current_style,
            ),
            _ => write_node_c(out, arena, child_id, current_style),
        }
        if grouped_point_c(arena, child_id, &children[index + 1..]) {
            group_point(out);
        }
        // A script on nothing followed by more would lead it (`〖〗^2"t"`
        // is a prescript of `t`), as in a list (see `grouped_scripts`).
        if out[start..].starts_with("〖〗")
            && out[start + "〖〗".len()..].starts_with(['^', '_'])
            && children[index + 1..].iter().any(|&id| {
                !matches!(
                    *arena.node(id),
                    CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_)
                )
            })
            && group_styled_script(out, arena, start, &children[index + 1..])
        {
            terminates = false;
        }
        separate_after_script(
            out,
            start,
            previous_operator,
            || takes_prime(last),
            || styled_null(last),
        );
        previous_operator = terminates;
        if out.len() > start {
            last = StyledLast::Node(child_id, current_style);
        }
        index += 1;
    }
}

fn write_node_c(out: &mut dyn UnicodeSink, arena: &AstArena, id: NodeId, style: MathStyle) {
    if out.stopped() {
        return;
    }
    match *arena.node(id) {
        CompactNode::Number(sid) => push_word(out, arena.str_val(sid)),
        CompactNode::Identifier(sid) => write_identifier(out, arena.str_val(sid)),
        CompactNode::Operator { name, .. } => write_verbatim(out, arena.str_val(name)),
        // A literal solidus is quoted: `/` alone is the fraction operator
        // (UTN #28 sections 2.1 and 3.2).
        CompactNode::Symbol(_, sid) if is_literal_symbol(arena.str_val(sid)) => {
            write_literal(out, arena.str_val(sid))
        },
        CompactNode::Symbol(_, sid) if quotes_name(arena.str_val(sid)) => {
            write_quoted_text(out, arena.str_val(sid));
        },
        CompactNode::Symbol(kind, sid) if fixed_middle(kind, arena.str_val(sid)).is_some() => {
            write_lone_middle(out, arena.str_val(sid));
        },
        CompactNode::Symbol(kind, sid) if is_ordinary_glyph_run(kind, arena.str_val(sid)) => {
            write_glyph_run_group(out, arena.str_val(sid));
        },
        CompactNode::Symbol(_, sid) => out.push_str(arena.str_val(sid)),
        CompactNode::Text(_, sid) => write_quoted_text(out, arena.str_val(sid)),
        CompactNode::Space(r) => {
            let basis = arena.space_basis(id);
            write_unicode_space(out, crate::ast::style::local_space_width(r, basis, style));
        },

        CompactNode::Row(span) => write_nodes_c_with_style(out, arena, span, style),
        // Plain text, then each possible argument in parentheses.
        CompactNode::UndefinedCommand { name, arguments } => {
            write_undefined_command_name(out, arena.str_val(name));
            for &group in arena.children(arguments) {
                parenthesized(out, |out| write_node_c(out, arena, group, style));
            }
        },
        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            write_node_c(out, arena, content, style)
        },

        CompactNode::Fenced {
            open,
            close,
            content,
        } => {
            if arena.str_val(open) == "{"
                && arena.str_val(close).is_empty()
                && let Some(array) = cases_array_c(arena, content)
            {
                // See the heap writer above.  Keep this path in lockstep with
                // it because ConvertResult normally writes the compact tree.
                write_compact_table(out, arena, array, 'Ⓒ');
                return;
            }
            let (open, close) = (arena.str_val(open), arena.str_val(close));
            let explicit = !is_bracket_pair(open, close);
            let fence = out.len();
            write_fence_side(out, explicit.then_some('├'), open);
            let start = out.len();
            // A `\middle` delimiter starts a new segment, with the fence's
            // style.
            let children = arena.children(content);
            let segments = children
                .split_inclusive(|&child| matches!(*arena.node(child), CompactNode::Middle(_)));
            for segment in segments {
                let (nodes, middle) = match segment.split_last() {
                    Some((&last, nodes)) if matches!(*arena.node(last), CompactNode::Middle(_)) => {
                        (nodes, Some(last))
                    },
                    _ => (segment, None),
                };
                write_nodes_c_tracking(out, arena, nodes, style, None);
                if let Some(CompactNode::Middle(sid)) = middle.map(|id| *arena.node(id)) {
                    write_middle(out, arena.str_val(sid));
                }
            }
            if let Some(&first) = children.first()
                && operand_edge_c(arena, first) == OperandEdge::Fraction
            {
                separate_bar_content(out, start);
            }
            write_fence_side(out, explicit.then_some('┤'), close);
            if !explicit || writes_explicit_side(open) && writes_explicit_side(close) {
                out.closed(fence, OperandKind::Parentheses);
            }
        },

        CompactNode::Subscript { base, sub } => {
            write_script_base_c(out, arena, base, style);
            out.push(if has_forced_operator_limits_c(arena, base, style) {
                '┬'
            } else {
                '_'
            });
            write_script_arg_c(out, arena, sub, style.sub());
        },

        CompactNode::Superscript { base, sup } => {
            write_script_base_c(out, arena, base, style);
            if !has_forced_operator_limits_c(arena, base, style)
                && let Some((primes, rest)) = prime_superscript_c(arena, base, sup)
            {
                // UTN #28 section 3.10: `x′`, `x′′`, `x′^c` (LaTeX `x'^c`).
                for &prime in &primes {
                    write_node_c(out, arena, prime, style.sup());
                }
                if let Some(rest) = rest {
                    out.push('^');
                    write_script_arg_c(out, arena, rest, style.sup());
                }
                return;
            }
            out.push(if has_forced_operator_limits_c(arena, base, style) {
                '┴'
            } else {
                '^'
            });
            write_script_arg_c(out, arena, sup, style.sup());
        },

        CompactNode::SubSup { base, sub, sup } => {
            // `x′_1^(n-1)`: primes inside the superscript would merge into
            // its row.
            if !has_forced_operator_limits_c(arena, base, style)
                && let Some((primes, Some(rest))) = prime_superscript_c(arena, base, sup)
                && !matches!(
                    *arena.node(select_mathchoice_c(arena, rest, style)),
                    CompactNode::Identifier(_) | CompactNode::Number(_) | CompactNode::Symbol(..)
                )
            {
                write_script_base_c(out, arena, base, style);
                for &prime in &primes {
                    write_node_c(out, arena, prime, style.sup());
                }
                out.push('_');
                write_script_arg_c(out, arena, sub, style.sub());
                out.push('^');
                write_script_arg_c(out, arena, rest, style.sup());
                return;
            }
            write_script_base_c(out, arena, base, style);
            out.push(if has_forced_operator_limits_c(arena, base, style) {
                '┬'
            } else {
                '_'
            });
            write_script_arg_c(out, arena, sub, style.sub());
            out.push(if has_forced_operator_limits_c(arena, base, style) {
                '┴'
            } else {
                '^'
            });
            write_script_arg_c(out, arena, sup, style.sup());
        },

        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            // UTN #28 section 3.3: `(_sub^sup)base`.
            out.push('(');
            if pre_sub.is_some() {
                out.push('_');
                write_script_arg_c(out, arena, pre_sub, style.sub());
            }
            if pre_sup.is_some() {
                out.push('^');
                write_script_arg_c(out, arena, pre_sup, style.sup());
            }
            out.push(')');
            // The reader takes one operand as the base: group a word, a row
            // or a fraction (`(_1)〖xy〗`), and `(_1)` with nothing after it
            // is not a prescript.
            let grouped = match *arena.node(select_mathchoice_c(arena, base, style)) {
                CompactNode::Identifier(sid) => arena.str_val(sid).chars().nth(1).is_some(),
                CompactNode::Row(span) => !arena.children(span).is_empty(),
                // `(_1)a/b` is a fraction with a prescripted numerator.
                CompactNode::Fraction { .. } => true,
                _ => false,
            };
            let start = out.len();
            if grouped {
                out.push('〖');
            }
            // Its n-aryand must end with the base (`(^′)∑ 〖log〗 x`).
            let selected = select_mathchoice_c(arena, base, style);
            if matches!(*arena.node(selected), CompactNode::Nary { .. }) {
                write_nary_c(out, arena, selected, style, true);
            } else {
                write_node_c(out, arena, base, style);
            }
            if grouped {
                out.push('〗');
            } else {
                group_null_operand(out, start, false);
            }
        },

        // UTN #28 section 3.8: a brace is a prefix operator (`⏞(a+b)`).
        CompactNode::Overscript {
            base,
            over: mark,
            movable_limits: false,
        } if is_brace_mark(arena, mark, true) => {
            write_brace_c(out, arena, mark, base, style);
        },
        CompactNode::Underscript {
            base,
            under: mark,
            movable_limits: false,
        } if is_brace_mark(arena, mark, false) => {
            write_brace_c(out, arena, mark, base, style);
        },
        CompactNode::Overscript {
            base,
            over,
            movable_limits,
        } => {
            write_bound_base_c(out, arena, base, style);
            write_bound(
                out,
                AccentPosition::Above,
                movable_limits,
                is_overunder_line(arena, over),
                |out| write_script_arg_c(out, arena, over, style.sup()),
            );
        },
        CompactNode::Underscript {
            base,
            under,
            movable_limits,
        } => {
            write_bound_base_c(out, arena, base, style);
            write_bound(
                out,
                AccentPosition::Below,
                movable_limits,
                is_overunder_line(arena, under),
                |out| write_script_arg_c(out, arena, under, style.sub()),
            );
        },
        CompactNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => {
            write_bound_base_c(out, arena, base, style);
            write_bound(
                out,
                AccentPosition::Below,
                movable_limits,
                is_overunder_line(arena, under),
                |out| write_script_arg_c(out, arena, under, style.sub()),
            );
            write_bound(
                out,
                AccentPosition::Above,
                movable_limits,
                is_overunder_line(arena, over),
                |out| write_script_arg_c(out, arena, over, style.sup()),
            );
        },

        CompactNode::Fraction {
            num,
            den,
            kind,
            thickness,
        } => {
            let style = kind.forced_style().unwrap_or(style);
            let kind = crate::ast::length::without_thickness(kind, thickness).0;
            write_fraction_arg_c(out, arena, num, style.fracnum());
            out.push(fraction_operator(kind));
            let start = out.len();
            write_fraction_arg_c(out, arena, den, style.fracden());
            group_negatable(out, start);
        },

        CompactNode::Sqrt(inner) => {
            let root = out.len();
            out.push('\u{221A}');
            write_paren_if_complex_c(out, arena, inner, style.cramped());
            close_radical(out, root);
        },

        CompactNode::Root { index, radicand } => {
            let root = out.len();
            let idx_node = *arena.node(index);
            match idx_node {
                CompactNode::Number(sid) if arena.str_val(sid) == "3" => {
                    out.push('\u{221B}');
                    write_paren_if_complex_c(out, arena, radicand, style.cramped());
                },
                CompactNode::Number(sid) if arena.str_val(sid) == "4" => {
                    out.push('\u{221C}');
                    write_paren_if_complex_c(out, arena, radicand, style.cramped());
                },
                _ => {
                    out.push('\u{221A}');
                    out.push('(');
                    let start = out.len();
                    write_node_c(out, arena, index, style.sup().sup());
                    group_null_operand(out, start, false);
                    out.closed(start, OperandKind::Part);
                    out.push('&');
                    let start = out.len();
                    write_node_c(out, arena, radicand, style.cramped());
                    group_null_operand(out, start, false);
                    out.closed(start, OperandKind::Part);
                    out.push(')');
                },
            }
            close_radical(out, root);
        },

        CompactNode::Nary { .. } => write_nary_c(out, arena, id, style, false),

        CompactNode::Accent {
            base,
            accent,
            position,
            ..
        } => {
            let start = out.len();
            write_accent_base_c(out, arena, base, style);
            if out.len() == start {
                out.push_str("〖〗");
            }
            if !is_unicode_combining_accent(accent) {
                out.push(match position {
                    AccentPosition::Above => '┴',
                    AccentPosition::Below => '┬',
                });
            }
            out.push(accent);
        },

        CompactNode::Array { .. } => {
            let marker = if arena.is_equation_array(id) || is_equation_array_c(arena, id) {
                '\u{2588}'
            } else {
                '\u{25A0}'
            };
            write_compact_table(out, arena, id, marker);
        },

        CompactNode::Phantom(inner, kind) => {
            out.push(phantom_sign(kind));
            write_paren_if_complex_c(out, arena, inner, style);
        },

        CompactNode::Boxed {
            content,
            bg_color,
            border_color,
            shape,
            ..
        } if crate::css_colors::paint::omit_transparent_box(
            arena.str_val(bg_color),
            arena.str_val(border_color),
            shape,
        ) =>
        {
            write_node_c(out, arena, content, style);
        },
        CompactNode::Boxed { content: inner, .. } => {
            out.push('\u{25AD}');
            write_paren_if_complex_c(out, arena, inner, style);
        },
        CompactNode::Actuarial { content: inner, .. } => {
            let start = out.len();
            out.push('\u{25AD}');
            out.push('(');
            out.push_str("6&");
            write_node_c(out, arena, inner, style);
            out.close_list(')', start, OperandKind::Box);
        },

        CompactNode::Cancel { stroke, content } => {
            let start = out.len();
            write_masked_open(out, cancel_mask(stroke));
            write_node_c(out, arena, content, style);
            out.close_list(')', start, OperandKind::Box);
        },

        CompactNode::Scaled { content, .. } => match fixed_delimiter_c(arena, id) {
            Some(delimiter) => delimiter.write(out, true),
            None => write_node_c(out, arena, content, style),
        },
        CompactNode::RaiseBox { content, .. } => {
            write_node_c(out, arena, content, style);
        },

        CompactNode::Styled(text_style, span) => {
            write_styled_children_c(out, arena, arena.children(span), text_style, style);
        },

        // UTN #28 section 3.25: `✎(color&content)`. A color the syntax
        // cannot hold is dropped (see `unicode_math_loss`).
        CompactNode::Color { color, content } if is_unicode_math_color(arena.str_val(color)) => {
            let start = out.len();
            write_color_open(out, arena.str_val(color));
            write_node_c(out, arena, content, style);
            out.close_list(')', start, OperandKind::Box);
        },
        CompactNode::Color { content, .. } => {
            write_node_c(out, arena, content, style);
        },

        CompactNode::MathChoice { .. } => {
            write_node_c(out, arena, select_mathchoice_c(arena, id, style), style);
        },

        // A group, and an inner atom, are written in an explicit invisible
        // group, which reads back as TeX's group: without its brackets the
        // content would merge into what is around it (`〖+〗`).
        CompactNode::MathAtom { atom_type, content }
            if bracketed_atom_c(arena, atom_type, content) =>
        {
            invisible_group(out, |out| write_node_c(out, arena, content, style));
        },
        // A grouped space is read back as an ordinary atom around it.
        CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } if matches!(*arena.node(content), CompactNode::Space(_)) => {
            invisible_group(out, |out| write_node_c(out, arena, content, style));
        },
        CompactNode::MathAtom { atom_type, content } => {
            let start = out.len();
            write_node_c(out, arena, content, style);
            // An empty ordinary atom keeps what is around it apart.
            if atom_type == MathAtomType::Ord && out.len() == start {
                out.push(ZERO_WIDTH_SPACE);
            }
        },
        CompactNode::StructuredOperator { content, .. } => {
            write_structured_operator_c(out, arena, content, style);
        },
        CompactNode::Reflect { content, .. } => write_node_c(out, arena, content, style),

        CompactNode::Middle(sid) => write_middle(out, arena.str_val(sid)),
        CompactNode::ColAlign(_)
        | CompactNode::Rule { .. }
        | CompactNode::StyleSwitch(_)
        | CompactNode::SizeScale(_)
        | CompactNode::Newline => {},
    }
}

#[cold]
#[inline(never)]
fn write_structured_operator_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    content: NodeId,
    style: MathStyle,
) {
    let grouped = structured_content_needs_group_c(arena, content);
    if grouped {
        out.push('〖');
    }
    write_structured_content_c(out, arena, content, style);
    if grouped {
        out.push('〗');
    }
}

fn structured_content_needs_group_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Row(span) | CompactNode::Styled(_, span) => arena.children(span).len() > 1,
        CompactNode::Color { content, .. }
        | CompactNode::MathAtom { content, .. }
        | CompactNode::StructuredOperator { content, .. } => {
            structured_content_needs_group_c(arena, content)
        },
        CompactNode::Accent { accent, .. } => !is_unicode_combining_accent(accent),
        CompactNode::Overscript { over, .. } => !is_overunder_line(arena, over),
        CompactNode::Underscript { under, .. } => !is_overunder_line(arena, under),
        CompactNode::UnderOver { .. } => true,
        CompactNode::Fraction { .. }
        | CompactNode::Subscript { .. }
        | CompactNode::Superscript { .. }
        | CompactNode::SubSup { .. } => false,
        _ => false,
    }
}

fn write_structured_nodes_c_with_style(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    span: crate::ast::compact::NodeSpan,
    style: MathStyle,
) {
    let mut current_style = style;
    let mut wrote_node = false;
    let mut previous_operator = false;
    let mut takes_prime = false;
    // The node written last, asked lazily whether it takes a prime and
    // whether it ends in a null fence side.
    let mut last = None;
    let mut edge = OperandEdge::Break;
    let mut identifier_run = String::new();
    let children = arena.children(span);
    for (index, &id) in children.iter().enumerate() {
        if let CompactNode::StyleSwitch(value) = *arena.node(id) {
            if !identifier_run.is_empty() {
                write_structured_identifier_run(out, &identifier_run);
                identifier_run.clear();
                wrote_node = true;
                previous_operator = false;
                takes_prime = true;
                last = None;
                edge = OperandEdge::Operand;
            }
            current_style = MathStyle::branch_from_switch(value);
            continue;
        }
        if let CompactNode::Identifier(sid) = *arena.node(id) {
            identifier_run.push_str(arena.str_val(sid));
            continue;
        }
        if !identifier_run.is_empty() {
            write_structured_identifier_run(out, &identifier_run);
            identifier_run.clear();
            wrote_node = true;
            previous_operator = false;
            takes_prime = true;
            last = None;
            edge = OperandEdge::Operand;
        }
        if wrote_node
            && !matches!(*arena.node(id), CompactNode::Text(_, _))
            && !after_opening(out)
            && needs_space_before_c_with_style(arena, id, current_style)
        {
            out.push(' ');
        }
        let start = out.len();
        write_structured_content_c(out, arena, id, current_style);
        if grouped_point_c(arena, id, &children[index + 1..]) {
            group_point(out);
        }
        let current = operand_edge_c(arena, select_mathchoice_c(arena, id, current_style));
        separate_following_operand(
            out,
            start,
            || previous_operator,
            || takes_prime && last.is_none_or(|(id, _)| takes_prime_after_c(arena, id)),
            || last.is_some_and(|(id, style)| ends_in_null_side_c(arena, id, false, style)),
            || {
                (
                    last.is_some_and(|(id, _)| ends_in_ordinary_point_c(arena, id)),
                    is_ordinary_point_c(arena, id),
                )
            },
            edge,
            current,
        );
        previous_operator = needs_operator_terminator_c(arena, id, current_style);
        takes_prime = true;
        last = Some((id, current_style));
        edge = current;
        wrote_node = true;
    }
    if !identifier_run.is_empty() {
        write_structured_identifier_run(out, &identifier_run);
    }
}

fn write_accent_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    base: NodeId,
    accent: char,
    position: AccentPosition,
    style: MathStyle,
) {
    if !is_unicode_combining_accent(accent) {
        write_structured_decorated_base_c(out, arena, base, style);
        out.push(match position {
            AccentPosition::Above => '┴',
            AccentPosition::Below => '┬',
        });
        out.push(accent);
    } else {
        write_structured_decorated_base_c(out, arena, base, style);
        out.push(accent);
    }
}

fn structured_decorated_base_needs_group_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Row(span) | CompactNode::Styled(_, span) => arena.children(span).len() > 1,
        CompactNode::Fraction { .. }
        | CompactNode::Subscript { .. }
        | CompactNode::Superscript { .. }
        | CompactNode::SubSup { .. }
        | CompactNode::Underscript { .. }
        | CompactNode::Overscript { .. }
        | CompactNode::UnderOver { .. }
        | CompactNode::Accent { .. }
        | CompactNode::StructuredOperator { .. } => true,
        CompactNode::MathAtom { atom_type, content }
            if bracketed_atom_c(arena, atom_type, content) =>
        {
            false
        },
        // Parentheses before an accent or a bound would group its content
        // (UTN #28 section 3.10).
        CompactNode::Fenced { open, close, .. } => {
            arena.str_val(open) == "(" && arena.str_val(close) == ")"
        },
        CompactNode::Color { color, .. } if is_unicode_math_color(arena.str_val(color)) => false,
        CompactNode::Color { content, .. } | CompactNode::MathAtom { content, .. } => {
            structured_decorated_base_needs_group_c(arena, content)
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => [display, text, script, script_script]
            .into_iter()
            .any(|branch| structured_decorated_base_needs_group_c(arena, branch)),
        _ => false,
    }
}

fn write_structured_decorated_base_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
) {
    if structured_decorated_base_needs_group_c(arena, id) {
        invisible_group(out, |out| write_structured_content_c(out, arena, id, style));
    } else {
        write_structured_content_c(out, arena, id, style);
    }
}

fn write_structured_content_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
) {
    match *arena.node(id) {
        CompactNode::Identifier(value) => {
            write_structured_identifier_run(out, arena.str_val(value))
        },
        CompactNode::Row(span) => write_structured_nodes_c_with_style(out, arena, span, style),
        // UTN #28 section 3.8: a brace is a prefix operator (`⏞("rate")`).
        CompactNode::Overscript {
            base,
            over: mark,
            movable_limits: false,
        }
        | CompactNode::Underscript {
            base,
            under: mark,
            movable_limits: false,
        } if is_brace_mark(
            arena,
            mark,
            matches!(*arena.node(id), CompactNode::Overscript { .. }),
        ) =>
        {
            if let CompactNode::Symbol(_, sid) = *arena.node(mark) {
                out.push_str(arena.str_val(sid));
            }
            parenthesized(out, |out| {
                write_structured_content_c(out, arena, base, style)
            });
        },
        CompactNode::Overscript {
            base,
            over,
            movable_limits,
        } => {
            if is_overunder_line(arena, over) || ends_in_bound_c(arena, base) {
                write_structured_decorated_base_c(out, arena, base, style);
            } else {
                write_structured_content_c(out, arena, base, style);
            }
            write_bound(
                out,
                AccentPosition::Above,
                movable_limits,
                is_overunder_line(arena, over),
                |out| write_structured_bound_c(out, arena, over, style.sup()),
            );
        },
        CompactNode::Underscript {
            base,
            under,
            movable_limits,
        } => {
            if is_overunder_line(arena, under) || ends_in_bound_c(arena, base) {
                write_structured_decorated_base_c(out, arena, base, style);
            } else {
                write_structured_content_c(out, arena, base, style);
            }
            write_bound(
                out,
                AccentPosition::Below,
                movable_limits,
                is_overunder_line(arena, under),
                |out| write_structured_bound_c(out, arena, under, style.sub()),
            );
        },
        CompactNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => {
            if ends_in_bound_c(arena, base) {
                write_structured_decorated_base_c(out, arena, base, style);
            } else {
                write_structured_content_c(out, arena, base, style);
            }
            write_bound(
                out,
                AccentPosition::Below,
                movable_limits,
                is_overunder_line(arena, under),
                |out| write_structured_bound_c(out, arena, under, style.sub()),
            );
            write_bound(
                out,
                AccentPosition::Above,
                movable_limits,
                is_overunder_line(arena, over),
                |out| write_structured_bound_c(out, arena, over, style.sup()),
            );
        },
        CompactNode::Accent {
            base,
            accent,
            position,
            ..
        } => write_accent_c(out, arena, base, accent, position, style),
        CompactNode::Styled(text_style, span) => {
            let mut current_style = style;
            for &child in arena.children(span) {
                if let CompactNode::StyleSwitch(value) = *arena.node(child) {
                    current_style = MathStyle::branch_from_switch(value);
                    continue;
                }
                match *arena.node(child) {
                    CompactNode::Identifier(sid)
                    | CompactNode::Number(sid)
                    | CompactNode::Text(_, sid) => {
                        for ch in arena.str_val(sid).chars() {
                            out.push(
                                crate::unicode::fonts::styled_char(ch, text_style).unwrap_or(ch),
                            );
                        }
                    },
                    _ => write_structured_content_c(out, arena, child, current_style),
                }
            }
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => write_structured_content_c(
            out,
            arena,
            style.choose(display, text, script, script_script),
            style,
        ),
        CompactNode::MathAtom { atom_type, content }
            if bracketed_atom_c(arena, atom_type, content) =>
        {
            out.push('〖');
            // The group already keeps a word one operand: no quotes.
            if let CompactNode::Identifier(word) = *arena.node(content) {
                out.push_str(arena.str_val(word));
            } else {
                write_structured_content_c(out, arena, content, style);
            }
            out.push('〗');
        },
        CompactNode::Color { content, .. }
        | CompactNode::MathAtom { content, .. }
        | CompactNode::StructuredOperator { content, .. } => {
            write_structured_content_c(out, arena, content, style);
        },
        _ => write_node_c(out, arena, id, style),
    }
}

fn write_base_c(out: &mut dyn UnicodeSink, arena: &AstArena, id: NodeId, style: MathStyle) {
    if let CompactNode::MathAtom {
        atom_type: MathAtomType::Op,
        content,
    } = *arena.node(id)
        && operator_body_needs_group_c(arena, content, style)
    {
        invisible_group(out, |out| write_node_c(out, arena, id, style));
        return;
    }
    match *arena.node(select_mathchoice_c(arena, id, style)) {
        CompactNode::Operator { name, limits } if needs_side_group(arena.str_val(name), limits) => {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        // Compact counterpart of the heap path above (`x̅^2`).
        CompactNode::Overscript { over: line, .. }
        | CompactNode::Underscript { under: line, .. }
            if is_overunder_line(arena, line) =>
        {
            write_node_c(out, arena, id, style);
        },
        CompactNode::Subscript { .. }
        | CompactNode::Superscript { .. }
        | CompactNode::SubSup { .. }
        | CompactNode::Underscript { .. }
        | CompactNode::Overscript { .. }
        | CompactNode::UnderOver { .. } => {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        // The reader takes no other fence than brackets as one (`〖|x|〗^2`).
        CompactNode::Fenced { open, close, .. }
            if !is_bracket_pair(arena.str_val(open), arena.str_val(close)) =>
        {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        // A script after a prescripted base would be the base's own.
        CompactNode::PreScripts { .. } => {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        // A compound base is an invisible group: `()` would read back as
        // visible parentheses (`〖a+b〗^2` is LaTeX `{a+b}^2`, `x〖〗_1` is
        // `x{}_1`).
        CompactNode::Row(_) | CompactNode::Fraction { .. } => {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        // A styled run of more than one character (`𝐀𝐁`) would give the
        // script its last character only.
        CompactNode::Styled(_, span) if !is_one_character_c(arena, arena.children(span)) => {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        // The script would join the n-aryand.
        CompactNode::Nary { body, .. } if !matches!(*arena.node(body), CompactNode::Row(span) if span.is_empty()) =>
        {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        _ => write_node_c(out, arena, id, style),
    }
}

/// Whether `nodes` is one letter, digit or symbol of one character.
fn is_one_character(nodes: &[MathNode]) -> bool {
    matches!(nodes, [MathNode::Identifier(text) | MathNode::Number(text) | MathNode::Symbol(_, text)]
        if text.chars().nth(1).is_none())
}

/// Compact counterpart of [`is_one_character`].
fn is_one_character_c(arena: &AstArena, nodes: &[NodeId]) -> bool {
    matches!(nodes, [only] if matches!(*arena.node(*only),
        CompactNode::Identifier(text) | CompactNode::Number(text) | CompactNode::Symbol(_, text)
            if arena.str_val(text).chars().nth(1).is_none()))
}

/// Compact counterpart of [`write_script_base`].
fn write_script_base_c(out: &mut dyn UnicodeSink, arena: &AstArena, id: NodeId, style: MathStyle) {
    // A letter or a number is an operand as it is.
    if let CompactNode::Identifier(sid) | CompactNode::Number(sid) = *arena.node(id)
        && arena.str_val(sid).len() == 1
    {
        out.push_str(arena.str_val(sid));
        return;
    }
    match *arena.node(select_mathchoice_c(arena, id, style)) {
        CompactNode::Identifier(sid) if arena.str_val(sid).chars().nth(1).is_some() => {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        CompactNode::Symbol(_, sid) if arena.str_val(sid).chars().nth(1).is_some() => {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        // A space takes no script of its own (`〖\u{2009}〗′`).
        CompactNode::Space(_) => {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        // TeX's empty atom (`{{}}^f`): U+200B or `〖〗` before a script is
        // the script's empty base, which leads what follows.
        CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } if matches!(*arena.node(content), CompactNode::Row(span) if span.is_empty()) => {
            out.push_str("〖〖〗〗");
        },
        _ => write_base_c(out, arena, id, style),
    }
}

/// A superscript UTN #28 writes as primes after its base: a run of primes
/// (LaTeX `x''`), optionally followed by one more superscript atom (LaTeX
/// `x'^2`, which the reader merges back into the same superscript).
fn prime_superscript_c(
    arena: &AstArena,
    base: NodeId,
    sup: NodeId,
) -> Option<(SmallVec<[NodeId; 4]>, Option<NodeId>)> {
    let is_prime = |id: NodeId| {
        matches!(*arena.node(id), CompactNode::Symbol(SymbolKind::Ordinary, sid)
            if is_prime_glyph(arena.str_val(sid)))
    };
    // A group base is written in its group (`{-}′` as `〖−〗′`).
    let base = select_mathchoice_c(arena, base, MathStyle::Text);
    // Primes right after an n-ary operator are its limit.
    if matches!(*arena.node(base), CompactNode::Nary { .. }) {
        return None;
    }
    // The reader gives such a base the primes after it (not `′′` or `+′`).
    if matches!(*arena.node(base), CompactNode::Symbol(_, sid)
        if !symbol_takes_prime(arena.str_val(sid)))
    {
        return None;
    }
    if is_prime(sup) {
        return Some((SmallVec::from_slice(&[sup]), None));
    }
    let CompactNode::Row(span) = *arena.node(sup) else {
        return None;
    };
    let children = arena.children(span);
    let primes = children.iter().take_while(|&&id| is_prime(id)).count();
    match &children[primes..] {
        _ if primes == 0 => None,
        [] => Some((SmallVec::from_slice(children), None)),
        // See `prime_superscript`.
        [rest]
            if matches!(*arena.node(*rest), CompactNode::Nary { body, .. }
            if matches!(*arena.node(body), CompactNode::Space(_))) =>
        {
            None
        },
        [rest] => Some((SmallVec::from_slice(&children[..primes]), Some(*rest))),
        _ => None,
    }
}

/// Compact counterpart of [`write_script_arg`].
fn write_script_arg_c(out: &mut dyn UnicodeSink, arena: &AstArena, id: NodeId, style: MathStyle) {
    // A letter or a number is an operand as it is.
    if let CompactNode::Identifier(sid) | CompactNode::Number(sid) = *arena.node(id)
        && arena.str_val(sid).len() == 1
    {
        out.push_str(arena.str_val(sid));
        return;
    }
    let start = out.len();
    write_script_arg_unguarded_c(out, arena, id, style);
    group_stacked_script(out, start);
    let fenced = matches!(
        *arena.node(select_mathchoice_c(arena, id, style)),
        CompactNode::Fenced { .. }
    );
    group_null_operand(out, start, !fenced);
}

fn write_script_arg_unguarded_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
) {
    match *arena.node(select_mathchoice_c(arena, id, style)) {
        // The reader skips a space after `^`; in parentheses it is content.
        CompactNode::Space(_) => {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        CompactNode::Identifier(sid) => write_script_word(out, arena.str_val(sid)),
        CompactNode::Row(span) if write_simple_script(out, script_items_c(arena, span)) => {},
        CompactNode::Row(span) if arena.children(span).len() > 1 => {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        // The reader takes no other fence than brackets as one operand, and
        // scripts after a prescripted operand as its own.
        CompactNode::Fenced { open, close, .. }
            if !is_bracket_pair(arena.str_val(open), arena.str_val(close)) =>
        {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        CompactNode::PreScripts { .. } => {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        // An accent on more than an atom or a group: the script would end
        // before it.
        CompactNode::Accent { base, .. }
            if !(matches!(*arena.node(select_mathchoice_c(arena, base, style)),
                CompactNode::Symbol(_, sid) if !needs_script_group(arena.str_val(sid)))
                || matches!(
                    *arena.node(select_mathchoice_c(arena, base, style)),
                    CompactNode::Identifier(_)
                        | CompactNode::Number(_)
                        | CompactNode::Operator { .. }
                        | CompactNode::MathAtom { .. }
                        | CompactNode::Accent { .. }
                )) =>
        {
            let start = out.len();
            write_node_c(out, arena, id, style);
            if !out[start..].starts_with('〖') {
                out.insert(start, '(');
                out.push(')');
            }
        },
        // A line on an atom is a combining mark (`x_max̅`), as an accent.
        CompactNode::Overscript {
            base, over: line, ..
        }
        | CompactNode::Underscript {
            base, under: line, ..
        } if is_overunder_line(arena, line)
            && matches!(
                *arena.node(select_mathchoice_c(arena, base, style)),
                CompactNode::Identifier(_)
                    | CompactNode::Number(_)
                    | CompactNode::Operator { .. }
                    | CompactNode::MathAtom { .. }
                    | CompactNode::Accent { .. }
            ) =>
        {
            let start = out.len();
            write_node_c(out, arena, id, style);
            group_spaced_script(out, start);
        },
        // A symbol of several characters, or a quoted solidus.
        CompactNode::Symbol(_, sid) if needs_script_group(arena.str_val(sid)) => {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        // The reader drops parentheses around a whole operand.
        CompactNode::Fenced { open, close, .. }
            if arena.str_val(open) == "(" && arena.str_val(close) == ")" =>
        {
            let start = out.len();
            write_node_c(out, arena, id, style);
            // It keeps empty ones.
            if &out[start..] != "()" {
                out.insert(start, '(');
                out.push(')');
            }
        },
        CompactNode::Sqrt(_)
        | CompactNode::Root { .. }
        | CompactNode::Fraction { .. }
        | CompactNode::Subscript { .. }
        | CompactNode::Superscript { .. }
        | CompactNode::SubSup { .. }
        | CompactNode::Underscript { .. }
        | CompactNode::Overscript { .. }
        | CompactNode::UnderOver { .. }
        | CompactNode::Phantom(..)
        | CompactNode::Boxed { .. }
        | CompactNode::Actuarial { .. }
        | CompactNode::Reflect { .. } => {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        _ => {
            let start = out.len();
            write_node_c(out, arena, id, style);
            group_spaced_script(out, start);
        },
    }
}

/// Compact counterpart of [`write_fraction_arg`].
fn write_fraction_arg_c(out: &mut dyn UnicodeSink, arena: &AstArena, id: NodeId, style: MathStyle) {
    // A letter or a number is an operand as it is.
    if let CompactNode::Identifier(sid) | CompactNode::Number(sid) = *arena.node(id)
        && arena.str_val(sid).len() == 1
    {
        out.push_str(arena.str_val(sid));
        return;
    }
    let id = select_mathchoice_c(arena, id, style);
    let start = out.len();
    match *arena.node(id) {
        CompactNode::Row(span) if arena.children(span).len() > 1 => {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        // A styled run with a symbol in it (`\mathrm{1,000}`) is a row too.
        CompactNode::Styled(_, span)
            if arena.children(span).len() > 1
                && arena.children(span).iter().any(|&child| {
                    !matches!(
                        *arena.node(child),
                        CompactNode::Identifier(_) | CompactNode::Number(_)
                    )
                }) =>
        {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        CompactNode::Fraction { .. } => {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        CompactNode::Fenced { open, close, .. }
            if arena.str_val(open) == "("
                || !is_bracket_pair(arena.str_val(open), arena.str_val(close)) =>
        {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        // Compact counterpart of the heap path above.
        _ if is_scripted_empty_nary_c(arena, id, style) => {
            invisible_group(out, |out| write_node_c(out, arena, id, style));
        },
        // An operator alone is not an operand (`(+)/2`), and an n-ary
        // operator would take the fraction as its n-aryand (`(∑ a)/b`).
        // A closing fence would take the run from its opening one.
        _ if matches!(*arena.node(id), CompactNode::Nary { .. })
            || operand_edge_c(arena, id) == OperandEdge::NaryOperator
            || operand_edge_c(arena, id) == OperandEdge::Break
            || ends_in_fence_c(arena, id) =>
        {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        _ => write_node_c(out, arena, id, style),
    }
    let word = out[start..].contains(' ') && matches!(*arena.node(id), CompactNode::Identifier(_));
    // A broken word is one operand (`(i nf)/2`), and so is a literal
    // symbol (`(\()/2`).
    if word || out[start..].starts_with('\\') {
        out.insert(start, '(');
        out.push(')');
    }
    group_null_operand(out, start, true);
}

/// Compact counterpart of [`write_paren_if_complex`].
fn write_paren_if_complex_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
) {
    let start = out.len();
    write_paren_if_complex_unguarded_c(out, arena, id, style);
    group_null_operand(out, start, true);
}

fn write_paren_if_complex_unguarded_c(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
) {
    match *arena.node(select_mathchoice_c(arena, id, style)) {
        // Already bracketed.
        CompactNode::MathAtom { atom_type, content }
            if bracketed_atom_c(arena, atom_type, content) =>
        {
            write_node_c(out, arena, id, style)
        },
        CompactNode::Row(span) if arena.children(span).len() > 1 => {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
        CompactNode::Identifier(sid) if arena.str_val(sid).chars().count() == 1 => {
            write_node_c(out, arena, id, style);
        },
        CompactNode::Number(sid) if arena.str_val(sid).chars().count() == 1 => {
            write_node_c(out, arena, id, style);
        },
        _ => {
            parenthesized(out, |out| write_node_c(out, arena, id, style));
        },
    }
}

#[inline]
fn select_mathchoice_c(arena: &AstArena, id: NodeId, style: MathStyle) -> NodeId {
    // Most nodes are themselves.
    match *arena.node(id) {
        CompactNode::Identifier(_)
        | CompactNode::Number(_)
        | CompactNode::Symbol(..)
        | CompactNode::Operator { .. }
        | CompactNode::Space(_)
        | CompactNode::Text(..)
        | CompactNode::Superscript { .. }
        | CompactNode::Subscript { .. }
        | CompactNode::SubSup { .. }
        | CompactNode::Fraction { .. } => id,
        _ => select_operand_c(arena, id, style),
    }
}

// Kept out of `select_mathchoice_c`, which most nodes leave at once.
#[inline(never)]
fn select_operand_c(arena: &AstArena, id: NodeId, style: MathStyle) -> NodeId {
    let mut id = id;
    loop {
        id = match *arena.node(id) {
            CompactNode::MathChoice {
                display,
                text,
                script,
                script_script,
            } => style.choose(display, text, script, script_script),
            // As in `select_mathchoice`.
            CompactNode::Row(span) if arena.children(span).len() == 1 => arena.children(span)[0],
            CompactNode::MathAtom { atom_type, content }
                if !bracketed_atom_c(arena, atom_type, content)
                    && !matches!(*arena.node(content), CompactNode::Row(span) if span.is_empty())
                    && !matches!(*arena.node(content), CompactNode::Space(_)) =>
            {
                content
            },
            // A color UnicodeMath spells and a cancellation write as `✎(…)`
            // and `▭(…)`.
            CompactNode::Color { color, content }
                if !is_unicode_math_color(arena.str_val(color)) =>
            {
                content
            },
            // A delimiter of a TeX size is written `├1(┤ `.
            CompactNode::Scaled { .. } if fixed_delimiter_c(arena, id).is_some() => return id,
            CompactNode::Scaled { content, .. }
            | CompactNode::RaiseBox { content, .. }
            | CompactNode::Reflect { content, .. } => content,
            _ => return id,
        };
    }
}

fn write_nodes_c_with_style(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    span: crate::ast::compact::NodeSpan,
    style: MathStyle,
) {
    write_nodes_c_tracking(out, arena, arena.children(span), style, None);
}

/// The argument of a function that is several nodes is one in `〖…〗`
/// (`sin⁡〖xy〗`, UTN #28): what is written from `start` on, after U+2061 and
/// perhaps a space, which the group takes the place of. Returns where the
/// argument starts now.
fn group_argument(out: &mut dyn UnicodeSink, start: usize) -> usize {
    if out.len() == start {
        return start;
    }
    let before = out[..start].trim_end().len();
    out.replace_range(before..start, "〖");
    out.push('〗');
    before
}

/// Compact counterpart of [`write_nodes_tracking`].
fn write_nodes_c_tracking(
    out: &mut dyn UnicodeSink,
    arena: &AstArena,
    children: &[NodeId],
    style: MathStyle,
    mut applied: Option<&mut SmallVec<[usize; 4]>>,
) {
    let mut current_style = style;
    let mut wrote_node = false;
    let mut previous = None;
    // Whether the node written last is a point of punctuation.
    let mut point = false;
    let mut takes_prime = false;
    // The node written last, asked lazily whether it takes a prime and
    // whether it ends in a null fence side.
    let mut last = None;
    let mut function = false;
    let mut edge = OperandEdge::Break;
    // Start of the letters of the identifiers written last.
    let mut word = None;
    let mut struck = false;
    // The paired brackets, found when the first node that may be one is
    // written: most lists have none.
    let mut paired: Option<Pairs> = None;
    // As in `write_nodes_tracking`: the pairs open, and the scripts on
    // nothing grouped.
    let mut within = 0_usize;
    let mut grouped_at: Option<SmallVec<[usize; 2]>> = None;
    // As in `write_nodes_tracking`: after an n-ary operator with an operator
    // n-aryand, and at null sides around primes.
    let mut after_operator_nary = false;
    // Within the operand after an n-ary operator whose n-aryand ends in a
    // function name (`∫ sin x`): the reader takes it into the n-aryand,
    // which ends at the space written before what follows.
    let mut function_naryand = false;
    for (index, &id) in children.iter().enumerate() {
        if let CompactNode::StyleSwitch(value) = *arena.node(id) {
            current_style = MathStyle::branch_from_switch(value);
            continue;
        }
        // LaTeX `\not` strikes the symbol after it: `≉`, or `≴`.
        if std::mem::take(&mut struck) {
            continue;
        }
        if let CompactNode::Symbol(_, sid) = *arena.node(id)
            && arena.str_val(sid) == "\u{0338}"
            && let Some(&next) = children.get(index + 1)
            && let CompactNode::Symbol(_, next) =
                *arena.node(select_mathchoice_c(arena, next, current_style))
            && let Some(negated) = negated_glyph(arena.str_val(next))
        {
            let end = out.len();
            track_word(out, &mut word, end, false);
            out.push_str(&negated);
            edge = symbol_edge(arena.str_val(next));
            previous = None;
            takes_prime = true;
            last = None;
            function = false;
            wrote_node = true;
            struck = true;
            after_operator_nary = false;
            continue;
        }
        // A letter after a letter: nothing comes between, and what both meet
        // stays the same.
        if let CompactNode::Identifier(sid) = *arena.node(id)
            && word.is_some()
            && out.as_bytes().last().is_some_and(u8::is_ascii_alphabetic)
            && let name = arena.str_val(sid)
            && !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphabetic())
        {
            out.push_str(name);
            after_operator_nary = false;
            continue;
        }
        let selected = select_mathchoice_c(arena, id, current_style);
        let node = *arena.node(selected);
        // A letter, number or symbol needs none of the checks of a compound.
        let atom = matches!(
            node,
            CompactNode::Identifier(_)
                | CompactNode::Number(_)
                | CompactNode::Symbol(..)
                | CompactNode::Space(_)
        );
        let identifier = if atom {
            matches!(node, CompactNode::Identifier(_))
        } else {
            is_word_c(arena, selected)
        };
        let mut before = out.len();
        if wrote_node
            && !atom
            && !after_opening(out)
            && needs_space_before_c_with_style(arena, selected, current_style)
        {
            out.push(' ');
        }
        let mut start = out.len();
        let next = || {
            children[index + 1..]
                .iter()
                .find(|&&next| match *arena.node(next) {
                    CompactNode::StyleSwitch(_) => false,
                    CompactNode::Row(span) => !span.is_empty(),
                    _ => true,
                })
        };
        let open = matches!(node, CompactNode::Nary { .. })
            && ends_in_function_c(arena, selected, current_style);
        let grouped =
            open && next().is_some_and(|&next| splits_naryand_c(arena, next, current_style));
        // As in `write_nodes_tracking`: the opening side of a pair, and a
        // separator glyph in one.
        let mut opened = false;
        let mut middle = false;
        let mut prime_grouped = false;
        let mut fenced_here = false;
        // A script on nothing whose base is written as a group of its own
        // (see [`group_script`]): it ends as the script does.
        let mut script_grouped = false;
        let mut grouped_script = None;
        let identifier_like = matches!(node, CompactNode::Identifier(_) | CompactNode::Number(_));
        let paired_here = !identifier_like
            && may_pair_c(arena, id)
            && paired
                .get_or_insert_with(|| fixed_pairs_c(arena, children))
                .binary_search(&index)
                .is_ok();
        // Within a list a word is broken once what follows it is written.
        if let CompactNode::Identifier(sid) | CompactNode::Number(sid) = node {
            push_word(out, arena.str_val(sid));
        } else if paired_here {
            match fixed_delimiter_c(arena, id) {
                Some(delimiter) => {
                    opened = delimiter.opens == Some(true);
                    delimiter.write(out, false);
                },
                None => write_scripted_close(out, |out| {
                    write_node_c(out, arena, selected, current_style);
                }),
            }
            if opened {
                within += 1;
            } else {
                within = within.saturating_sub(1);
            }
        } else if after_operator_nary && let Some(primes) = leading_primes_c(arena, selected) {
            prime_grouped = true;
            write_node_c(out, arena, selected, current_style);
            fenced_here = fence_primes(out, start, primes);
        } else if let CompactNode::Symbol(kind, sid) = node {
            let glyph = arena.str_val(sid);
            if writes_bare_symbol(kind, glyph)
                && (within == 0
                    || kind != SymbolKind::Ordinary
                    || (glyph.is_ascii() && pair_middle(kind, glyph).is_none()))
            {
                out.push_str(glyph);
            } else {
                middle = write_symbol_c(out, arena, selected, current_style, within > 0);
            }
        } else if may_group_script_c(arena, id)
            && let Some(base) = grouped_script_base(out, arena, children, index, &mut grouped_at)
        {
            write_node_c(out, arena, selected, current_style);
            script_grouped = group_script(out, start, base == GroupedBase::EmptyAtoms);
        } else if matches!(node, CompactNode::Row(span) if span.len() > 1)
            && ends_in_script_on_nothing_c(arena, selected)
            && leads_after_c(arena, &children[index + 1..])
            && !(function_naryand && starts_alphanumeric_after_c(arena, &children[index + 1..]))
        {
            // Written in line, its last script on nothing would lead what
            // follows (`〖_2 ^n〗∑`), as no script before it does here. In
            // the operand of an n-ary function the n-aryand ends at the
            // space set before a letter, digit or name (`∫ sin x〖〗^n y`),
            // which it does not lead.
            write_node_c(out, arena, selected, current_style);
            out.insert(start, '〖');
            out.push('〗');
        } else if identifier {
            write_word_c(out, arena, selected);
        } else if grouped {
            write_nary_c(out, arena, selected, current_style, true);
        } else {
            write_node_c(out, arena, selected, current_style);
        }
        if grouped_point_c(arena, selected, &children[index + 1..]) {
            group_point(out);
        }
        after_operator_nary = if after_operator_nary {
            stays_after_operator_nary_c(arena, selected, prime_grouped)
        } else {
            matches!(node, CompactNode::Nary { body, .. } if matches!(
                *arena.node(body),
                CompactNode::Symbol(SymbolKind::BinaryOp | SymbolKind::Relation, _)
            ))
        };
        if matches!(node, CompactNode::Row(span) if span.len() > 1)
            && index > 0
            && matches!(*arena.node(children[index - 1]), CompactNode::Symbol(_, sid)
                if arena.str_val(sid) == "\u{2061}")
        {
            start = group_argument(out, start);
            before = before.min(start);
        }
        let current = match node {
            CompactNode::Identifier(_) | CompactNode::Number(_) => OperandEdge::Operand,
            _ => operand_edge_c(arena, selected),
        };
        let current = if open && !grouped && current == OperandEdge::Naryand {
            OperandEdge::NaryandFunction
        } else {
            current
        };
        // Asked only where it matters: it follows the previous node down.
        let previous_operator = || {
            previous.is_some_and(|(node, style)| needs_operator_terminator_c(arena, node, style))
        };
        // A row written without a group starts as its first node does and
        // ends as its last (`x 〖x/x〗` is written `x x/x`).
        let (first, current) = match node {
            CompactNode::Row(span) if script_grouped => {
                grouped_script = grouped_row_script_c(arena, span);
                let edge = grouped_script.map_or(current, |script| operand_edge_c(arena, script));
                (edge, edge)
            },
            CompactNode::Row(span) if !out[start..].starts_with('〖') => {
                row_edges_c(arena, arena.children(span)).unwrap_or((current, current))
            },
            _ => (current, current),
        };
        separate_following_operand(
            out,
            start,
            previous_operator,
            || {
                takes_prime
                    && last.is_none_or(|(selected, _, _, _)| takes_prime_after_c(arena, selected))
            },
            || {
                last.is_some_and(|(_, id, written, style)| {
                    written == LastWritten::FencedPrimes
                        || ends_in_null_side_c(arena, id, written == LastWritten::Paired, style)
                })
            },
            || {
                (
                    last.is_some_and(|(previous, _, _, _)| {
                        ends_in_ordinary_point_c(arena, previous)
                    }),
                    is_ordinary_point_c(arena, selected),
                )
            },
            edge,
            first,
        );
        // A point of punctuation would read as a number's (`. 2` is not
        // `.2`); an ordinary one draws the same either way.
        if std::mem::replace(
            &mut point,
            // The point itself is checked in the output.
            matches!(node, CompactNode::Symbol(SymbolKind::Punctuation, _)),
        ) {
            separate_point(out, start);
        }
        if let Some(applied) = applied.as_deref_mut() {
            record_applied_space(applied, out, before, function);
        }
        // A node written as nothing separates nothing.
        if out.len() == before {
            continue;
        }
        track_word(out, &mut word, start, identifier);
        if matches!(node, CompactNode::PreScripts { .. })
            && let Some(letter) = prescripted_letter_c(arena, selected, current_style)
            && out.ends_with(letter)
        {
            word = Some(out.len() - letter.len());
        }
        previous = (!atom).then_some((selected, current_style));
        if let Some(script) = grouped_script {
            previous = Some((script, current_style));
        }
        takes_prime = !opened;
        let written = if fenced_here {
            LastWritten::FencedPrimes
        } else if paired_here || middle {
            LastWritten::Paired
        } else {
            LastWritten::Plain
        };
        last = Some((selected, id, written, current_style));
        function = applied.is_some() && !atom && is_function_head_c(arena, selected);
        function_naryand =
            (open && !grouped) || (function_naryand && !matches!(current, OperandEdge::Break));
        edge = current;
        wrote_node = true;
    }
    if let Some(from) = word {
        let end = out.len();
        break_function_names(out, from, end);
    }
}

#[cfg(test)]
thread_local! {
    /// Calls of [`row_edges`] and [`row_edges_c`] on this thread.
    static ROW_EDGES_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The calls a test allows before [`count_row_edges_call`] panics, so a
    /// return of exponential work fails at once instead of running for ages.
    static ROW_EDGES_BUDGET: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// Counts a call of [`row_edges`] or [`row_edges_c`] (in tests), panicking
/// past the test's budget.
#[inline]
fn count_row_edges_call() {
    #[cfg(test)]
    {
        let calls = ROW_EDGES_CALLS.with(|calls| {
            calls.set(calls.get() + 1);
            calls.get()
        });
        let budget = ROW_EDGES_BUDGET.with(std::cell::Cell::get);
        assert!(calls <= budget, "row_edges called over {budget} times");
    }
}

/// The edges a row of nodes written one after another starts and ends with,
/// or `None` when it writes nothing, or when a row it starts or ends with has
/// no edges.
///
/// A row whose first and last written node is the same row takes both edges
/// of that row from one question: asking twice made the work double with
/// each level of rows holding only a row (`\textstyle{\textstyle{…}}`).
/// Every other row is asked about once, so a call takes time linear in the
/// rows it reaches.
fn row_edges(children: &[MathNode]) -> Option<(OperandEdge, OperandEdge)> {
    count_row_edges_call();
    let written = |node: &MathNode| match node {
        MathNode::StyleSwitch(_) => false,
        MathNode::Row(children) => !children.is_empty(),
        _ => true,
    };
    let edge = |node: &MathNode, last: bool| match node {
        MathNode::Identifier(_) | MathNode::Number(_) => Some(OperandEdge::Operand),
        MathNode::Row(children) => {
            row_edges(children).map(|(first, end)| if last { end } else { first })
        },
        _ => Some(operand_edge(node)),
    };
    let first = children.iter().position(written)?;
    let last = children.iter().rposition(written)?;
    if first == last
        && let MathNode::Row(inner) = &children[first]
    {
        return row_edges(inner);
    }
    Some((edge(&children[first], false)?, edge(&children[last], true)?))
}

/// [`row_edges`] for compact trees.
fn row_edges_c(arena: &AstArena, children: &[NodeId]) -> Option<(OperandEdge, OperandEdge)> {
    count_row_edges_call();
    let written = |id: &NodeId| match *arena.node(*id) {
        CompactNode::StyleSwitch(_) => false,
        CompactNode::Row(span) => !span.is_empty(),
        _ => true,
    };
    let edge = |id: NodeId, last: bool| match *arena.node(id) {
        CompactNode::Identifier(_) | CompactNode::Number(_) => Some(OperandEdge::Operand),
        CompactNode::Row(span) => row_edges_c(arena, arena.children(span))
            .map(|(first, end)| if last { end } else { first }),
        _ => Some(operand_edge_c(arena, id)),
    };
    let first = children.iter().position(written)?;
    let last = children.iter().rposition(written)?;
    if first == last
        && let CompactNode::Row(span) = *arena.node(children[first])
    {
        return row_edges_c(arena, arena.children(span));
    }
    Some((edge(children[first], false)?, edge(children[last], true)?))
}

fn needs_operator_terminator_c(arena: &AstArena, id: NodeId, style: MathStyle) -> bool {
    // Follows the node written last, so one path.
    match *arena.node(select_mathchoice_c(arena, id, style)) {
        CompactNode::Operator { name, .. } => is_unicode_function(arena.str_val(name)),
        // A radicand goes on through letters and digits (`√x y`).
        CompactNode::Root { index, .. }
            if !matches!(*arena.node(index), CompactNode::Number(sid)
                if matches!(arena.str_val(sid), "3" | "4")) =>
        {
            false
        },
        CompactNode::Sqrt(radicand) | CompactNode::Root { radicand, .. } => matches!(
            *arena.node(select_mathchoice_c(arena, radicand, style)),
            CompactNode::Identifier(_) | CompactNode::Number(_)
        ),
        // A line is a combining mark (`x̅`), as an accent: it takes nothing.
        CompactNode::Overscript { over: line, .. }
        | CompactNode::Underscript { under: line, .. }
            if is_overunder_line(arena, line) =>
        {
            false
        },
        CompactNode::Subscript { .. }
        | CompactNode::Superscript { .. }
        | CompactNode::SubSup { .. }
        | CompactNode::Underscript { .. }
        | CompactNode::Overscript { .. }
        | CompactNode::UnderOver { .. } => true,
        // A denominator would take a digit or letter after it (`x/y^3 2`).
        CompactNode::Fraction { .. } => true,
        // A group is bracketed: nothing joins it.
        CompactNode::MathAtom { atom_type, content }
            if bracketed_atom_c(arena, atom_type, content) =>
        {
            false
        },
        // An n-ary operator ends with its n-aryand (`∑ =^m a`), and a
        // prescript with its base (`(_1)lim b`).
        CompactNode::Nary { body: content, .. }
        | CompactNode::PreScripts { base: content, .. }
        | CompactNode::Cancel { content, .. }
        | CompactNode::Scaled { content, .. }
        | CompactNode::RaiseBox { content, .. }
        | CompactNode::Reflect { content, .. }
        | CompactNode::AlignedCell { content, .. }
        | CompactNode::SpannedCell { content, .. }
        | CompactNode::Color { content, .. }
        | CompactNode::MathAtom { content, .. }
        | CompactNode::StructuredOperator { content, .. } => {
            needs_operator_terminator_c(arena, content, style)
        },
        CompactNode::Row(span) | CompactNode::Styled(_, span) => arena
            .children(span)
            .last()
            .is_some_and(|&last| needs_operator_terminator_c(arena, last, style)),
        _ => false,
    }
}

fn needs_space_before_c_with_style(arena: &AstArena, id: NodeId, style: MathStyle) -> bool {
    // Follows the node written first, so one path.
    match *arena.node(select_mathchoice_c(arena, id, style)) {
        CompactNode::Operator { name, .. } => is_unicode_function(arena.str_val(name)),
        CompactNode::Text(_, _) => true,
        CompactNode::MathAtom { atom_type, content }
            if bracketed_atom_c(arena, atom_type, content) =>
        {
            false
        },
        CompactNode::MathAtom { content, .. } | CompactNode::StructuredOperator { content, .. } => {
            needs_space_before_c_with_style(arena, content, style)
        },
        CompactNode::Row(span) | CompactNode::Styled(_, span) => {
            let mut current_style = style;
            for &child in arena.children(span) {
                match *arena.node(child) {
                    CompactNode::StyleSwitch(value) => {
                        current_style = MathStyle::branch_from_switch(value);
                        continue;
                    },
                    // An empty row writes nothing: what follows is first.
                    CompactNode::Row(span) if span.is_empty() => continue,
                    _ => {},
                }
                return needs_space_before_c_with_style(arena, child, current_style);
            }
            false
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    /// The operators `starts_bare_text` answers without the reader are
    /// those the reader reads as starting no bare text.
    #[test]
    fn structure_prefixes_start_no_bare_text() {
        for c in (0..=0x2FFF_u32).filter_map(char::from_u32) {
            assert_eq!(
                super::is_structure_prefix(c),
                super::STRUCTURE_PREFIXES.contains(&c),
                "{c:?}"
            );
        }
        for c in super::STRUCTURE_PREFIXES {
            assert_eq!(super::bare_text_read(c), Some(false), "{c:?}");
        }
    }

    /// The writer asks, after each node, whether the reader would read a
    /// number across it and the output before; a run of points or
    /// backslashes before is looked at once as it grows, not again for each
    /// node (a row of points once took time cubic in its length).
    #[test]
    fn runs_of_points_are_looked_at_once() {
        use super::{Config, MathWriter, UnicodeMathWriter};
        use crate::reader::Reader;
        const N: usize = 4000;
        let mathml = |run: &str| format!("<math>{run}</math>");
        let inputs = [
            ("um", ".".repeat(N)),
            ("um", "..".repeat(N)),
            ("um", ". ".repeat(N)),
            ("latex", format!("1{}", "{.}".repeat(N))),
            ("latex", format!("\\mathbf{{1}}{}", "{.}".repeat(N))),
            ("latex", "\\backslash ".repeat(N)),
            ("mathml", mathml(&"<mn>.</mn>".repeat(N))),
            ("mathml", mathml(&"<mrow><mo>.</mo></mrow>".repeat(N))),
            (
                "mathml",
                mathml(&format!("<mn>1</mn>{}", "<mo>.</mo>".repeat(N))),
            ),
            (
                "mathml",
                mathml(&format!(
                    "{}<mn>1</mn>{}",
                    "<mo>\\</mo>".repeat(N),
                    "<mo>.</mo>".repeat(N)
                )),
            ),
        ];
        fn steps(write: impl FnOnce() -> String) -> (usize, usize) {
            super::BYTE_RUN_STEPS.with(|steps| steps.set(0));
            let written = write().len();
            (super::BYTE_RUN_STEPS.with(std::cell::Cell::get), written)
        }
        let config = Config::default();
        for (format, input) in &inputs {
            let (result, expr) = match *format {
                "um" => (
                    crate::from_unicode_math(input),
                    crate::reader::unicode_math::UnicodeMathReader::parse(input, &config),
                ),
                "latex" => (
                    crate::from_latex(input),
                    crate::reader::latex::LatexReader::parse(input, &config),
                ),
                _ => (
                    crate::from_mathml(input),
                    crate::reader::mathml::MathmlReader::parse(input, &config),
                ),
            };
            let result = result.unwrap_or_else(|e| panic!("{format}: {e}"));
            let expr = expr.unwrap_or_else(|e| panic!("{format}: {e}")).expr;
            let compact = steps(|| result.to_unicode_math().unwrap());
            let tree = steps(|| UnicodeMathWriter::write(&expr, &config).unwrap());
            for (path, (steps, written)) in [("compact", compact), ("tree", tree)] {
                assert!(written >= N, "{format} ({path}): {written} bytes");
                assert!(
                    steps <= 4 * written,
                    "{format} ({path}): {steps} steps for {written} bytes"
                );
            }
        }
    }

    #[test]
    fn separator_glyphs_are_the_letters_digits_and_marks() {
        for c in (0..=0x2FFF_u32).filter_map(char::from_u32) {
            let glyph = c.encode_utf8(&mut [0; 4]).to_owned();
            let expected = if c.is_ascii() {
                c.is_ascii_alphanumeric()
            } else {
                c.is_alphanumeric() || super::is_combining_mark(&glyph)
            };
            assert_eq!(ordinary_middle(&glyph).is_some(), expected, "{c:?}");
        }
    }

    #[test]
    fn literal_symbols_match_the_reader() {
        use crate::reader::unicode_math::{is_literal_delimiter, is_literal_operator};
        for byte in 0..=127_u8 {
            let c = char::from(byte);
            assert_eq!(
                is_literal_symbol(c.encode_utf8(&mut [0; 4])),
                is_literal_operator(c) || is_literal_delimiter(c),
                "{c:?}"
            );
        }
        for c in ['⁄', '⏞', '⎵', '│', '║', '〖', '〗'] {
            assert!(is_literal_symbol(c.encode_utf8(&mut [0; 4])), "{c}");
        }
        assert!(!is_literal_symbol("+="));
        assert!(!is_literal_symbol("α"));
    }

    use super::*;

    /// The UnicodeMath of `latex` from the builder, `convert`, and the heap
    /// writer for each.
    fn by_path(latex: &str) -> Option<[String; 4]> {
        use crate::reader::{Reader, latex::LatexReader};
        use crate::{Format, convert};
        let config = Config::default();
        let mut heap = LatexReader::parse(latex, &config).ok()?.expr;
        let builder_heap = UnicodeMathWriter::write(&heap, &config).ok()?;
        crate::ast::normalize::normalize_expr(&mut heap).unwrap();
        Some([
            crate::from_latex(latex).ok()?.to_unicode_math().ok()?,
            convert(latex, Format::LaTeX, Format::UnicodeMath).ok()?,
            builder_heap,
            UnicodeMathWriter::write(&heap, &config).ok()?,
        ])
    }

    /// A formula's MathML as a tree, with rows kept where they are arguments
    /// (`\frac{a-b}{c}` is not `\frac{a}{-bc}`), no attributes, and rows
    /// spliced where they only group (`\left`, an n-aryand).
    fn structure(input: &str, from: crate::Format) -> String {
        let mathml = crate::convert(input, from, crate::Format::MathML).unwrap();
        let mut tokens = mathml
            .split('<')
            .skip(1)
            .map(|token| token.split_once('>').unwrap());
        fn element<'a>(
            tokens: &mut impl Iterator<Item = (&'a str, &'a str)>,
            tag: &str,
            text: &str,
        ) -> (String, Vec<String>) {
            let name = tag.split(' ').next().unwrap();
            let name = name.trim_end_matches('/');
            let mut children: Vec<String> = Vec::new();
            let leaf = matches!(name, "mi" | "mn" | "mo" | "mtext");
            if !tag.ends_with('/') {
                while let Some((tag, text)) = tokens.next() {
                    if tag.starts_with('/') {
                        break;
                    }
                    let (name_inner, inner) = element(tokens, tag, text);
                    // A row in a row is spliced; one that is an argument is
                    // kept, with a single child as the child.
                    let splices = matches!(name, "math" | "mrow" | "msqrt" | "mstyle" | "mtd")
                        || name == "mphantom";
                    if name_inner == "mrow" && (splices || inner.len() == 1) {
                        children.extend(inner);
                    } else {
                        children.push(format!("{name_inner}({})", inner.join(" ")));
                    }
                }
            }
            // A symbol of several characters reads back as one for each.
            let mut joined: Vec<String> = Vec::new();
            for child in children {
                match joined.last_mut() {
                    Some(last)
                        if matches!(name, "math" | "mrow")
                            && last.starts_with("mo(")
                            && child.starts_with("mo(") =>
                    {
                        last.pop();
                        last.push_str(&child[3..]);
                    },
                    _ => joined.push(child),
                }
            }
            if leaf {
                joined = vec![text.to_owned()];
            }
            // Both elements write ordinary symbols.
            let symbol = |text: &str| {
                matches!(text, "|" | "‖") || crate::unicode::operators::is_identifier_symbol(text)
            };
            let name = match name {
                "mi" if symbol(text) => "mo",
                name => name,
            };
            (name.to_owned(), joined)
        }
        let (tag, text) = tokens.next().unwrap();
        element(&mut tokens, tag, text).1.join(" ")
    }

    /// The kinds of the symbols spelled `glyph` in a formula.
    fn kinds(input: &str, from: crate::Format, glyph: &str) -> Vec<SymbolKind> {
        use crate::reader::{Reader, latex::LatexReader, unicode_math::UnicodeMathReader};
        struct Kinds<'a>(&'a str, Vec<SymbolKind>);
        impl crate::ast::visit::trusted::Visitor for Kinds<'_> {
            fn visit_node(&mut self, node: &MathNode) {
                if let MathNode::Symbol(kind, text) = node
                    && text == self.0
                {
                    self.1.push(*kind);
                }
                crate::ast::visit::trusted::walk_node(self, node);
            }
        }
        let config = Config::default();
        let expr = if from == crate::Format::LaTeX {
            LatexReader::parse(input, &config)
        } else {
            UnicodeMathReader::parse(input, &config)
        }
        .unwrap()
        .expr;
        let mut kinds = Kinds(glyph, Vec::new());
        for node in &expr.nodes {
            crate::ast::visit::trusted::Visitor::visit_node(&mut kinds, node);
        }
        kinds.1
    }

    const TEMPLATES: &[&str] = &[
        "a OP b",
        "a OP \\frac{b}{c}",
        "a_1 OP \\frac{b}{c}",
        "\\sum a OP \\frac{b}{c}",
        "\\frac{1}{2} OP \\frac{b}{c}",
        "\\frac{a OP b}{c}",
        "a OP b^2",
        "x^{OP}y",
        "x_{i OP 1}y",
        "OP \\frac{b}{c}",
        "a OP",
        "\\sqrt{a OP b}",
        "\\sin a OP \\frac{b}{c}",
    ];

    /// Every operator, delimiter, punctuation mark and arrow a LaTeX command
    /// spells keeps the structure around it on every path, and its class.
    #[test]
    fn every_symbol_command_keeps_structure_and_class() {
        use crate::Format::{LaTeX, UnicodeMath};
        let mut failures = Vec::new();
        for (name, glyph, kind) in crate::unicode::symbols::all_commands() {
            if matches!(kind, SymbolKind::Alphabetic) || UNWRITABLE.contains(&name.as_str()) {
                continue;
            }
            for template in TEMPLATES {
                let latex = template.replace("OP", &format!("\\{name} "));
                let Some(written) = by_path(&latex) else {
                    continue;
                };
                let wanted = structure(&latex, LaTeX);
                let wanted_kinds = kinds(&latex, LaTeX, &glyph);
                for unicode in &written {
                    let found = structure(unicode, UnicodeMath);
                    if found != wanted {
                        failures.push(format!(
                            "STRUCTURE {name} {latex}: {unicode}: {found} / {wanted}"
                        ));
                        break;
                    }
                    let found_kinds = kinds(unicode, UnicodeMath, &glyph);
                    if glyph.chars().nth(1).is_none()
                        && found_kinds != wanted_kinds
                        && !OTHER_CLASS.contains(&name.as_str())
                    {
                        failures.push(format!(
                            "CLASS {name} {latex}: {unicode}: {found_kinds:?} / {wanted_kinds:?}"
                        ));
                        break;
                    }
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{}\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    /// Commands whose glyph UnicodeMath uses for something else.
    const UNWRITABLE: &[&str] = &[
        // Structure: `&`, `\\`, `^`, `¦` and unpaired brackets.
        "And",
        "backslash",
        "textbackslash",
        "textasciicircum",
        "textbrokenbar",
        "lbrace",
        "lbrack",
        "rbrace",
        "rbrack",
        // ASCII characters the reader keeps as text.
        "ldotp",
        "textasciitilde",
        "textdollar",
        "textquotesingle",
        // Numeric characters, likewise (UTN #28: scripts and fractions).
        "bbone",
        "bbzero",
        "textonehalf",
        "textonequarter",
        "textonesuperior",
        "textthreequarters",
        "textthreesuperior",
        "texttwosuperior",
        // Letters, which read back as identifiers.
        "Finv",
        "circledS",
        "textangstrom",
        "textflorin",
        "textmicro",
        "textmu",
        "textohm",
        "textordfeminine",
        "textordmasculine",
    ];

    /// Commands that share a glyph with another of a different class.
    const OTHER_CLASS: &[&str] = &[
        "bigtriangleup",
        "vartriangle",
        "trianglelefteq",
        "trianglerighteq",
        "vartriangleleft",
        "vartriangleright",
        "dag",
        "ddag",
        "bot",
        "textdagger",
        "textdaggerdbl",
        "triangledown",
        "cdotp",
        "colon",
        "textgreater",
        "textless",
        // `|` and `‖` are fences, whichever side.
        "Vert",
        "vert",
        "Arrowvert",
        "arrowvert",
        "textbar",
        "lVert",
        "lvert",
        "rVert",
        "rvert",
    ];

    fn write(node: MathNode) -> String {
        let expr = MathExpr::inline(vec![node]);
        let config = Config::default();
        UnicodeMathWriter::write(&expr, &config).unwrap()
    }

    fn choice_latex(source: &str, display: DisplayStyle) -> (String, String) {
        let config = Config::default().with_display(display);
        let parsed = crate::from_latex_with(source, &config).unwrap();
        let compact = parsed.to_unicode_math().unwrap();
        let heap = UnicodeMathWriter::write(&parsed.expr(), &config).unwrap();
        (compact, heap)
    }

    /// An ordinary run of operator glyphs (`\mathord{==}`, and what the
    /// normalizer makes of `〖==〗`) is written in its group: bare, `==` is
    /// two relations (`fuzz_unicode_math_roundtrip`, `〖==〗`).
    #[test]
    fn ordinary_glyph_runs_are_written_in_a_group() {
        for (source, written) in [
            (r"\mathord{==}", "〖==〗"),
            (r"a\mathord{<=}b", "a〖<=〗b"),
            (r"\mathord{:=}", "〖:=〗"),
            (r"\mathord{+-}", "〖+−〗"),
            (r"\mathord{!!}", "〖!!〗"),
            (r"\mathord{\approx\approx}", "〖≈≈〗"),
            // A base, an accent's too, is a group around the group.
            (r"\mathord{==}^2", "〖〖==〗〗^2"),
            (r"\hat{\mathord{==}}", "〖〖==〗〗\u{302}"),
            (r"\underset{x}{\mathord{==}}", "〖〖==〗〗┬x"),
            (r"x^{\mathord{==}}", "x^(〖==〗)"),
            // Another class has no spelling, and is reported.
            (r"\mathrel{==}", "=="),
        ] {
            let (compact, heap) = choice_latex(source, DisplayStyle::Inline);
            assert_eq!(compact, written, "{source}");
            assert_eq!(heap, written, "{source}");
        }
        for run in ["==", "<=", ":=", "+-", "!!", "=:", "≈≈", "→→"] {
            let source = format!("〖{run}〗");
            let read = crate::from_unicode_math(&source).unwrap();
            let (written, losses) = read.to_unicode_math_with_diagnostics().unwrap();
            assert_eq!(written, source);
            assert!(losses.is_empty(), "{source}: {losses:?}");
            assert!(crate::reader::unicode_math::reads_ordinary_glyph_run(run));
        }
        // What is lost is reported: a run of another class, and one the
        // reader reads otherwise (`〖...〗` is three spaced punctuation marks).
        for source in [r"\mathrel{==}", r"\mathord{...}"] {
            let read = crate::from_latex(source).unwrap();
            let (_, losses) = read.to_unicode_math_with_diagnostics().unwrap();
            assert!(!losses.is_empty(), "{source}");
        }
        assert!(!crate::reader::unicode_math::reads_ordinary_glyph_run(
            "..."
        ));
    }

    #[test]
    fn number() {
        assert_eq!(write(MathNode::Number("42".into())), "42");
    }

    #[test]
    fn identifier() {
        assert_eq!(write(MathNode::Identifier("x".into())), "x");
    }

    #[test]
    fn superscript() {
        let output = write(MathNode::Superscript {
            base: Box::new(MathNode::Identifier("x".into())),
            sup: Box::new(MathNode::Number("2".into())),
        });
        assert_eq!(output, "x^2");
    }

    #[test]
    fn subscript() {
        let output = write(MathNode::Subscript {
            base: Box::new(MathNode::Identifier("x".into())),
            sub: Box::new(MathNode::Identifier("i".into())),
        });
        assert_eq!(output, "x_i");
    }

    #[test]
    fn fraction() {
        let output = write(MathNode::Fraction {
            kind: FractionKind::Normal,
            num: Box::new(MathNode::Number("1".into())),
            den: Box::new(MathNode::Number("2".into())),
            thickness: None,
        });
        assert_eq!(output, "1/2");
    }

    #[test]
    fn sqrt() {
        let output = write(MathNode::Sqrt(Box::new(MathNode::Identifier("x".into()))));
        assert_eq!(output, "\u{221A}x");
    }

    #[test]
    fn sum_nary() {
        let output = write(MathNode::Nary {
            op: '\u{2211}',
            sub: Some(Box::new(MathNode::Identifier("i".into()))),
            sup: Some(Box::new(MathNode::Identifier("n".into()))),
            body: Box::new(MathNode::Identifier("x".into())),
            limits: LimitStyle::AboveBelow,
        });
        assert!(output.contains('\u{2211}'));
        assert!(output.contains("_i"));
        assert!(output.contains("^n"));
    }

    #[test]
    fn matrix() {
        let output = write(MathNode::Array {
            columns: vec![ColumnAlign::Center; 2],
            rows: vec![
                vec![
                    vec![MathNode::Number("1".into())],
                    vec![MathNode::Number("2".into())],
                ],
                vec![
                    vec![MathNode::Number("3".into())],
                    vec![MathNode::Number("4".into())],
                ],
            ],
            arraystretch: None,
            add_jot: false,
        });
        assert!(output.starts_with('\u{25A0}'));
        assert!(output.contains('&'));
        assert!(output.contains('@'));
    }

    #[test]
    fn mathchoice_uses_the_active_display_style() {
        let source = r"\mathchoice{D}{T}{S}{Q}";
        assert_eq!(
            choice_latex(source, DisplayStyle::Block),
            ("D".into(), "D".into())
        );
        assert_eq!(
            choice_latex(source, DisplayStyle::Inline),
            ("T".into(), "T".into())
        );
    }

    #[test]
    fn mathchoice_uses_script_transitions_and_forced_fraction_styles() {
        let choice = r"\mathchoice{D}{T}{S}{Q}";
        for (source, expected) in [
            (format!(r"x^{{{choice}}}"), "x^S"),
            (format!(r"x_{{y^{{{choice}}}}}"), "x_(y^Q)"),
            (format!(r"\frac{{{choice}}}{{{choice}}}"), "T/T"),
            (format!(r"\dfrac{{{choice}}}{{{choice}}}"), "T/T"),
            (format!(r"\tfrac{{{choice}}}{{{choice}}}"), "S/S"),
            (format!(r"\sqrt[{choice}]{{{choice}}}"), "√(Q&D)"),
        ] {
            assert_eq!(
                choice_latex(&source, DisplayStyle::Block),
                (expected.into(), expected.into()),
                "{source}"
            );
        }
    }

    #[test]
    fn mathchoice_keeps_scoped_declarations_and_table_cell_styles() {
        let choice = r"\mathchoice{D}{T}{S}{Q}";
        for (source, expected) in [
            (format!(r"{{\scriptstyle {choice}}}{choice}"), "SD"),
            (
                format!(r"\begin{{matrix}}{choice}&{choice}\\{choice}&{choice}\end{{matrix}}"),
                "■(T&T@T&T)",
            ),
            (
                format!(r"\begin{{smallmatrix}}{choice}\end{{smallmatrix}}"),
                "■(S)",
            ),
            (
                format!(r"\begin{{aligned}}{choice}&={choice}\end{{aligned}}"),
                "■(D&=D)",
            ),
        ] {
            let (compact, heap) = choice_latex(&source, DisplayStyle::Block);
            assert_eq!(compact, expected, "{source}");
            assert_eq!(heap, expected, "{source}");
        }
    }

    #[test]
    fn mathchoice_compound_branches_are_grouped_in_scripts() {
        let source = r"x^\mathchoice{0}{0}{a+b}{0}";
        let (compact, heap) = choice_latex(source, DisplayStyle::Inline);
        assert_eq!(compact, "x^(a+b)");
        assert_eq!(heap, compact);
        let reparsed = crate::from_unicode_math(&compact).unwrap();
        assert_eq!(
            reparsed.to_latex().unwrap(),
            crate::from_unicode_math("x^(a+b)")
                .unwrap()
                .to_latex()
                .unwrap()
        );

        let source = r"\left(\scriptstyle\mathchoice{271}{272}{273}{274}\middle|\mathchoice{275}{276}{277}{278}\right)";
        let (compact, heap) = choice_latex(source, DisplayStyle::Block);
        assert_eq!(compact, "(273│275)");
        assert_eq!(heap, compact);
    }

    #[test]
    fn matrix_cells_start_in_text_style_and_honor_explicit_switches() {
        let source = r"\begin{matrix}{\scriptstyle\mathchoice{D}{T}{S}{Q}}&\mathchoice{D}{T}{S}{Q}\end{matrix}";
        let (compact, heap) = choice_latex(source, DisplayStyle::Block);
        assert_eq!(compact, "■(S&T)");
        assert_eq!(heap, compact);

        let choice = || MathNode::MathChoice {
            display: Box::new(MathNode::Identifier("D".into())),
            text: Box::new(MathNode::Identifier("T".into())),
            script: Box::new(MathNode::Identifier("S".into())),
            script_script: Box::new(MathNode::Identifier("Q".into())),
        };
        let expr = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Center],
            rows: vec![vec![vec![choice()]]],
            arraystretch: Some(0.5),
            add_jot: true,
        }]);
        let config = Config::default();
        let heap = UnicodeMathWriter::write(&expr, &config).unwrap();
        let compact =
            UnicodeMathWriter::write_compact(&CompactExpr::from_math_expr(&expr).unwrap(), &config)
                .unwrap();
        assert_eq!(heap, "■(T)");
        assert_eq!(compact, heap);
    }

    #[test]
    fn spacing_inspects_the_selected_mathchoice_operator() {
        let operator = |name: &str| {
            MathNode::Operator(OperatorAttr {
                name: name.into(),
                limit_style: LimitStyle::Default,
            })
        };
        let expr = MathExpr::inline(vec![
            MathNode::Identifier("x".into()),
            MathNode::MathChoice {
                display: Box::new(operator("D")),
                text: Box::new(operator("sin")),
                script: Box::new(operator("S")),
                script_script: Box::new(operator("Q")),
            },
        ]);
        assert_eq!(
            UnicodeMathWriter::write(&expr, &Config::default()).unwrap(),
            "x sin"
        );
    }

    #[test]
    fn operator_terminator_uses_the_active_mathchoice_branch() {
        let operator = |name: &str| {
            MathNode::Operator(OperatorAttr {
                name: name.into(),
                limit_style: LimitStyle::Default,
            })
        };
        let expr = MathExpr::block(vec![
            MathNode::MathChoice {
                display: Box::new(operator("lim\u{00a0}sup")),
                text: Box::new(operator("T")),
                script: Box::new(operator("S")),
                script_script: Box::new(operator("Q")),
            },
            MathNode::Identifier("x".into()),
        ]);
        let config = Config::default();
        let heap = UnicodeMathWriter::write(&expr, &config).unwrap();
        let compact =
            UnicodeMathWriter::write_compact(&CompactExpr::from_math_expr(&expr).unwrap(), &config)
                .unwrap();
        assert_eq!(heap, "lim\u{00a0}sup x");
        assert_eq!(compact, heap);

        let inline =
            UnicodeMathWriter::write(&MathExpr::inline(expr.nodes.clone()), &config).unwrap();
        assert_eq!(inline, "Tx");
    }

    #[test]
    fn mathchoice_diagnostic_describes_style_dependent_selection() {
        let config = Config::default().with_display(DisplayStyle::Inline);
        let parsed = crate::from_latex_with(r"\mathchoice{D}{T}{S}{Q}", &config).unwrap();
        let (output, diagnostics) =
            UnicodeMathWriter::write_compact_with_diagnostics(parsed.compact_expr(), &config)
                .unwrap();
        assert_eq!(output, "T");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.message.contains("active at this style") })
        );
    }

    #[test]
    fn text() {
        let output = write(MathNode::Text(TextStyle::Normal, "hello".into()));
        assert_eq!(output, "\"hello\"");
    }

    #[test]
    fn fenced() {
        let output = write(MathNode::Fenced {
            open: "(".into(),
            close: ")".into(),
            content: vec![FencedItem::Element(MathNode::Identifier("x".into()))],
        });
        assert_eq!(output, "(x)");
    }

    #[test]
    fn textcolor_is_written_as_a_color_operator() {
        use crate::reader::Reader;
        let config = Config::default();
        // UTN #28 section 3.25: `✎(color&content)`.
        let result =
            crate::reader::latex::LatexReader::parse_compact("\\textcolor{red}{x}", &config)
                .unwrap();
        let (output, diags) =
            UnicodeMathWriter::write_compact_with_diagnostics(&result.expr, &config).unwrap();
        assert_eq!(output, "\u{270E}(red&x)", "{output}");
        assert!(diags.is_empty(), "{diags:?}");
        // A color the syntax cannot hold is dropped, with a loss diagnostic.
        let mut expr = result.expr;
        let CompactNode::Color { content, .. } =
            *expr.arena.node(expr.arena.children(expr.roots)[0])
        else {
            panic!("a color node");
        };
        let odd = expr.arena.push_str("red green");
        let id = expr.arena.push_node(CompactNode::Color {
            color: odd,
            content,
        });
        expr.roots = expr.arena.push_children(&[id]).unwrap();
        let (output, diags) =
            UnicodeMathWriter::write_compact_with_diagnostics(&expr, &config).unwrap();
        assert_eq!(output, "x", "{output}");
        assert!(
            diags.iter().any(|d| d.message.contains("color")),
            "expected a color-loss diagnostic, got {diags:?}"
        );
    }

    #[test]
    fn actuarial_uses_masked_box_syntax() {
        let output = write(MathNode::Actuarial {
            content: Box::new(MathNode::Identifier("x".into())),
            text_mode: false,
        });
        assert_eq!(output, "▭(6&x)");
    }

    #[test]
    fn normalized_operator_decorations_keep_the_whole_name() {
        use crate::{Format, convert};
        for (src, label, mark) in [
            (r"\operatorname{\overbrace{rate}}_i\sin x", "rate", "⏞"),
            (r"\operatorname*{\underbracket{end}}\limits_i x", "end", "⎵"),
        ] {
            let linear = convert(src, Format::LaTeX, Format::UnicodeMath).unwrap();
            assert!(linear.contains(&format!("\"{label}\"")), "{linear}");
            assert_eq!(
                linear,
                convert(&linear, Format::UnicodeMath, Format::UnicodeMath).unwrap()
            );
            let xml = convert(&linear, Format::UnicodeMath, Format::MathML).unwrap();
            assert!(xml.contains(&format!("<mtext>{label}</mtext>")), "{xml}");
            assert!(xml.contains(mark), "{xml}");
            assert!(
                xml.contains("<mi>i</mi>") && xml.contains("<mi>x</mi>"),
                "{xml}"
            );
        }
    }

    #[test]
    fn structured_operator_unicode_transport_is_stable_and_preserves_bounds() {
        for source in [
            r"\operatorname{\overline{lim}}_i x",
            r"\operatorname{\underleftarrow{lim}}_i x",
            r"\operatorname*{\overline{lim}}\limits_i x",
            r"\operatorname{A\overline{lim}B}_i x",
            r"\operatorname*{\underbracket{end}}_i x",
            r"\operatorname*{\overbrace{rate}}\limits_i x",
            r"\operatorname*{\mathbf{Re}\overline{x}}_i x",
            r"\operatorname{A\underline{a\,b}B}_i x",
            r"\operatorname{\overline{\frac{a}{b}}}_i x",
            r"\operatorname{\overline{x}\,\underline{y}}_i x",
            r"\operatorname{rate}_i x",
        ] {
            let parsed = crate::from_latex(source).unwrap();
            let unicode = parsed.to_unicode_math().unwrap();
            let imported = crate::from_unicode_math(&unicode).unwrap();
            let again = imported.to_unicode_math().unwrap();
            // The group around an operator body that is one atom only groups
            // it (`〖lim┬←〗_i` is written `lim┬←_i`).
            assert_eq!(
                imported.to_latex().unwrap(),
                crate::from_unicode_math(&again)
                    .unwrap()
                    .to_latex()
                    .unwrap(),
                "UnicodeMath was not read back the same for {source}"
            );
            assert_eq!(
                crate::convert(
                    &again,
                    crate::Format::UnicodeMath,
                    crate::Format::UnicodeMath
                )
                .unwrap(),
                again,
                "UnicodeMath was not idempotent for {source}"
            );
            assert!(
                unicode.contains('_') || unicode.contains('┬') || unicode.contains('┴'),
                "bound placement was lost: {unicode}"
            );
            let imported_mathml = imported.to_mathml().unwrap();
            assert!(
                !imported_mathml.is_empty(),
                "operator body was lost: {source}"
            );
        }
    }

    /// The work the writer spends finding the edges of rows written without
    /// a group grows with the nesting, never doubles with each level: a row
    /// holding only a row (`\textstyle{\textstyle{…}}`, a MathML `<mrow>`
    /// around an `<apply>`) once asked for that row's edges twice.
    #[test]
    fn row_edges_calls_grow_with_the_square_of_the_nesting() {
        type Nest = (&'static str, &'static str, &'static str, usize);
        // (format, open, close, deepest nesting the reader accepts)
        const NESTS: &[Nest] = &[
            ("latex", "\\textstyle{", "}", 64),
            ("latex", "{\\textstyle ", "}", 64),
            ("latex", "\\displaystyle{", "}", 64),
            ("latex", "\\scriptstyle{", "}", 64),
            ("latex", "\\scriptscriptstyle{", "}", 64),
            ("mathml", "<mstyle displaystyle=\"true\">", "</mstyle>", 64),
            ("mathml", "<mstyle scriptlevel=\"1\">", "</mstyle>", 64),
            (
                "mathml",
                "<mrow><apply><plus/><cn>1</cn>",
                "</apply></mrow>",
                63,
            ),
            (
                "mathml",
                "<mrow><lambda><bvar><ci>x</ci></bvar>",
                "</lambda></mrow>",
                63,
            ),
            (
                "mathml",
                "<mrow><mlongdiv><mn>1</mn><mn>2</mn>",
                "</mlongdiv></mrow>",
                63,
            ),
        ];
        /// The calls `write` makes, panicking as soon as they pass `budget`.
        fn calls(what: &str, budget: usize, write: impl FnOnce()) -> usize {
            ROW_EDGES_CALLS.with(|calls| calls.set(0));
            ROW_EDGES_BUDGET.with(|limit| limit.set(budget));
            let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(write));
            ROW_EDGES_BUDGET.with(|limit| limit.set(usize::MAX));
            let calls = ROW_EDGES_CALLS.with(std::cell::Cell::get);
            if let Err(panic) = written {
                let message = panic
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| panic.downcast_ref::<&str>().copied())
                    .unwrap_or("");
                panic!("{what}: {message} ({calls} calls)");
            }
            calls
        }
        use crate::reader::Reader;
        let run = || {
            let config = Config::default();
            for &(format, open, close, depth) in NESTS {
                let (result, heap) = if format == "latex" {
                    let input = format!("{}x{}", open.repeat(depth), close.repeat(depth));
                    (
                        crate::from_latex(&input),
                        crate::reader::latex::LatexReader::parse(&input, &config),
                    )
                } else {
                    let (open, close) = (open.repeat(depth), close.repeat(depth));
                    let input = format!("<math>{open}<mi>x</mi>{close}</math>");
                    (
                        crate::from_mathml(&input),
                        crate::reader::mathml::MathmlReader::parse(&input, &config),
                    )
                };
                let result = result.unwrap_or_else(|e| panic!("{open}: {e}"));
                let expr = heap.unwrap_or_else(|e| panic!("{open}: {e}")).expr;
                // Each level asks once about each row below it: about
                // `depth²` calls in all (`2^depth` before).
                let budget = 4 * depth * depth;
                calls(&format!("{open} (compact)"), budget, || {
                    drop(result.to_unicode_math().unwrap());
                });
                calls(&format!("{open} (tree)"), budget, || {
                    drop(UnicodeMathWriter::write(&expr, &config).unwrap());
                });
            }
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(run)
            .unwrap()
            .join()
            .unwrap();
    }

    /// A group of leading scripts on an atom of another class as an
    /// n-aryand keeps its group, which makes it an ordinary atom; bare, they
    /// stay bare.
    #[test]
    fn a_group_of_classed_leading_scripts_stays_the_naryand() {
        let written = |input| {
            crate::convert(
                input,
                crate::Format::UnicodeMath,
                crate::Format::UnicodeMath,
            )
            .unwrap()
        };
        assert_eq!(written("∫〖_2,〗"), "∫ 〖(_2),〗");
        assert_eq!(written("∫〖〗′max"), "∫ 〖(^′)max〗");
        assert_eq!(written("∫ (_2),"), "∫ (_2),");
        assert_eq!(written("∫〖_2 x〗"), "∫ (_2)x");
        // Also as the branch of a `\mathchoice` taken here.
        let source = r"\int\mathchoice{{{}_2,}}{{{}_2,}}{x}{x}";
        let (compact, _) = choice_latex(source, DisplayStyle::Inline);
        assert_eq!(compact, "∫ 〖(_2),〗");
    }

    /// A group ending with a script on nothing keeps its group before what
    /// that script would lead, and only there.
    #[test]
    fn a_group_ending_in_a_script_on_nothing_keeps_its_group() {
        let written = |input| {
            crate::convert(
                input,
                crate::Format::UnicodeMath,
                crate::Format::UnicodeMath,
            )
            .unwrap()
        };
        assert_eq!(written("〖_2 ^n〗∑_i"), "〖〖〗_2〖〗^n〗∑_i ");
        assert_eq!(written("〖_2 ^n〗+"), "〖〖〗_2〖〗^n〗+");
        assert_eq!(written("x〖_2 ^n〗"), "x〖〗_2〖〗^n");
        assert_eq!(written("〖_2 ^n〗〖〗^m"), "〖〗_2〖〗^n〖〗^m");
        // In the operand of an n-ary function, a letter after the space that
        // ends the n-aryand is not led, so the group is not kept there; a
        // bracket is led.
        let (compact, _) = choice_latex(r"\int\sin x{{}_2{}^n}y", DisplayStyle::Inline);
        assert_eq!(compact, "∫ sin x〖〗_2〖〗^n y");
        let (compact, _) = choice_latex(r"\int\sin x{{}_2{}^n}(y)", DisplayStyle::Inline);
        assert_eq!(compact, "∫ sin x〖〖〗_2〖〗^n〗├0(y┤0)");
        // An n-aryand with a group ending in a script on nothing is grouped,
        // as one with the script itself is.
        assert_eq!(
            written("∫ sin x〖〖〗_2〖〗^n〗 y"),
            "∫ 〖sin x〖〗_2〖〗^n〗 y"
        );
    }

    /// An apostrophe is written escaped, `\'`, which reads back as itself:
    /// only a prime written as one follows its base as a prime.
    #[test]
    fn a_literal_apostrophe_is_no_prime() {
        assert!(super::is_prime_glyph("\u{2032}"));
        assert!(super::is_prime_glyph("\u{2033}"));
        assert!(!super::is_prime_glyph("'"));
        let written = |input| {
            crate::convert(
                input,
                crate::Format::UnicodeMath,
                crate::Format::UnicodeMath,
            )
            .unwrap()
        };
        assert_eq!(written("h^\\'"), "h^\\'");
        assert_eq!(written("h^′"), "h′");
    }

    /// Letters broken before a function name they end with are broken so
    /// that neither side ends with one (`Hlimin` is not `Hlim in`), once
    /// for each break, however many names a run holds.
    #[test]
    fn function_names_are_broken_fewest_times() {
        let broken = |word: &str| {
            let mut out = word.to_owned();
            let end = out.len();
            super::break_function_names(&mut out, 0, end);
            out
        };
        for (word, written) in [
            ("Hlimin", "Hlimi n"),
            ("xsin", "xs in"),
            ("Hmin", "Hm in"),
            ("cosecosecos", "cosecoseco s"),
            ("xlgcd", "xlgc d"),
            ("xarcsin", "xarcs in"),
            ("Hmax", "Hm ax"),
            ("Hlimx", "Hlimx"),
            ("sin2", "sin2"),
        ] {
            assert_eq!(broken(word), written, "{word}");
        }
        // A one-letter word is broken from the letters written after it
        // where they make a name (`l` before `n_2`).
        let mut out = "ln_2".to_owned();
        super::break_function_names(&mut out, 0, 1);
        assert_eq!(out, "l n_2");
        let mut out = "xn_2".to_owned();
        super::break_function_names(&mut out, 0, 1);
        assert_eq!(out, "xn_2");
        // Letters from `to` on are a name written after the word, kept
        // whole: `exp` before `lim` is broken, and `p` kept from `lim`.
        let mut out = "explim^2".to_owned();
        super::break_function_names(&mut out, 0, 3);
        assert_eq!(out, "e xp lim^2");
        // A long run is broken as few times, in time linear in its length.
        for run in ["cose".repeat(20_000) + "cos", "cs".repeat(30_000) + "cth"] {
            let out = broken(&run);
            assert_eq!(out.len(), run.len() + 1, "{}", &out[out.len() - 12..]);
        }
    }

    /// An ordinary glyph run as an n-aryand, whose group the reader takes
    /// for grouping only, is reported lost; one whose glyphs need groups of
    /// their own is written bare there.
    #[test]
    fn a_glyph_run_naryand_is_reported_lost() {
        for (source, written) in [
            (r"\prod\mathord{==}", "∏ 〖==〗"),
            (r"\int\mathord{\mathord{=}\partial}", "∫ =∂"),
            (
                r"\int\mathchoice{\mathord{==}}{\mathord{==}}{x}{x}",
                "∫ 〖==〗",
            ),
        ] {
            let (um, diagnostics) = crate::from_latex(source)
                .unwrap()
                .to_unicode_math_with_diagnostics()
                .unwrap();
            assert_eq!(um, written, "{source}");
            assert!(
                diagnostics.iter().any(|d| d.message.contains("n-aryand")),
                "{source}: {diagnostics:?}"
            );
            let (compact, heap) = choice_latex(source, DisplayStyle::Inline);
            assert_eq!(
                (compact.as_str(), heap.as_str()),
                (written, written),
                "{source}"
            );
        }
        // Whichever branch of a `\mathchoice` the run is in.
        let (_, diagnostics) = crate::from_latex(r"\int\mathchoice{x}{x}{\mathord{==}}{x}")
            .unwrap()
            .to_unicode_math_with_diagnostics()
            .unwrap();
        assert!(
            diagnostics.iter().any(|d| d.message.contains("n-aryand")),
            "{diagnostics:?}"
        );
    }

    /// A run of glyphs of other classes than ordinary, made one ordinary
    /// atom, is spelled with those glyphs in groups of their own where its
    /// plain group does not read back as the run.
    #[test]
    fn glyph_runs_take_the_spelling_that_reads_back() {
        use crate::reader::unicode_math::{GlyphRunSpelling, glyph_run_spelling};
        assert_eq!(glyph_run_spelling("=="), GlyphRunSpelling::Group);
        assert_eq!(glyph_run_spelling("=∂"), GlyphRunSpelling::GroupedGlyphs);
        assert_eq!(glyph_run_spelling("+=∂"), GlyphRunSpelling::GroupedGlyphs);
        assert_eq!(glyph_run_spelling("!′†"), GlyphRunSpelling::GroupedGlyphs);
        assert_eq!(glyph_run_spelling("..."), GlyphRunSpelling::None);
        let (compact, heap) = choice_latex(r"\mathord{\mathord{=}\partial}", DisplayStyle::Inline);
        assert_eq!(compact, "〖〖=〗∂〗");
        assert_eq!(heap, "〖〖=〗∂〗");
    }

    /// Primes stay in a superscript whose rest is an n-ary operator on a
    /// space, which the reader would group apart from them.
    #[test]
    fn primes_stay_beside_an_operator_on_a_space() {
        let (compact, heap) = choice_latex(r"x'^{\int\,}", DisplayStyle::Inline);
        assert_eq!(compact, "x^(′∫ \u{2009})");
        assert_eq!(heap, "x^(′∫ \u{2009})");
        let (compact, _) = choice_latex(r"x'^{\sum y}", DisplayStyle::Inline);
        assert_eq!(compact, "x′^(∑ y)");
    }
}
