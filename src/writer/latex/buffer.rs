//! The LaTeX writer's output.
//!
//! Text is only added through [`LatexBuffer`], which ends a control word
//! before a letter that would extend its name: whatever was or was not written
//! in between, `\int` and an identifier `eractionmode` stay `\int eractionmode`.

use super::LossReport;
use super::is_combining_mark;
use crate::ast::Rational;
use crate::ast::compact::NodeId;
use crate::ast::style::MathStyle;
use crate::error::LatexProfile;
use crate::unicode::tex_letters::is_tex_letter;
use crate::writer::buffer::OutputBuffer;
use crate::writer::limits::OutputLimits;

/// A named operator gives literal punctuation different TeX math codes.
pub(super) struct LatexBuffer {
    text: OutputBuffer,
    /// Where the output ended when it last ended with a control word.
    word_end: usize,
    /// End of the last ordinary point symbol, excluding a bare script
    /// argument. A point in a number or a null delimiter never sets this.
    pub(super) ordinary_point_end: usize,
    pub(super) in_operator_name: bool,
    /// Whether U+2061 follows the n-ary operator about to be written. It is
    /// written `{}`, which the reader takes for the body of the operator
    /// that operator's body ends with (`\sum \int{}x`).
    pub(super) applied_operator: bool,
    /// Whether undefined commands are written live
    /// ([`UndefinedCommands::Keep`](crate::UndefinedCommands::Keep)).
    pub(super) keep_undefined: bool,
    /// Where the output of each undefined command written as a live control
    /// word ends. What the writer puts next is only known at the end: a group
    /// there would read back as another argument of the command.
    command_ends: Vec<usize>,
    /// Where the output ends when it last ended with an empty symbol's
    /// `\mathclose{}`; `usize::MAX` otherwise.
    empty_atom_end: usize,
    /// Where a `?` stands for an empty symbol whose `\mathclose{}` exceeds
    /// the byte limit: kept if a combining mark follows, else the limit is
    /// hit; `usize::MAX` otherwise.
    short_atom_at: usize,
    /// The least output length at which the writer asked what the output
    /// ends with, since [`Self::watch_tail`]; `usize::MAX` if it did not.
    tail_read: usize,
    /// What the output does not keep.
    pub(super) report: LossReport,
    /// The intended LaTeX consumer.
    pub(super) latex_profile: LatexProfile,
    /// The style of each fraction whose rule thickness depends on it.
    pub(super) fraction_styles: std::collections::HashMap<NodeId, (MathStyle, u8)>,
    /// How many nodes and lists the writer is inside, and the most it was.
    nesting: u32,
    pub(super) deepest: u32,
    /// Every control word the writer wrote.
    #[cfg(debug_assertions)]
    words: std::collections::HashSet<String>,
}

/// Negated relations written as `\not` and the relation (`\not\subset` for
/// `\nsubset`).
const NOT_SPELLED: [(&str, &str); 4] = [
    ("nsubset", "subset"),
    ("nsupset", "supset"),
    ("nequiv", "equiv"),
    ("notni", "ni"),
];

/// The empty symbol: `?`'s closing atom without the glyph.
const EMPTY_ATOM: &str = "\\mathclose{}";

/// Whether `ch` after a control word is part of its name: in TeX a letter, in
/// KaTeX also `@`, in XeTeX and LuaTeX also a letter outside ASCII.
#[inline]
fn extends_word(ch: char) -> bool {
    match ch {
        'a'..='z' | 'A'..='Z' | '@' => true,
        _ => !ch.is_ascii() && is_tex_letter(ch),
    }
}

/// Whether `text` ends with a control word.
#[inline]
fn ends_with_word(text: &str) -> bool {
    let is_letter = |byte: &u8| byte.is_ascii_alphabetic() || *byte == b'@';
    text.as_bytes().last().is_some_and(is_letter)
        && text
            .bytes()
            .rposition(|byte| !is_letter(&byte))
            .is_some_and(|at| text.as_bytes()[at] == b'\\' && is_escape(&text[..=at]))
}

/// Whether the backslash `text` ends with starts a control sequence.
fn is_escape(text: &str) -> bool {
    !(text.len() - text.trim_end_matches('\\').len()).is_multiple_of(2)
}

/// The names of the control words in `text`, as the widest lexer reads them.
#[cfg(debug_assertions)]
fn control_words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            rest = &rest[rest.find('\\')? + 1..];
            let end = rest.find(|ch| !extends_word(ch)).unwrap_or(rest.len());
            let (word, after) = rest.split_at(end);
            if !word.is_empty() {
                rest = after;
                return Some(word);
            }
            let mut chars = rest.chars();
            chars.next();
            rest = chars.as_str();
        }
    })
}

/// Some of `text` around the control word `word`.
#[cfg(debug_assertions)]
fn excerpt<'a>(text: &'a str, word: &str) -> &'a str {
    const AROUND: usize = 60;
    let at = text.find(&format!("\\{word}")).unwrap_or(0);
    let boundary = |mut at: usize| {
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let end = (at + word.len() + AROUND).min(text.len());
    &text[boundary(at.saturating_sub(AROUND))..boundary(end)]
}

impl LatexBuffer {
    #[allow(dead_code)]
    pub(super) fn new(
        keep_undefined: bool,
        report: LossReport,
        latex_profile: LatexProfile,
    ) -> Self {
        Self::new_with_limits(keep_undefined, report, latex_profile, None)
    }

    pub(super) fn new_with_limits(
        keep_undefined: bool,
        report: LossReport,
        latex_profile: LatexProfile,
        limits: Option<OutputLimits>,
    ) -> Self {
        Self {
            text: OutputBuffer::new(256, limits.unwrap_or_else(OutputLimits::unlimited)),
            word_end: usize::MAX,
            ordinary_point_end: usize::MAX,
            in_operator_name: false,
            applied_operator: false,
            keep_undefined,
            command_ends: Vec::new(),
            empty_atom_end: usize::MAX,
            short_atom_at: usize::MAX,
            tail_read: usize::MAX,
            report,
            latex_profile,
            fraction_styles: std::collections::HashMap::new(),
            nesting: 0,
            deepest: 0,
            #[cfg(debug_assertions)]
            words: std::collections::HashSet::new(),
        }
    }

    /// Enter a node or a list.
    #[inline]
    pub(super) fn enter(&mut self) {
        self.nesting += 1;
        self.deepest = self.deepest.max(self.nesting);
    }

    /// Leave what [`enter`](Self::enter) entered.
    #[inline]
    pub(super) fn leave(&mut self) {
        self.nesting -= 1;
    }

    /// Note that the writer is asking what the output ends with, as it is
    /// now: output written next depends on the text before it. Every question
    /// whose answer differs after a space and after a `{` must be noted, as
    /// an operator's body written after its space is put in a group without
    /// being written again only when no such question was asked at its start
    /// (`write_bare_body`).
    ///
    /// Such a body follows the space its operator puts before it, and its
    /// own spelling begins with optional spaces and a `{`. The other questions
    /// about the output's end answer the same after that space and after a
    /// `{`, so they are not noted:
    /// - `would_merge_with_buffer` and the `.` after a digit ask whether the
    ///   last character is a letter or digit, which neither is;
    /// - the ``\char`'`` suffix in `escape.rs` and the backslash run of
    ///   `ends_with_control_symbol` need a backslash or backquote before the
    ///   body, and the run stops at the space or brace;
    /// - `appended_ends_with_letter_command` and `ends_with_brace` read only
    ///   the output written since a start of their own;
    /// - the buffer's word, ordinary point, empty-atom and short-atom ends
    ///   are not at a space or a `{`.
    #[inline]
    pub(super) fn note_tail_read(&mut self) {
        self.tail_read = self.tail_read.min(self.text.len());
    }

    /// Start noting where the writer asks what the output ends with; returns
    /// what an enclosing watch noted, for [`Self::unwatch_tail`].
    #[inline]
    pub(super) fn watch_tail(&mut self) -> usize {
        std::mem::replace(&mut self.tail_read, usize::MAX)
    }

    /// End the watch [`Self::watch_tail`] started, handing what it noted to
    /// the enclosing one: the least output length at which the writer asked
    /// what the output ends with, or `usize::MAX`.
    #[inline]
    pub(super) fn unwatch_tail(&mut self, enclosing: usize) -> usize {
        let read = self.tail_read;
        self.tail_read = enclosing.min(read);
        read
    }

    #[inline]
    pub(super) fn stopped(&self) -> bool {
        self.text.stopped()
    }

    /// Write a character that is not the start of a control sequence.
    #[inline]
    pub(super) fn push(&mut self, ch: char) {
        if self.empty_atom_end == self.text.len() && is_combining_mark(ch) {
            self.reopen_empty_atom();
        }
        if self.short_atom_at != usize::MAX {
            self.settle_short_atom(Some(ch));
        }
        let separator = self.word_end == self.text.len() && extends_word(ch);
        if separator {
            self.text.push(' ');
        }
        self.text.push(ch);
    }

    /// Write `text`, which holds the control words in it whole.
    #[inline]
    pub(super) fn push_str(&mut self, text: &str) {
        if self.empty_atom_end == self.text.len() && text.starts_with(is_combining_mark) {
            self.reopen_empty_atom();
        }
        if self.short_atom_at != usize::MAX {
            self.settle_short_atom(text.chars().next());
        }
        if self.word_end == self.text.len() && text.starts_with(extends_word) {
            self.text.push(' ');
        }
        self.record(text);
        self.text.push_str(text);
        if ends_with_word(text) {
            self.word_end = self.text.len();
        }
    }

    /// Write an empty symbol: `?` without its glyph, a closing atom.
    pub(super) fn push_empty_atom(&mut self) {
        if self.short_atom_at != usize::MAX {
            self.settle_short_atom(None);
        }
        if !self.text.stopped() && self.text.room() < EMPTY_ATOM.len() {
            // Only `?` before a combining mark can fit; which it is waits
            // for what follows.
            self.text.push('?');
            if !self.text.stopped() {
                self.short_atom_at = self.text.len() - 1;
            }
            return;
        }
        self.push_str(EMPTY_ATOM);
        if self.text.ends_with(EMPTY_ATOM) {
            self.empty_atom_end = self.text.len();
        }
    }

    /// Settle the `?` at [`Self::short_atom_at`] before `next` is written:
    /// it stays before a combining mark; otherwise the empty atom's
    /// `\mathclose{}` is written, which exceeds the byte limit.
    #[cold]
    #[inline(never)]
    fn settle_short_atom(&mut self, next: Option<char>) {
        let at = std::mem::replace(&mut self.short_atom_at, usize::MAX);
        if at + 1 == self.text.len() && next.is_some_and(is_combining_mark) {
            return;
        }
        if at < self.text.len() {
            self.text.truncate(at);
            self.text.push_str(EMPTY_ATOM);
        }
    }

    /// Respell the empty atom just written as `?`: a combining mark
    /// follows, and after `}` it would make one token with the brace.
    #[cold]
    #[inline(never)]
    fn reopen_empty_atom(&mut self) {
        let start = self.empty_atom_end - EMPTY_ATOM.len();
        self.empty_atom_end = usize::MAX;
        self.text.truncate(start);
        while self.command_ends.last().is_some_and(|&end| end > start) {
            self.command_ends.pop();
        }
        if self.word_end != usize::MAX && self.word_end > start {
            self.word_end = usize::MAX;
        }
        self.text.push('?');
    }

    /// Write `width` times `multiplier` as a decimal number.
    pub(super) fn push_decimal(&mut self, width: Rational, multiplier: u32) {
        let mut decimal = String::new();
        width.write_scaled_decimal(&mut decimal, multiplier);
        self.push_str(&decimal);
    }

    /// Write the control sequence `\name`, or for a negated relation that
    /// neither MathJax nor KaTeX nor amssymb defines, its `\not` form, which
    /// all of them read as that relation.
    #[inline]
    pub(super) fn command(&mut self, name: &str) {
        if let Some(&(_, relation)) = NOT_SPELLED.iter().find(|&&(negated, _)| negated == name) {
            self.command_with_suffix("not", "");
            self.command_with_suffix(relation, "");
            return;
        }
        self.command_with_suffix(name, "");
    }

    /// Write the control sequence `\name` + `suffix`.
    pub(super) fn command_with_suffix(&mut self, name: &str, suffix: &str) {
        if self.short_atom_at != usize::MAX {
            self.settle_short_atom(None);
        }
        let extra = 1 + name.len() + suffix.len();
        if !self.text.fits(extra) {
            return;
        }
        #[cfg(debug_assertions)]
        let start = self.text.len();
        self.text.push('\\');
        self.text.push_str(name);
        self.text.push_str(suffix);
        #[cfg(debug_assertions)]
        {
            let command = self.text[start..].to_owned();
            self.record(&command);
        }
        // A name is a word or one character.
        if self.text.ends_with(extends_word) {
            self.word_end = self.text.len();
        }
    }

    #[cfg(debug_assertions)]
    fn record(&mut self, text: &str) {
        if text.contains('\\') {
            self.words.extend(control_words(text).map(str::to_owned));
        }
    }

    #[cfg(not(debug_assertions))]
    fn record(&mut self, _text: &str) {}

    /// Note the end of an undefined command written live.
    pub(super) fn end_undefined_command(&mut self) {
        self.command_ends.push(self.text.len());
    }

    /// Insert `text`, which starts with no letter and does not end with a
    /// control word, at byte offset `at`, keeping the recorded ends on the
    /// same output.
    pub(super) fn insert_text(&mut self, at: usize, text: &str) {
        if self.short_atom_at != usize::MAX {
            self.settle_short_atom(None);
        }
        if !self.text.fits(text.len()) {
            return;
        }
        debug_assert!(!text.starts_with(extends_word) && !ends_with_word(text));
        self.record(text);
        self.text.insert_str(at, text);
        self.shift_ends(at, text.len() as isize);
    }

    /// Remove a grouping prefix without rewriting what followed it. The
    /// prefix contains no live command ends. Those inside the group still
    /// need their argument boundaries when `finish_result` inserts `\relax`.
    pub(super) fn remove_prefix(&mut self, at: usize, prefix: &str) {
        debug_assert!(self.text[at..].starts_with(prefix));
        debug_assert_eq!(self.short_atom_at, usize::MAX);
        self.text.replace_range(at..at + prefix.len(), "");
        self.shift_ends(at, -(prefix.len() as isize));
    }

    fn shift_ends(&mut self, at: usize, delta: isize) {
        for end in self.command_ends.iter_mut().chain([
            &mut self.word_end,
            &mut self.ordinary_point_end,
            &mut self.empty_atom_end,
        ]) {
            if *end != usize::MAX && *end > at {
                *end = end.checked_add_signed(delta).expect("valid output offset");
            }
        }
    }

    /// Replace the character at byte offset `at` by `text`, which is at least
    /// as long.
    pub(super) fn replace_char(&mut self, at: usize, text: &str) {
        if self.short_atom_at != usize::MAX {
            self.settle_short_atom(None);
        }
        if self.text.stopped() || at > self.text.len() {
            return;
        }
        let len = self.text[at..].chars().next().map_or(0, char::len_utf8);
        if !self.text.fits(text.len().saturating_sub(len)) {
            return;
        }
        self.record(text);
        self.text.replace_range(at..at + len, &text[..len]);
        self.shift_ends(at + len, (text.len() - len) as isize);
        self.text.insert_str(at + len, &text[len..]);
    }

    /// Cut the output back to `len` bytes.
    pub(super) fn truncate_text(&mut self, len: usize) {
        if self.text.stopped() || len > self.text.len() {
            return;
        }
        if self.short_atom_at != usize::MAX && self.short_atom_at >= len {
            self.short_atom_at = usize::MAX;
        }
        self.text.truncate(len);
        self.command_ends.retain(|&end| end <= len);
        if self.ordinary_point_end > len {
            self.ordinary_point_end = usize::MAX;
        }
        if self.empty_atom_end != usize::MAX && self.empty_atom_end > len {
            self.empty_atom_end = usize::MAX;
        }
        self.word_end = if ends_with_word(&self.text) {
            len
        } else {
            usize::MAX
        };
    }

    /// The finished output. After each undefined command, put `\relax`
    /// before a group that would read back as one more of its arguments.
    #[allow(dead_code)]
    pub(super) fn finish(self) -> String {
        self.finish_result()
            .expect("unlimited LaTeX buffer cannot fail")
    }

    pub(super) fn finish_result(mut self) -> crate::Result<String> {
        if self.short_atom_at != usize::MAX {
            self.settle_short_atom(None);
        }
        if self.stopped() {
            return self.text.finish();
        }
        self.command_ends.sort_unstable();
        self.command_ends.dedup();
        for at in std::mem::take(&mut self.command_ends).into_iter().rev() {
            if self.text[at..].trim_start().starts_with('{') {
                self.record("\\relax");
                self.text.insert_str(at, "\\relax");
                if self.stopped() {
                    return self.text.finish();
                }
            }
        }
        #[cfg(debug_assertions)]
        for word in control_words(&self.text) {
            assert!(
                self.words.contains(word),
                "\\{word} in the output is no command the writer wrote: {}",
                excerpt(&self.text, word)
            );
        }
        self.text.finish()
    }
}

impl std::ops::Deref for LatexBuffer {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Write for LatexBuffer {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.push_str(text);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer() -> LatexBuffer {
        LatexBuffer::new(false, LossReport::default(), LatexProfile::KaTeX)
    }

    #[test]
    fn a_letter_never_extends_a_control_word() {
        let mut buf = buffer();
        buf.command("int");
        buf.push_str("");
        buf.push('e');
        buf.push('f');
        buf.push_str(r"\limits");
        buf.push_str("x1");
        buf.push_str("y");
        buf.command("&");
        buf.push('z');
        buf.push_str(r"\\");
        buf.push_str("a");
        buf.push_str(r"\\\a");
        buf.push('@');
        buf.command_with_suffix("big", "l");
        buf.push('(');
        buf.push('b');
        buf.push_str(r"\char`");
        buf.push('c');
        buf.push_str(r"\\b");
        buf.push('d');
        assert_eq!(
            buf.finish(),
            r"\int ef\limits x1y\&z\\a\\\a @\bigl(b\char`c\\bd"
        );
    }

    #[test]
    fn a_letter_outside_ascii_is_separated_and_other_characters_are_not() {
        let written = |text: &str| {
            let mut whole = buffer();
            whole.command("pi");
            whole.push_str(text);
            let mut apart = buffer();
            apart.command("pi");
            text.chars().for_each(|ch| apart.push(ch));
            assert_eq!(&whole[..], &apart[..]);
            whole.finish()
        };
        for text in ["é", "Χx", "ж", "中", "ℝ", "𝐀", "\u{301}"] {
            assert_eq!(written(text), format!(r"\pi {text}"));
        }
        for text in ["∂é", "→", "²", "ⅰ", "①", "。", "\u{A0}", "𝟎"] {
            assert_eq!(written(text), format!(r"\pi{text}"));
        }
    }

    /// Text is added and taken away before the end of the output.
    #[test]
    fn the_end_of_a_control_word_is_followed_through_edits() {
        let mut buf = buffer();
        buf.push('x');
        buf.command("sum");
        buf.insert_text(0, "{");
        buf.insert_text(2, "{}");
        buf.insert_text(1, "{}");
        buf.push('y');
        assert_eq!(&buf[..], r"{{}x{}\sum y");
        buf.truncate_text(buf.len() - 2);
        buf.push('z');
        assert_eq!(&buf[..], r"{{}x{}\sum z");
        buf.truncate_text(buf.len() - 3);
        assert!(buf.ends_with(r"\su"));
        buf.push_str("m");
        assert!(buf.ends_with(r"\su m"));

        let mut buf = buffer();
        buf.push('\u{301}');
        buf.command("sum");
        buf.replace_char(0, &crate::writer::latex::escape::char_code('\u{301}', " "));
        buf.push('y');
        assert_eq!(&buf[..], r"\char769 \sum y");
    }

    /// An empty atom before a combining mark is `?`, after an edit too, and
    /// an undefined command before it keeps its end.
    #[test]
    fn an_empty_atom_is_a_question_mark_before_a_combining_mark() {
        let mut buf = buffer();
        buf.push_empty_atom();
        buf.push('x');
        buf.push_empty_atom();
        buf.push('\u{301}');
        buf.push_empty_atom();
        buf.push_str("\u{20D7}y");
        assert_eq!(buf.finish(), "\\mathclose{}x?\u{301}?\u{20D7}y");

        let mut buf = buffer();
        buf.push('x');
        buf.push_empty_atom();
        buf.insert_text(0, "{");
        buf.push('\u{301}');
        assert_eq!(buf.finish(), "{x?\u{301}");

        let mut buf = buffer();
        buf.push_empty_atom();
        buf.truncate_text(buf.len() - 1);
        buf.push_str("}");
        buf.push('\u{301}');
        assert_eq!(buf.finish(), "\\mathclose{}\u{301}");

        let mut buf = undefined("x");
        buf.push_empty_atom();
        buf.push('\u{301}');
        buf.push_str("{a}");
        assert_eq!(buf.finish(), "x\\foo?\u{301}{a}");
        let mut buf = undefined("x");
        buf.push_empty_atom();
        buf.push_str("{a}");
        assert_eq!(buf.finish(), "x\\foo\\mathclose{}{a}");
    }

    /// A buffer with the undefined command `\foo` after `before`.
    fn undefined(before: &str) -> LatexBuffer {
        let mut buf = LatexBuffer::new(true, LossReport::default(), LatexProfile::KaTeX);
        buf.push_str(before);
        buf.command("foo");
        buf.end_undefined_command();
        buf
    }

    /// The end of an undefined command is followed through edits, too.
    #[test]
    fn a_group_after_an_undefined_command_is_set_apart_after_edits() {
        // (`insert_str` before the command moves its end.)
        let mut buf = undefined("x");
        buf.insert_text(0, "{-}");
        buf.push_str("{a}");
        assert_eq!(buf.finish(), r"{-}x\foo\relax{a}");
        // After it, it does not.
        let mut buf = undefined("x");
        buf.insert_text(buf.len(), "{}");
        assert_eq!(buf.finish(), r"x\foo\relax{}");

        let mut buf = undefined("xy");
        for at in [2, 1, 0] {
            buf.insert_text(at, "{-}");
        }
        buf.push_str("{a}");
        assert_eq!(buf.finish(), r"{-}x{-}y{-}\foo\relax{a}");

        // A command that was cut off has no end.
        let mut buf = undefined("xyz");
        buf.truncate_text(2);
        buf.push_str("12345{a}");
        assert_eq!(buf.finish(), "xy12345{a}");
        let mut buf = undefined("xyz");
        let len = buf.len();
        buf.push_str("{a}");
        buf.truncate_text(len);
        buf.push_str("{b}");
        assert_eq!(buf.finish(), r"xyz\foo\relax{b}");

        // Space does not keep a group from being an argument.
        let mut buf = undefined("");
        buf.push_str("  {a}");
        assert_eq!(buf.finish(), r"\foo\relax  {a}");
        let mut buf = undefined("");
        buf.push_str(" a{b}");
        assert_eq!(buf.finish(), r"\foo a{b}");
    }

    #[test]
    #[cfg(debug_assertions)]
    fn an_excerpt_is_short_and_whole_characters() {
        let text = format!(r"{}\foo{}", "é".repeat(500), "é".repeat(500));
        let shown = excerpt(&text, "foo");
        assert!(shown.contains(r"\foo") && shown.len() < 200);
        assert_eq!(excerpt(r"\foo", "foo"), r"\foo");
        let panic = std::panic::catch_unwind(|| {
            let mut buf = buffer();
            buf.push_str("\\");
            buf.push_str("input");
            buf.push_str(&" é".repeat(500));
            buf.finish()
        })
        .unwrap_err();
        assert!(panic.downcast_ref::<String>().unwrap().len() < 300);
    }

    /// No dangerous command comes out of a command and letters after it.
    #[test]
    fn no_dangerous_command_is_made_of_two_parts() {
        for name in crate::ast::undefined::dangerous_names() {
            for split in 1..name.len() {
                let mut buf = buffer();
                buf.command(&name[..split]);
                buf.push_str(&name[split..]);
                let expected = format!("\\{} {}", &name[..split], &name[split..]);
                if name[..split].ends_with(extends_word) && name[split..].starts_with(extends_word)
                {
                    assert_eq!(buf.finish(), expected);
                }
            }
        }
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic = "no command the writer wrote"]
    fn a_control_word_the_writer_did_not_write_fails_debug_builds() {
        let mut buf = buffer();
        buf.push_str("\\");
        buf.push_str("input");
        buf.finish();
    }
}
