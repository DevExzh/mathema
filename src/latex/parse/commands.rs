//! The commands that [`LatexCompactParser::dispatch_command`] reads with more
//! than a call: each is a method of its own, so that the dispatch, which
//! every command nested in another passes through, keeps a small stack frame.

use super::*;

impl LatexCompactParser {
    /// Phantoms: `\phantom`, `\vphantom`, `\hphantom`.
    pub(super) fn parse_phantom_command<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let (input, arg_id) = self.parse_required_group(input)?;
        let kind = match name {
            "vphantom" => PhantomKind::Vertical,
            "hphantom" => PhantomKind::Horizontal,
            _ => PhantomKind::Full,
        };
        Ok((
            input,
            self.arena.push_node(CompactNode::Phantom(arg_id, kind)),
        ))
    }

    /// `\mathstrut`: a vertical phantom of `(`.
    pub(super) fn parse_mathstrut<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // \mathstrut — zero-width strut; emit as phantom of "("
        let sid = self.arena.push_str("(");
        let inner = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Open, sid));
        Ok((
            input,
            self.arena
                .push_node(CompactNode::Phantom(inner, PhantomKind::Vertical)),
        ))
    }

    /// `\smash[b]{…}`, `\smash[t]{…}` or `\smash{…}`.
    pub(super) fn parse_smash<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // \smash[b]{...} or \smash[t]{...} or \smash{...}
        let (input, _) = ws(input)?;
        let (input, smash_kind) = if let Some(rest) = input.strip_prefix('[') {
            if let Some(end) = rest.find(']') {
                let arg = &rest[..end];
                let kind = match arg {
                    "b" => PhantomKind::SmashBottom,
                    "t" => PhantomKind::SmashTop,
                    _ => PhantomKind::SmashBoth,
                };
                (&rest[end + 1..], kind)
            } else {
                (input, PhantomKind::SmashBoth)
            }
        } else {
            (input, PhantomKind::SmashBoth)
        };
        let (input, arg_id) = self.parse_required_group(input)?;
        Ok((
            input,
            self.arena
                .push_node(CompactNode::Phantom(arg_id, smash_kind)),
        ))
    }

    /// `\tag{…}`: equation metadata, dropped with a warning.
    pub(super) fn parse_tag<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // \tag{...} — scan-consume argument (may contain $...$)
        let (input, _) = ws(input)?;
        let input = input.strip_prefix('*').unwrap_or(input);
        let (input, _) = ws(input)?;
        let input = if let Some(inner) = input.strip_prefix('{') {
            let mut depth = 1u32;
            let mut end = 0;
            for (i, c) in inner.char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i + 1;
                            break;
                        }
                    },
                    _ => {},
                }
            }
            &inner[end..]
        } else {
            input
        };
        self.warn_with_code(
            "\\tag equation metadata was dropped; equation numbering is not represented",
            DiagnosticCode::ReaderInterpretation,
        );
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// `\boxed{…}`, whose argument is mathematics.
    pub(super) fn parse_boxed<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, content) = self.parse_required_group(input)?;
        Ok((input, self.frame(content)))
    }

    /// `\fbox{…}`, whose argument is text.
    pub(super) fn parse_fbox<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, content) = self.parse_box_text(input)?;
        Ok((input, self.frame(content)))
    }

    fn frame(&mut self, content: NodeId) -> NodeId {
        let empty_sid = self.arena.push_str("");
        self.arena.push_node(CompactNode::Boxed {
            content: crate::ast::atoms::ungroup_brace_label(&self.arena, content),
            bg_color: empty_sid,
            border_color: empty_sid,
            shape: BoxShape::Framed,
        })
    }

    /// The math class commands `\mathop`, `\mathrel`, … `\mathinner`.
    pub(super) fn parse_class_command<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let source = input;
        let (input, arg_id) = self.parse_required_group(input)?;
        // `\mathop{⅀}`, and no other spelling of its content.
        if name == "mathop"
            && let CompactNode::Symbol(_, sid) = *self.arena.node(arg_id)
            && let group = source[..source.len() - input.len()].trim()
            && braced(group)
                .unwrap_or(group)
                .trim()
                .chars()
                .eq([UNNAMED_NARY])
        {
            let node = CompactNode::Symbol(SymbolKind::LargeOp, sid);
            return Ok((input, self.arena.push_node(node)));
        }
        if name == "mathord"
            && let Some(node) = self.ordinary_dagger(&source[..source.len() - input.len()], arg_id)
        {
            return Ok((input, node));
        }
        let atom_type = match name {
            "mathop" => MathAtomType::Op,
            "mathrel" => MathAtomType::Rel,
            "mathbin" => MathAtomType::Bin,
            "mathpunct" => MathAtomType::Punct,
            "mathopen" => MathAtomType::Open,
            "mathclose" => MathAtomType::Close,
            "mathinner" => MathAtomType::Inner,
            _ => MathAtomType::Ord,
        };
        Ok((input, self.class_atom(atom_type, arg_id)))
    }

    /// `\middle` outside a `\left`…`\right` pair.
    pub(super) fn parse_bare_middle<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        // Characters that are active script/prime markers in math mode
        // cannot be written as bare delimiters after an atom: a literal
        // `^` would be re-parsed as a superscript marker. Drop the
        // \middle command and let the following marker be parsed as a
        // script on the preceding atom.
        if let Some(ch) = input.chars().next()
            && matches!(ch, '^' | '_' | '\'')
        {
            return Ok((
                input,
                self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
            ));
        }
        let (input, sid) = self.parse_delimiter_into(input)?;
        let ch = self.arena.str_val(sid).chars().next().unwrap_or('\0');
        // Braces may disappear during normalization. Only an enclosing
        // left/right pair gives this delimiter a stable fence context.
        if self.in_left_right {
            return Ok((input, self.arena.push_node(CompactNode::Middle(sid))));
        }
        // The active-character `~` is a non-breaking space in LaTeX, not a
        // delimiter. Treating it as a bare symbol would write a literal `~`
        // that re-parses as a space and breaks round-trip idempotency.
        if ch == '~' {
            return Ok((
                input,
                self.arena
                    .push_node(CompactNode::Space(Rational::new(1, 4))),
            ));
        }
        // A delimiter character that is not a recognized math symbol
        // cannot be written as a bare atom outside a fence without
        // producing unparseable output. Treat the whole \middle as
        // unparseable and stop.
        let symbol = if ch.is_ascii() {
            if !is_symbol_byte(ch as u8) {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Char,
                )));
            }
            self.push_ascii_math_symbol(ch)
        } else {
            // Away from fences `\Arrowvert` is the double bar, as it
            // is as a math character (see `ARROWVERT_DOUBLE`).
            let (ch, sid) = if ch == ARROWVERT_DOUBLE {
                ('\u{2016}', self.push_char_str('\u{2016}'))
            } else {
                (ch, sid)
            };
            // A delimiter whose command is of another class is the ordinary
            // atom of what the command reads, as `\mathord{\rangle}` reads
            // a closing symbol and `\mathord{\bigcap}` an operator: the
            // spelling the writer gives it (`ordinary_class_atom`).
            match crate::unicode::symbols::ordinary_class_atom(ch) {
                Some((_, SymbolKind::LargeOp)) => {
                    let body = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
                    let nary = self.arena.push_node(CompactNode::Nary {
                        op: ch,
                        sub: NodeId::NONE,
                        sup: NodeId::NONE,
                        body,
                        limits: LimitStyle::Default,
                    });
                    self.class_atom(MathAtomType::Ord, nary)
                },
                Some((_, kind)) => {
                    let symbol = self.arena.push_node(CompactNode::Symbol(kind, sid));
                    self.class_atom(MathAtomType::Ord, symbol)
                },
                None => self
                    .arena
                    .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid)),
            }
        };
        Ok((input, symbol))
    }

    /// `\arrayrulecolor{c}` at top level, accepted and ignored.
    pub(super) fn parse_arrayrulecolor<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = self.parse_colortbl_color(input)?;
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// `\empheqset{…}`, accepted and ignored.
    pub(super) fn parse_empheqset<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let input = match crate::latex::capture_braced(input) {
            Some((rest, _)) => rest,
            None => input,
        };
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// `\centernot{…}`: the negated symbol, or the argument struck through.
    pub(super) fn parse_centernot<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, arg_id) = self.parse_required_group(input)?;
        // Prefer a precomposed negated codepoint (e.g. → ↛, = ≠) when
        // one exists: it is correctly centered by the font and round-
        // trips cleanly (↛ → \nrightarrow). Otherwise fall back to a
        // combining-solidus overlay (U+0338).
        if let Some(ch) = self.node_single_char(arg_id)
            && let Some(neg) = centernot_precomposed(ch)
        {
            let sid = self.push_char_str(neg);
            return Ok((
                input,
                self.arena
                    .push_node(CompactNode::Symbol(SymbolKind::Relation, sid)),
            ));
        }
        // Overlay a combining solidus on the argument
        let slash_sid = self.arena.push_str("\u{0338}");
        let slash_id = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Ordinary, slash_sid));
        let children = self.arena.push_children_deferred(&[arg_id, slash_id]);
        Ok((input, self.arena.push_node(CompactNode::Row(children))))
    }

    /// `\href{url}{text}`: the text.
    pub(super) fn parse_href<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // \href{url}{text} — consume url, return text
        let (input, _url_id) = self.parse_required_group(input)?;
        self.warn_with_code(
            "\\href target URL was dropped; only the visible text is rendered",
            DiagnosticCode::ReaderInterpretation,
        );
        self.parse_required_group(input)
    }

    /// `\url{text}`: the text, in monospace.
    pub(super) fn parse_url<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // \url{text} — render as text
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let mut depth = 1u32;
        let mut end = None;
        for (i, c) in input.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                },
                _ => {},
            }
        }
        let Some(end) = end else {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Tag,
            )));
        };
        let text = &input[..end];
        let rest = &input[end + 1..];
        let sid = self.arena.push_str(text);
        Ok((
            rest,
            self.arena
                .push_node(CompactNode::Text(TextStyle::Monospace, sid)),
        ))
    }

    /// `\htmlId{id}{content}` and the like: the content.
    pub(super) fn parse_html_attribute<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        // \htmlId{id}{content} — consume attribute arg, return content
        let (input, _attr_id) = self.parse_required_group(input)?;
        self.warn_with_code(
            format!("\\{name} attribute was dropped; only the content is rendered"),
            DiagnosticCode::ReaderInterpretation,
        );
        self.parse_required_group(input)
    }

    /// `\includegraphics[…]{…}`, dropped with a warning.
    pub(super) fn parse_includegraphics<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        // Optional [options]
        let input = if input.starts_with('[') {
            if let Some(end) = input.find(']') {
                &input[end + 1..]
            } else {
                input
            }
        } else {
            input
        };
        let (input, _) = self.parse_required_group(input)?;
        self.warn_with_code(
            "\\includegraphics was dropped; images are not rendered in math output",
            DiagnosticCode::ReaderInterpretation,
        );
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// `\TeX`.
    pub(super) fn parse_tex_logo<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let sid = self.arena.push_str("TeX");
        Ok((
            input,
            self.arena
                .push_node(CompactNode::Text(TextStyle::Normal, sid)),
        ))
    }

    /// `\LaTeX`.
    pub(super) fn parse_latex_logo<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let sid = self.arena.push_str("LaTeX");
        Ok((
            input,
            self.arena
                .push_node(CompactNode::Text(TextStyle::Normal, sid)),
        ))
    }

    /// `\KaTeX`.
    pub(super) fn parse_katex_logo<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let sid = self.arena.push_str("KaTeX");
        Ok((
            input,
            self.arena
                .push_node(CompactNode::Text(TextStyle::Normal, sid)),
        ))
    }

    /// `\idotsint`: ∫⋯∫.
    pub(super) fn parse_idotsint<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let int_sid = self.push_char_str('\u{222B}');
        let dots_sid = self.push_char_str('\u{22EF}');
        let int1 = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::LargeOp, int_sid));
        let dots = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Ordinary, dots_sid));
        let int_sid2 = self.push_char_str('\u{222B}');
        let int2 = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::LargeOp, int_sid2));
        let children = self.arena.push_children_deferred(&[int1, dots, int2]);
        Ok((input, self.arena.push_node(CompactNode::Row(children))))
    }

    /// `\cline` outside a row boundary, dropped with a warning.
    pub(super) fn parse_bare_cline<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = take_cline_range(input);
        self.warn_with_code(
            "\\cline outside a row boundary was dropped",
            DiagnosticCode::ReaderInterpretation,
        );
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// `\label{…}`, dropped with a warning.
    pub(super) fn parse_label<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = self.parse_required_group(input)?;
        self.warn_with_code(
            "\\label equation metadata was dropped; cross-reference labels are not represented",
            DiagnosticCode::ReaderInterpretation,
        );
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// `\mathchoice{D}{T}{S}{SS}`: all four branches.
    pub(super) fn parse_mathchoice<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // \mathchoice{D}{T}{S}{SS} — store all four branches
        let (input, display_id) = self.parse_required_group(input)?;
        let (input, text_id) = self.parse_required_group(input)?;
        let (input, script_id) = self.parse_required_group(input)?;
        let (input, sscript_id) = self.parse_required_group(input)?;
        Ok((
            input,
            self.arena.push_node(CompactNode::MathChoice {
                display: display_id,
                text: text_id,
                script: script_id,
                script_script: sscript_id,
            }),
        ))
    }

    /// `\intop` and `\ointop`: integrals with limits above and below in display.
    pub(super) fn parse_bare_integral<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let op = crate::unicode::symbols::bare_integral_char(name).unwrap_or('\u{222B}');
        let sid = self.push_char_str(op);
        let id = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::LargeOp, sid));
        self.bare_integral = Some(id);
        Ok((input, id))
    }

    /// `\angl{n}` and `\angln`: the actuarial angle.
    pub(super) fn parse_angl<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        // \angl{n} is the actuarial angle enclosure: a top and right
        // rule around the argument.
        if name == "angln" {
            let n = self.arena.push_str("n");
            let content_id = self
                .arena
                .push_node(CompactNode::Text(TextStyle::Normal, n));
            return Ok((
                input,
                self.arena.push_node(CompactNode::Actuarial {
                    content: content_id,
                    text_mode: true,
                }),
            ));
        }
        let (rest, content) = self.parse_hbox_argument(input)?;
        Ok((
            rest,
            self.arena.push_node(CompactNode::Actuarial {
                content,
                text_mode: true,
            }),
        ))
    }

    /// `\phase{angle}`.
    pub(super) fn parse_phase<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // \phase{angle} — render as underline with angle content
        let (input, content_id) = self.parse_required_group(input)?;
        let angle_sid = self.arena.push_str("\u{2220}");
        let angle_id = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Ordinary, angle_sid));
        let children = self.arena.push_children_deferred(&[angle_id, content_id]);
        Ok((input, self.arena.push_node(CompactNode::Row(children))))
    }

    /// Any other command: a symbol, an n-ary or named operator, a package symbol,
    /// `\delimiter`, or an undefined command.
    pub(super) fn parse_command_symbol<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        if let Some((unicode, kind)) = lookup_command(name) {
            if kind == SymbolKind::LargeOp {
                // N-ary operator (sum, prod, int, etc.)
                let sid = self.push_char_str(unicode);
                Ok((
                    input,
                    self.arena
                        .push_node(CompactNode::Symbol(SymbolKind::LargeOp, sid)),
                ))
            } else if kind == SymbolKind::Alphabetic {
                let sid = self.push_char_str(unicode);
                Ok((input, self.arena.push_node(CompactNode::Identifier(sid))))
            } else {
                let sid = self.push_char_str(unicode);
                Ok((input, self.arena.push_node(CompactNode::Symbol(kind, sid))))
            }
        } else if is_operator_command(name) {
            // Named operators (sin, cos, lim, ...)
            let limit_style = if operator_has_limits(name) {
                LimitStyle::Default
            } else {
                LimitStyle::SubSup
            };
            // amsmath's aliases carry an internal thin mathematical
            // space. Keep it in the operator name so MathML and the
            // layout engine see the same spacing as `arg\,min`.
            let canonical_name = match name {
                "argmin" => "arg\u{2009}min",
                "argmax" => "arg\u{2009}max",
                _ => crate::unicode::symbols::compound_limit_name(name).unwrap_or(name),
            };
            let sid = self.arena.push_str(canonical_name);
            Ok((
                input,
                self.arena.push_node(CompactNode::Operator {
                    name: sid,
                    limits: limit_style,
                }),
            ))
        } else if let Some((unicode, kind)) = crate::latex::packages::lookup_package_symbol(name) {
            // Package-contributed symbol (consulted only after the core
            // PHF tables miss, so it cannot shadow a core symbol).
            let sid = self.arena.push_str(unicode);
            if kind == SymbolKind::Alphabetic {
                Ok((input, self.arena.push_node(CompactNode::Identifier(sid))))
            } else {
                Ok((input, self.arena.push_node(CompactNode::Symbol(kind, sid))))
            }
        } else if name == "delimiter"
            && let Some(parsed) = self.delimiter_symbol(input, name)
        {
            Ok(parsed)
        } else {
            self.undefined_command(input, name)
        }
    }
}
