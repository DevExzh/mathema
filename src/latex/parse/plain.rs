//! Plain TeX's and LaTeX's older spellings of tables, roots and boxes, whose
//! arguments are delimited by a word or a group instead of an environment:
//! `\matrix{a&b\cr c&d}`, `\root 3\of x`, `\buildrel a\over b`, `\raise 2pt\hbox{x}`.

use super::*;

impl LatexCompactParser {
    /// `\matrix`, `\pmatrix`, `\cases`, `\displaylines` and `\eqalign` with
    /// rows in a group.
    pub(super) fn parse_plain_table<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, body) = braced_text(input)?;
        if self.command_depth >= MAX_PARSE_DEPTH {
            return Err(self.structural_limit(input));
        }
        self.command_depth += 1;
        let parsed = self.parse_table_body(body);
        self.command_depth -= 1;
        let (tail, mut rows) = parsed?;
        if !tail.trim_start().is_empty() {
            // At the command, whose argument it is in.
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Eof,
            )));
        }
        let id = match name {
            "cases" => self.finish_cases(rows, name),
            "eqalign" => self.finish_align(rows),
            "displaylines" => {
                self.apply_table_cell_style(&mut rows, 0);
                self.build_array_with_spacing(&[ColumnAlign::Center], rows, 100, true, 0, 0, false)
            },
            _ => self.finish_matrix(rows, name, ColumnAlign::Center, MatrixKind::Matrix),
        };
        Ok((input, id))
    }

    /// `\root n\of{x}`.
    pub(super) fn parse_plain_root<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, index) = delimited_argument(input, "of")?;
        let index = self.parse_whole_argument(index)?;
        let (input, radicand) = self.parse_required_group(input)?;
        Ok((
            input,
            self.arena.push_node(CompactNode::Root { index, radicand }),
        ))
    }

    /// `\buildrel a\over b`: `\mathrel{\mathop{b}\limits^{a}}`.
    pub(super) fn parse_buildrel<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, over) = delimited_argument(input, "over")?;
        let over = self.parse_whole_argument(over)?;
        let (input, base) = self.parse_required_group(input)?;
        let content = self.arena.push_node(CompactNode::Overscript {
            base,
            over,
            movable_limits: false,
        });
        Ok((
            input,
            self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Rel,
                content,
            }),
        ))
    }

    /// `\raise 2pt\hbox{x}` and `\lower 2pt\hbox{x}`.
    pub(super) fn parse_raise<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, shift) = dimension::width(input)?;
        let (input, content) = self.parse_required_group(input)?;
        Ok((
            input,
            self.arena.push_node(CompactNode::RaiseBox {
                shift: if name == "lower" {
                    Rational {
                        num: shift.num.saturating_neg(),
                        den: shift.den,
                    }
                } else {
                    shift
                },
                height: Rational::zero(),
                depth: Rational::zero(),
                extents: 0,
                content,
            }),
        ))
    }

    /// `\smallint`: the integral sign of the size of a letter, an operator.
    pub(super) fn parse_smallint<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let sign = self.push_char_str('\u{222B}');
        let content = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sign));
        Ok((
            input,
            self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Op,
                content,
            }),
        ))
    }

    /// amsmath's `\leftroot{n}` and `\uproot{n}` move the index of a root by
    /// hand, which no tree or other format holds.
    pub(super) fn parse_move_root<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, _) = braced_text(input)?;
        self.warn_with_code(
            format!("\\{name} was dropped; the index of a root has its usual place"),
            DiagnosticCode::ReaderInterpretation,
        );
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// The nodes of a command that is short for other ones. A macro would put
    /// them in text too, where LaTeX has none of them.
    pub(super) fn parse_definition(&mut self, body: &'static str) -> NodeId {
        self.parse_whole_argument(body)
            .unwrap_or_else(|_| self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)))
    }

    /// Parse all of `source`, a part of the input, as one argument.
    fn parse_whole_argument<'a>(
        &mut self,
        source: &'a str,
    ) -> std::result::Result<NodeId, nom::Err<nom::error::Error<&'a str>>> {
        let (rest, ids) = self.parse_node_list(source)?;
        if !rest.trim_start().is_empty() {
            return Err(nom::Err::Error(nom::error::Error::new(
                rest,
                nom::error::ErrorKind::Eof,
            )));
        }
        Ok(self.flatten_single(&ids))
    }
}

/// Split `input` at the control word that delimits an argument, outside
/// groups: the rest after the word, and the argument.
fn delimited_argument<'a>(input: &'a str, word: &str) -> IResult<&'a str, &'a str> {
    let bytes = input.as_bytes();
    let (mut at, mut depth) = (0, 0usize);
    while at < bytes.len() {
        match bytes[at] {
            b'{' => depth += 1,
            b'}' if depth == 0 => break,
            b'}' => depth -= 1,
            b'\\' => {
                if depth == 0
                    && let Some(rest) = strip_control_word(&input[at..], word)
                {
                    return Ok((rest, &input[..at]));
                }
                // The character after a backslash is part of the command.
                at += 1;
            },
            _ => {},
        }
        at += 1;
    }
    Err(nom::Err::Error(nom::error::Error::new(
        input,
        nom::error::ErrorKind::Tag,
    )))
}

/// The input after the `[width][position]` of `\framebox` and `\makebox`:
/// a box here has the width of its content.
pub(super) fn skip_box_options(mut input: &str) -> &str {
    for _ in 0..2 {
        let start = input.trim_start();
        let Some((_, rest)) = start
            .strip_prefix('[')
            .and_then(|option| option.split_once(']'))
        else {
            break;
        };
        input = rest;
    }
    input
}
