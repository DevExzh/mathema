//! Content MathML → Presentation conversion.
//!
//! Content MathML (`<apply>`, `<ci>`, `<cn>`, `<plus/>`, `<sin/>`, …) describes
//! the *meaning* of an expression rather than its layout. This module lowers
//! the content forms found in the W3C MathML test suite into the same compact
//! presentation AST produced by the presentation-MathML path, so they flow
//! through the existing layout/render pipeline unchanged.
//!
//! The conversion is intentionally pragmatic: it covers the operators,
//! functions, qualifiers, and containers of MathML 3 chapter 4 (and the
//! common Strict Content `<csymbol cd=…>` spellings of the same operators).
//! Anything it cannot represent is either kept visibly or reported:
//!
//! - an unknown element in a Content position becomes a named function
//!   application (`\operatorname{foo}(x)`) with a warning that names it;
//! - every qualifier (`bvar`, `lowlimit`, `uplimit`, `interval`, `condition`,
//!   `domainofapplication`, `degree`, `logbase`, `momentabout`) is either
//!   used by the operator's presentation, shown as a script on the operator,
//!   or reported as dropped;
//! - operands beyond an operator's arity are kept visibly and reported.

use crate::unicode::fonts::{is_lone_greek_capital, italic_greek_capitals};
use crate::unicode::operators::is_ordinary_symbol;
use quick_xml::events::Event;
use smallvec::SmallVec;
use std::borrow::Cow;

use super::{MathmlCompactParser, get_attr};
use crate::ast::compact::{CompactNode, NodeId};
use crate::ast::{AccentPosition, FractionKind, LimitStyle, SymbolKind, TextStyle};
use crate::error::Result;

/// The head operator of an `<apply>` (or `<reln>`).
enum COp {
    /// A recognised content operator token, e.g. `plus`, `sin`, `int`, with
    /// its `type` attribute when that changes the meaning (`tendsto`).
    Token {
        name: String,
        variant: Option<String>,
    },
    /// A mapped OpenMath symbol, whose dictionary fixes its signature.
    Strict {
        token: &'static str,
        name: String,
        arity: Option<usize>,
    },
    /// An operator that is itself an expression (user function `<ci>f</ci>`,
    /// `<csymbol>`, `<fn>`, or a nested `<apply>` such as an inverse).
    Func(NodeId),
}

/// A token or separated part of a number can supply its own presentation.
enum TokenContent<'a> {
    Text(Cow<'a, str>),
    Markup(NodeId),
}

/// Accumulated operands and qualifiers. Each open container owns one of these
/// and lends it to the child reader while parsing nested applications.
#[derive(Default)]
struct Applied {
    args: Vec<NodeId>,
    bvars: Vec<NodeId>,
    /// A degree attached to each corresponding `<bvar>`, when present.
    /// Content MathML puts derivative order in the bvar itself for the
    /// ordinary `diff` form; keeping it parallel to `bvars` avoids losing it
    /// while the other bound-variable users continue to use just the name.
    bvar_degrees: Vec<Option<NodeId>>,
    lowlimit: Option<NodeId>,
    uplimit: Option<NodeId>,
    degree: Option<NodeId>,
    logbase: Option<NodeId>,
    conditions: Vec<NodeId>,
    domains: Vec<NodeId>,
    momentabout: Option<NodeId>,
    interval: Option<NodeId>,
    /// Only leading intervals can qualify a range. The last operand is the body.
    leading_intervals: usize,
    /// A partial derivative's function form requires an actual Content list.
    first_arg_is_list: bool,
}

impl Applied {
    fn claim_intervals(&mut self, ranged_operator: bool) {
        if self.leading_intervals != 0 && (ranged_operator || self.has_range_qualifiers()) {
            let count = self
                .leading_intervals
                .min(self.args.len().saturating_sub(1));
            let mut intervals = self.args.drain(..count);
            self.interval = intervals.next();
            self.domains.extend(intervals);
        }
    }

    /// Whether any qualifier that describes a range of a bound variable is
    /// present. These make an n-ary operator a "big" operator.
    fn has_range_qualifiers(&self) -> bool {
        !self.bvars.is_empty()
            || self.lowlimit.is_some()
            || self.uplimit.is_some()
            || !self.conditions.is_empty()
            || !self.domains.is_empty()
            || self.interval.is_some()
    }

    fn has_qualifiers(&self) -> bool {
        self.has_range_qualifiers()
            || self.degree.is_some()
            || self.logbase.is_some()
            || self.momentabout.is_some()
    }

    /// Names of the qualifiers no lowering consumed.
    fn unused_qualifiers(&self) -> SmallVec<[&'static str; 4]> {
        let mut unused = SmallVec::new();
        if !self.bvars.is_empty() {
            unused.push("bvar");
        }
        if self.bvar_degrees.iter().any(Option::is_some) {
            unused.push("degree");
        }
        for (present, name) in [
            (self.lowlimit.is_some(), "lowlimit"),
            (self.uplimit.is_some(), "uplimit"),
            (self.interval.is_some(), "interval"),
            (!self.conditions.is_empty(), "condition"),
            (!self.domains.is_empty(), "domainofapplication"),
            (self.degree.is_some(), "degree"),
            (self.logbase.is_some(), "logbase"),
            (self.momentabout.is_some(), "momentabout"),
        ] {
            if present && !unused.contains(&name) {
                unused.push(name);
            }
        }
        unused
    }
}

/// A sum has separate limit scripts, an integral also names its variables in
/// its differentials, and a binder needs one predicate describing its domain.
#[derive(Clone, Copy)]
enum RangeNotation {
    Limits,
    Integral,
    Predicate { show_vars: bool },
}

/// Precedence and associativity class for an infix Content MathML operator.
/// The class is also used to classify a previously lowered child row, so one
/// table controls all grouping decisions instead of each operator family
/// carrying its own list of symbols.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InfixClass {
    Unary,
    Add,
    Subtract,
    Multiply,
    LinearAlgebraProduct,
    Relation,
    LogicOr,
    LogicXor,
    LogicAnd,
    SetUnion,
    SetDifference,
    SetIntersect,
    Compose,
}

impl InfixClass {
    fn precedence(self) -> u8 {
        match self {
            Self::Relation => 10,
            Self::LogicOr => 20,
            Self::LogicXor => 25,
            Self::LogicAnd => 30,
            Self::SetUnion => 35,
            Self::SetDifference => 36,
            Self::SetIntersect => 40,
            Self::Add | Self::Subtract => 50,
            Self::Multiply | Self::LinearAlgebraProduct => 60,
            Self::Unary => 70,
            Self::Compose => 75,
        }
    }
}

#[derive(Clone, Copy)]
struct InfixSpec {
    symbol: &'static str,
    kind: SymbolKind,
    class: InfixClass,
}

/// Returns `true` for element names that are Content MathML constructs handled
/// here (so the presentation parser can delegate to us).
pub(super) fn is_content_element(name: &str) -> bool {
    matches!(
        name,
        "apply"
            | "reln"
            | "fn"
            | "ci"
            | "cn"
            | "csymbol"
            | "bvar"
            | "lowlimit"
            | "uplimit"
            | "degree"
            | "logbase"
            | "condition"
            | "domainofapplication"
            | "momentabout"
            | "interval"
            | "set"
            | "list"
            | "vector"
            | "matrix"
            | "matrixrow"
            | "piecewise"
            | "piece"
            | "otherwise"
            | "lambda"
            | "bind"
            | "share"
            | "declare"
            | "sep"
    ) || content_constant(name).is_some()
        || is_op_token(name)
}

/// Presentation (and Content leaf) element names the presentation parser
/// already handles. Any other element met where Content MathML expects an
/// operator or operand is unknown and is lowered by
/// `unknown_content_element`.
fn is_known_element(name: &str) -> bool {
    is_content_element(name)
        || matches!(
            name,
            "math"
                | "mi"
                | "mn"
                | "mo"
                | "mtext"
                | "mspace"
                | "ms"
                | "mglyph"
                | "mrow"
                | "mfrac"
                | "msqrt"
                | "mroot"
                | "mstyle"
                | "merror"
                | "mpadded"
                | "mphantom"
                | "mfenced"
                | "menclose"
                | "msub"
                | "msup"
                | "msubsup"
                | "munder"
                | "mover"
                | "munderover"
                | "mmultiscripts"
                | "mprescripts"
                | "none"
                | "mtable"
                | "mlabeledtr"
                | "mtr"
                | "mtd"
                | "maligngroup"
                | "malignmark"
                | "mstack"
                | "mlongdiv"
                | "msgroup"
                | "msrow"
                | "mscarries"
                | "mscarry"
                | "msline"
                | "maction"
                | "semantics"
                | "annotation"
                | "annotation-xml"
                | "cs"
                | "cbytes"
                | "cerror"
        )
}

/// Whether `name` is a well-formed XML local name (`NCName`), so that an
/// unknown element can be named in the output.
fn is_element_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.' | '\u{B7}'))
}

/// The MathML 3 element equivalent of a Strict Content `<csymbol>` from a
/// standard OpenMath content dictionary, when the two take the same
/// arguments (MathML 3 §4.2.3 and chapter 4.3–4.4 "Strict Content"
/// equivalents). Symbols whose Strict form takes different arguments
/// (`arith1 root`, `transc1 log`, `calculus1 int`, …) are not listed and stay
/// ordinary identifiers.
fn strict_content_symbol(cd: &str, name: &str) -> Option<&'static str> {
    Some(match (cd, name) {
        ("arith1", "plus") => "plus",
        ("arith1", "minus") => "minus",
        ("arith1", "unary_minus") => "unary_minus",
        ("arith1", "times") => "times",
        ("arith1", "divide") => "divide",
        ("arith1", "power") => "power",
        ("arith1", "abs") => "abs",
        ("arith1", "gcd") => "gcd",
        ("arith1", "lcm") => "lcm",
        ("transc1", "sin") => "sin",
        ("transc1", "cos") => "cos",
        ("transc1", "tan") => "tan",
        ("transc1", "sec") => "sec",
        ("transc1", "csc") => "csc",
        ("transc1", "cot") => "cot",
        ("transc1", "sinh") => "sinh",
        ("transc1", "cosh") => "cosh",
        ("transc1", "tanh") => "tanh",
        ("transc1", "sech") => "sech",
        ("transc1", "csch") => "csch",
        ("transc1", "coth") => "coth",
        ("transc1", "arcsin") => "arcsin",
        ("transc1", "arccos") => "arccos",
        ("transc1", "arctan") => "arctan",
        ("transc1", "arcsec") => "arcsec",
        ("transc1", "arccsc") => "arccsc",
        ("transc1", "arccot") => "arccot",
        ("transc1", "arcsinh") => "arcsinh",
        ("transc1", "arccosh") => "arccosh",
        ("transc1", "arctanh") => "arctanh",
        ("transc1", "arcsech") => "arcsech",
        ("transc1", "arccsch") => "arccsch",
        ("transc1", "arccoth") => "arccoth",
        ("transc1", "exp") => "exp",
        ("transc1", "ln") => "ln",
        ("relation1", "eq") => "eq",
        ("relation1", "neq") => "neq",
        ("relation1", "lt") => "lt",
        ("relation1", "gt") => "gt",
        ("relation1", "leq") => "leq",
        ("relation1", "geq") => "geq",
        ("relation1", "approx") => "approx",
        ("logic1", "and") => "and",
        ("logic1", "or") => "or",
        ("logic1", "xor") => "xor",
        ("logic1", "not") => "not",
        ("logic1", "implies") => "implies",
        ("logic1", "equivalent") => "equivalent",
        ("logic1", "true") => "true",
        ("logic1", "false") => "false",
        ("quant1", "forall") => "forall",
        ("quant1", "exists") => "exists",
        ("set1", "in") => "in",
        ("set1", "notin") => "notin",
        ("set1", "subset") => "subset",
        ("set1", "prsubset") => "prsubset",
        ("set1", "notsubset") => "notsubset",
        ("set1", "notprsubset") => "notprsubset",
        ("set1", "union") => "union",
        ("set1", "intersect") => "intersect",
        ("set1", "setdiff") => "setdiff",
        ("set1", "cartesian_product") => "cartesianproduct",
        ("set1", "size") => "card",
        ("set1", "emptyset") => "emptyset",
        ("rounding1", "floor") => "floor",
        ("rounding1", "ceiling") => "ceiling",
        ("complex1", "real") => "real",
        ("complex1", "imaginary") => "imaginary",
        ("complex1", "conjugate") => "conjugate",
        ("complex1", "argument") => "arg",
        ("integer1", "factorof") => "factorof",
        ("integer1", "factorial") => "factorial",
        ("integer1", "quotient") => "quotient",
        ("integer1", "remainder") => "rem",
        ("minmax1", "max") => "max",
        ("minmax1", "min") => "min",
        ("s_data1", "mean") => "mean",
        ("s_data1", "sdev") => "sdev",
        ("s_data1", "variance") => "variance",
        ("s_data1", "median") => "median",
        ("s_data1", "mode") => "mode",
        ("linalg1", "determinant") => "determinant",
        ("linalg1", "transpose") => "transpose",
        ("linalg1", "vectorproduct") => "vectorproduct",
        ("linalg1", "scalarproduct") => "scalarproduct",
        ("linalg1", "outerproduct") => "outerproduct",
        ("veccalc1", "divergence") => "divergence",
        ("veccalc1", "grad") => "grad",
        ("veccalc1", "curl") => "curl",
        ("veccalc1", "Laplacian") => "laplacian",
        ("fns1", "inverse") => "inverse",
        ("fns1", "domain") => "domain",
        ("fns1", "range") => "codomain",
        ("fns1", "image") => "image",
        ("fns1", "identity") => "ident",
        ("fns1", "left_compose") => "compose",
        ("fns1", "lambda") => "lambda",
        ("nums1", "pi") => "pi",
        ("nums1", "e") => "exponentiale",
        ("nums1", "i") => "imaginaryi",
        ("nums1", "infinity") => "infinity",
        ("nums1", "NaN") => "notanumber",
        ("nums1", "gamma") => "eulergamma",
        ("setname1", "N") => "naturalnumbers",
        ("setname1", "Z") => "integers",
        ("setname1", "Q") => "rationals",
        ("setname1", "R") => "reals",
        ("setname1", "C") => "complexes",
        ("setname1", "P") => "primes",
        _ => return None,
    })
}

/// Shared fixed-arity forms. Native MathML also admits unary minus, which
/// is dispatched before its binary spelling.
fn fixed_arity(token: &str) -> Option<usize> {
    match token {
        "minus" | "divide" | "power" | "quotient" | "rem" | "neq" | "approx" | "tendsto" | "in"
        | "notin" | "notsubset" | "notprsubset" | "setdiff" | "implies" | "equivalent"
        | "factorof" | "vectorproduct" | "scalarproduct" | "outerproduct" => Some(2),
        "factorial" | "not" => Some(1),
        _ => None,
    }
}

/// Some mapped OpenMath symbols have stricter signatures than their
/// MathML counterparts, e.g. relation1.eq and set1.subset are binary.
fn strict_arity(cd: &str, token: &str) -> Option<usize> {
    match (cd, token) {
        ("transc1" | "complex1" | "rounding1" | "veccalc1" | "minmax1", _)
        | ("arith1", "unary_minus" | "abs")
        | ("set1", "card")
        | ("linalg1", "determinant" | "transpose")
        | ("fns1", "domain" | "codomain" | "image" | "inverse" | "ident") => Some(1),
        ("relation1", _) | ("set1", "subset" | "prsubset") | ("fns1", "compose") => Some(2),
        _ => fixed_arity(token),
    }
}

/// Operators whose application to bound variables and qualifiers is a "big"
/// operator (MathML 3 §4.3.4.4 "n-ary operators with qualifiers"), with the
/// large-operator character that presents it.
fn big_operator(token: &str) -> Option<char> {
    Some(match token {
        "sum" | "plus" => '\u{2211}',
        "product" | "times" => '\u{220F}',
        "union" => '\u{22C3}',
        "intersect" => '\u{22C2}',
        "and" => '\u{22C0}',
        "or" => '\u{22C1}',
        _ => return None,
    })
}

/// Named n-ary operators that MathML 3 allows with a bound variable and
/// condition, and whose qualifier is conventionally written beneath the name
/// (`max_{x∈S} f(x)`).
fn qualified_named_operator(token: &str) -> bool {
    matches!(
        token,
        "max" | "min" | "gcd" | "lcm" | "mean" | "median" | "mode"
    )
}

/// Constant/identifier tokens (empty elements) → (text, kind).
fn content_constant(name: &str) -> Option<(&'static str, SymbolKind)> {
    use SymbolKind::*;
    Some(match name {
        "pi" => ("\u{03C0}", Alphabetic),
        "exponentiale" => ("\u{2147}", Alphabetic), // ⅇ
        "imaginaryi" => ("\u{2148}", Alphabetic),   // ⅈ
        "gamma" | "eulergamma" => ("\u{03B3}", Alphabetic),
        "infinity" => ("\u{221E}", Ordinary),
        "notanumber" => ("NaN", Ordinary),
        "true" => ("true", Ordinary),
        "false" => ("false", Ordinary),
        "emptyset" => ("\u{2205}", Ordinary),
        "integers" => ("\u{2124}", Alphabetic),       // ℤ
        "reals" => ("\u{211D}", Alphabetic),          // ℝ
        "rationals" => ("\u{211A}", Alphabetic),      // ℚ
        "naturalnumbers" => ("\u{2115}", Alphabetic), // ℕ
        "complexes" => ("\u{2102}", Alphabetic),      // ℂ
        "primes" => ("\u{2119}", Alphabetic),         // ℙ
        _ => return None,
    })
}

/// Operator tokens that may head an `<apply>`.
fn is_op_token(name: &str) -> bool {
    matches!(
        name,
        "plus"
            | "minus"
            | "times"
            | "divide"
            | "power"
            | "root"
            | "rem"
            | "quotient"
            | "max"
            | "min"
            | "gcd"
            | "lcm"
            | "factorial"
            | "abs"
            | "floor"
            | "ceiling"
            | "conjugate"
            | "real"
            | "imaginary"
            | "arg"
            | "exp"
            | "ln"
            | "log"
            | "sin"
            | "cos"
            | "tan"
            | "sec"
            | "csc"
            | "cot"
            | "sinh"
            | "cosh"
            | "tanh"
            | "sech"
            | "csch"
            | "coth"
            | "arcsin"
            | "arccos"
            | "arctan"
            | "arccot"
            | "arcsec"
            | "arccsc"
            | "arcsinh"
            | "arccosh"
            | "arctanh"
            | "arccoth"
            | "arcsech"
            | "arccsch"
            | "eq"
            | "neq"
            | "lt"
            | "gt"
            | "leq"
            | "geq"
            | "equivalent"
            | "approx"
            | "factorof"
            | "tendsto"
            | "and"
            | "or"
            | "xor"
            | "not"
            | "implies"
            | "forall"
            | "exists"
            | "in"
            | "notin"
            | "subset"
            | "prsubset"
            | "notsubset"
            | "notprsubset"
            | "union"
            | "intersect"
            | "setdiff"
            | "cartesianproduct"
            | "compose"
            | "int"
            | "sum"
            | "product"
            | "limit"
            | "diff"
            | "partialdiff"
            | "grad"
            | "divergence"
            | "curl"
            | "laplacian"
            | "determinant"
            | "transpose"
            | "inverse"
            | "ident"
            | "vectorproduct"
            | "scalarproduct"
            | "outerproduct"
            | "selector"
            | "domain"
            | "codomain"
            | "image"
            | "mean"
            | "sdev"
            | "variance"
            | "median"
            | "mode"
            | "moment"
            | "momentabout"
            | "card"
    )
}

/// Validate the digit spelling of a base-qualified Content MathML integer.
/// MathML permits an optional sign, followed by alphanumeric digits whose
/// values must fit the declared radix.
fn valid_based_integer_literal(value: &str, base: u32) -> bool {
    let digits = value
        .strip_prefix('+')
        .or_else(|| value.strip_prefix('-'))
        .unwrap_or(value);
    !digits.is_empty()
        && digits.chars().all(|ch| {
            let value = match ch {
                '0'..='9' => u32::from(ch as u8 - b'0'),
                'A'..='Z' => u32::from(ch as u8 - b'A') + 10,
                'a'..='z' => u32::from(ch as u8 - b'a') + 10,
                _ => return false,
            };
            value < base
        })
}

impl<'a> MathmlCompactParser<'a> {
    // ── tiny constructors ──────────────────────────────────────────────
    fn c_ident(&mut self, s: &str) -> NodeId {
        if is_ordinary_symbol(s) {
            return self.c_sym(s, SymbolKind::Ordinary);
        }
        // As for `<mi>`, a lone letter is italic.
        let sid = match is_lone_greek_capital(s) {
            true => self.arena.push_str(&italic_greek_capitals(s)),
            false => self.arena.push_str(s),
        };
        self.arena.push_node(CompactNode::Identifier(sid))
    }
    /// A constant; a word (`true`) is upright.
    fn c_constant(&mut self, text: &str, kind: SymbolKind) -> NodeId {
        if text.len() > 1 && text.is_ascii() {
            return self.c_op_named(text);
        }
        self.c_sym(text, kind)
    }
    fn c_num(&mut self, s: &str) -> NodeId {
        let sid = self.arena.push_str(s);
        self.arena.push_node(CompactNode::Number(sid))
    }
    fn c_sym(&mut self, s: &str, kind: SymbolKind) -> NodeId {
        let sid = self.arena.push_str(s);
        self.arena.push_node(CompactNode::Symbol(kind, sid))
    }
    fn c_op_named(&mut self, s: &str) -> NodeId {
        let name = self.arena.push_str(s);
        self.arena.push_node(CompactNode::Operator {
            name,
            // Content functions such as `ln` and `sin` are ordinary
            // side-script operators; only native limit names retain their
            // context-dependent default placement.
            limits: if crate::unicode::symbols::operator_has_limits(s) {
                LimitStyle::Default
            } else {
                LimitStyle::SubSup
            },
        })
    }
    fn c_row(&mut self, ids: &[NodeId]) -> NodeId {
        if ids.len() == 1 {
            ids[0]
        } else {
            let span = self.arena.push_children_deferred(ids);
            self.arena.push_node(CompactNode::Row(span))
        }
    }

    fn prefix_row(&mut self, ids: &[NodeId]) -> NodeId {
        let id = self.c_row(ids);
        self.prefix_rows.insert(id);
        id
    }
    fn c_fenced(&mut self, open: &str, close: &str, content: &[NodeId]) -> NodeId {
        let open = self.arena.push_str(open);
        let close = self.arena.push_str(close);
        let content = self.arena.push_children_deferred(content);
        self.arena.push_node(CompactNode::Fenced {
            open,
            close,
            content,
        })
    }
    fn c_sup(&mut self, base: NodeId, sup: NodeId) -> NodeId {
        self.arena.push_node(CompactNode::Superscript { base, sup })
    }
    fn c_sub(&mut self, base: NodeId, sub: NodeId) -> NodeId {
        self.arena.push_node(CompactNode::Subscript { base, sub })
    }
    fn c_frac(&mut self, num: NodeId, den: NodeId) -> NodeId {
        self.arena.push_node(CompactNode::Fraction {
            kind: FractionKind::Normal,
            num,
            den,
        })
    }
    fn c_overbar(&mut self, base: NodeId) -> NodeId {
        self.arena.push_node(CompactNode::Accent {
            base,
            accent: '\u{0305}',
            position: AccentPosition::Above,
            wide: true,
        })
    }

    /// Wrap a function's argument list, parenthesising compound arguments.
    fn func_arg(&mut self, args: &[NodeId]) -> NodeId {
        if args.is_empty() {
            return self.empty_row();
        }
        if args.len() == 1 && self.is_simple(args[0]) {
            return args[0];
        }
        // comma-separate
        let mut items: SmallVec<[NodeId; 8]> = SmallVec::new();
        for (i, &a) in args.iter().enumerate() {
            if i > 0 {
                let comma = self.c_sym(",", SymbolKind::Punctuation);
                items.push(comma);
            }
            items.push(a);
        }
        self.c_fenced("(", ")", &items)
    }

    fn is_simple(&self, id: NodeId) -> bool {
        matches!(
            self.arena.node(id),
            CompactNode::Identifier(_) | CompactNode::Number(_) | CompactNode::Symbol(_, _)
        )
    }

    fn is_empty_node(&self, id: NodeId) -> bool {
        matches!(self.arena.node(id), CompactNode::Row(span) if span.is_empty())
    }

    fn is_negative_number(&self, id: NodeId) -> bool {
        let CompactNode::Number(sid) = *self.arena.node(id) else {
            return false;
        };
        self.arena
            .str_val(sid)
            .trim()
            .chars()
            .next()
            .is_some_and(|ch| ch == '-' || ch == '\u{2212}')
    }

    fn symbol_class(symbol: &str, position: usize) -> Option<InfixClass> {
        Some(match symbol {
            "+" => InfixClass::Add,
            "\u{2212}" | "-" if position > 0 => InfixClass::Subtract,
            "\u{2212}" | "-" => InfixClass::Unary,
            "\u{2062}" => InfixClass::Multiply,
            "\u{00D7}" | "\u{22C5}" | "\u{2297}" => InfixClass::LinearAlgebraProduct,
            "=" | "\u{2260}" | "<" | ">" | "\u{2264}" | "\u{2265}" | "\u{2261}" | "\u{2248}"
            | "\u{2192}" | "\u{2223}" | "\u{21D2}" | "\u{2208}" | "\u{2209}" | "\u{2286}"
            | "\u{2282}" | "\u{2288}" | "\u{2284}" => InfixClass::Relation,
            "\u{2227}" => InfixClass::LogicAnd,
            "\u{2228}" => InfixClass::LogicOr,
            "\u{22BB}" => InfixClass::LogicXor,
            "\u{222A}" => InfixClass::SetUnion,
            "\u{2216}" => InfixClass::SetDifference,
            "\u{2229}" => InfixClass::SetIntersect,
            "\u{2218}" => InfixClass::Compose,
            _ => return None,
        })
    }

    /// Return the output spelling and precedence class for an infix token.
    fn infix_spec(token: &str) -> Option<InfixSpec> {
        use SymbolKind::{BinaryOp, Ordinary, Relation as RelationKind};
        let (symbol, kind) = match token {
            "plus" => ("+", BinaryOp),
            "minus" => ("\u{2212}", BinaryOp),
            "vectorproduct" => ("\u{00D7}", BinaryOp),
            "times" => ("\u{2062}", Ordinary),
            "scalarproduct" => ("\u{22C5}", BinaryOp),
            "outerproduct" => ("\u{2297}", BinaryOp),
            "eq" => ("=", RelationKind),
            "neq" => ("\u{2260}", RelationKind),
            "lt" => ("<", RelationKind),
            "gt" => (">", RelationKind),
            "leq" => ("\u{2264}", RelationKind),
            "geq" => ("\u{2265}", RelationKind),
            "equivalent" => ("\u{2261}", RelationKind),
            "approx" => ("\u{2248}", RelationKind),
            "tendsto" => ("\u{2192}", RelationKind),
            "factorof" => ("\u{2223}", RelationKind),
            "implies" => ("\u{21D2}", RelationKind),
            "in" => ("\u{2208}", RelationKind),
            "notin" => ("\u{2209}", RelationKind),
            "subset" => ("\u{2286}", RelationKind),
            "prsubset" => ("\u{2282}", RelationKind),
            "notsubset" => ("\u{2288}", RelationKind),
            "notprsubset" => ("\u{2284}", RelationKind),
            "and" => ("\u{2227}", BinaryOp),
            "or" => ("\u{2228}", BinaryOp),
            "xor" => ("\u{22BB}", BinaryOp),
            "union" => ("\u{222A}", BinaryOp),
            "intersect" => ("\u{2229}", BinaryOp),
            "setdiff" => ("\u{2216}", BinaryOp),
            "cartesianproduct" => ("\u{00D7}", BinaryOp),
            "compose" => ("\u{2218}", BinaryOp),
            _ => return None,
        };
        Some(InfixSpec {
            symbol,
            kind,
            // Position one is the binary spelling; unary minus is handled
            // before this table in `build_token_apply`.
            class: Self::symbol_class(symbol, 1)?,
        })
    }

    /// Return the top-level infix class of a row made by one of the Content
    /// MathML operators. Looking at direct children is enough: nested applies
    /// remain one child, so their operation cannot be confused with the
    /// operation of the enclosing apply.
    fn row_infix(&self, id: NodeId) -> Option<InfixClass> {
        let CompactNode::Row(span) = *self.arena.node(id) else {
            return None;
        };
        for (position, &child) in self.arena.children(span).iter().enumerate() {
            let CompactNode::Symbol(_, sid) = *self.arena.node(child) else {
                continue;
            };
            let symbol = self.arena.str_val(sid);
            if let Some(class) = Self::symbol_class(symbol, position) {
                return Some(class);
            }
        }
        None
    }

    fn is_nary_node(&self, id: NodeId) -> bool {
        matches!(self.arena.node(id), CompactNode::Nary { .. })
    }

    /// A final prefix in a nested infix row can also capture the next
    /// operand of its parent. Visible fences or a script end that scope.
    fn has_open_scope(&self, mut id: NodeId) -> bool {
        while let CompactNode::Row(span) = *self.arena.node(id) {
            if self.prefix_rows.contains(&id) {
                return true;
            }
            let Some(&last) = self.arena.children(span).last() else {
                return false;
            };
            id = last;
        }
        self.is_nary_node(id)
    }

    fn script_base(&mut self, id: NodeId) -> NodeId {
        match self.arena.node(id) {
            CompactNode::Row(_)
            | CompactNode::Nary { .. }
            | CompactNode::Superscript { .. }
            | CompactNode::SubSup { .. } => self.parenthesize(id),
            _ if self.is_negative_number(id) => self.parenthesize(id),
            _ => id,
        }
    }

    /// Add visible parentheses when an apply operand would otherwise be read
    /// with a different precedence.  Existing fences are already sufficient;
    /// leaves are atoms and need no wrapper.
    fn parenthesize(&mut self, id: NodeId) -> NodeId {
        if (self.is_simple(id) && !self.is_negative_number(id))
            || matches!(self.arena.node(id), CompactNode::Fenced { .. })
        {
            id
        } else {
            self.c_fenced("(", ")", &[id])
        }
    }

    fn infix_operand_needs_parentheses(
        &self,
        parent: InfixClass,
        child: Option<InfixClass>,
        position: usize,
        id: NodeId,
    ) -> bool {
        let Some(child) = child else {
            // A large operator carries its own body, but as a multiplication
            // factor it must remain one visible operand (`(∑ …) x`).
            return parent == InfixClass::Multiply && self.is_nary_node(id);
        };
        if child.precedence() < parent.precedence() {
            return true;
        }
        if child.precedence() > parent.precedence() {
            return false;
        }
        match parent {
            InfixClass::Add => child == InfixClass::Subtract && position > 0,
            InfixClass::Subtract => {
                matches!(child, InfixClass::Add | InfixClass::Subtract) && position > 0
            },
            InfixClass::Relation => child == InfixClass::Relation,
            InfixClass::SetDifference => child == InfixClass::SetDifference,
            InfixClass::LinearAlgebraProduct => true,
            InfixClass::Multiply => child == InfixClass::LinearAlgebraProduct,
            // Same-class logical/set union/intersection and composition are
            // associative at this presentation boundary.
            _ => false,
        }
    }

    fn join_classified_infix(&mut self, args: &[NodeId], spec: InfixSpec) -> NodeId {
        let mut row = SmallVec::<[NodeId; 8]>::new();
        for (position, &arg) in args.iter().enumerate() {
            if position != 0 {
                row.push(self.c_sym(spec.symbol, spec.kind));
            }
            let arg = if (position + 1 < args.len() && self.has_open_scope(arg))
                || self.infix_operand_needs_parentheses(
                    spec.class,
                    self.row_infix(arg),
                    position,
                    arg,
                ) {
                self.parenthesize(arg)
            } else {
                arg
            };
            row.push(arg);
        }
        self.c_row(&row)
    }

    // ── entry point from the presentation dispatcher ───────────────────
    pub(super) fn parse_content_element(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
        is_empty: bool,
    ) -> Result<NodeId> {
        match name {
            "share" => return self.parse_share(start, is_empty),
            "list" => {
                if let Some(order) = get_attr(start, "order") {
                    self.style_warning(format!(
                        "Content MathML <list> order {order:?} is not represented"
                    ));
                }
            },
            "set" => {
                if let Some(ty) = get_attr(start, "type")
                    && ty != "set"
                {
                    self.style_warning(format!(
                        "Content MathML <set> type {ty:?} was presented as an ordinary set"
                    ));
                }
            },
            _ => {},
        }
        if is_empty {
            return self.parse_empty_content_element(name, start);
        }
        match name {
            "apply" | "reln" | "bind" => self.parse_apply(name),
            "fn" => self.parse_qualifier("fn", false),
            "ci" => self.parse_ci(start),
            "cn" => self.parse_cn(start),
            "csymbol" => {
                let symbol = self.parse_csymbol(start)?;
                Ok(self.operator_value(&symbol))
            },
            "set" => self.parse_bound_container("set", "{", "}"),
            "list" => self.parse_bound_container("list", "[", "]"),
            "interval" => self.parse_interval(start),
            "vector" | "matrixrow" => self.parse_bound_container(name, "(", ")"),
            "matrix" => self.parse_matrix(),
            "piecewise" => self.parse_piecewise(),
            "lambda" => self.parse_lambda(),
            "declare" => {
                self.style_warning(
                    "Content MathML <declare> metadata is not represented and was dropped".into(),
                );
                self.skip_element("declare")?;
                Ok(self.empty_row())
            },
            // Qualifiers encountered standalone — just lower their content.
            "bvar"
            | "lowlimit"
            | "uplimit"
            | "degree"
            | "logbase"
            | "condition"
            | "domainofapplication"
            | "momentabout"
            | "piece"
            | "otherwise" => self.parse_qualifier(name, false),
            _ => {
                if content_constant(name).is_some() || is_op_token(name) {
                    let children = self.content_children(name)?;
                    if !children.is_empty() {
                        self.style_warning(format!(
                            "Content MathML <{name}> is an empty token; its children were dropped"
                        ));
                    }
                    Ok(self.strict_symbol_node(name))
                } else {
                    self.parse_child_id(name)
                }
            },
        }
    }

    /// Lower an empty Content MathML element without reading another XML
    /// event.  Empty qualifiers and containers are complete elements, so a
    /// following sibling must remain available to their parent `<apply>` or
    /// container parser.
    #[inline(never)]
    fn parse_empty_content_element(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        if let Some((text, kind)) = content_constant(name) {
            return Ok(self.c_constant(text, kind));
        }
        match name {
            "apply"
            | "reln"
            | "fn"
            | "bvar"
            | "lowlimit"
            | "uplimit"
            | "degree"
            | "logbase"
            | "condition"
            | "domainofapplication"
            | "momentabout"
            | "piece"
            | "otherwise"
            | "declare"
            | "sep" => Ok(self.empty_row()),
            "bind" => {
                self.style_warning(
                    "Content MathML empty <bind> has no visible binding body".into(),
                );
                Ok(self.empty_row())
            },
            "ci" => Ok(self.c_ident("")),
            "cn" => Ok(self.c_num("")),
            "csymbol" => {
                self.style_warning(
                    "Content MathML <csymbol> operator identity was lowered to an empty identifier"
                        .into(),
                );
                Ok(self.c_ident(""))
            },
            "set" => Ok(self.c_fenced("{", "}", &[])),
            "list" => Ok(self.c_fenced("[", "]", &[])),
            "interval" => {
                let (open, close) = self.interval_delimiters(start);
                Ok(self.c_fenced(open, close, &[]))
            },
            "vector" | "matrixrow" => Ok(self.c_fenced("(", ")", &[])),
            "matrix" => Ok(self.empty_matrix()),
            "piecewise" => Ok(self.empty_piecewise()),
            "lambda" => Ok(self.empty_lambda()),
            // A bare operator token outside `<apply>` is still a named label.
            _ => Ok(self.op_label(name)),
        }
    }

    fn parse_share(
        &mut self,
        start: &quick_xml::events::BytesStart<'_>,
        empty: bool,
    ) -> Result<NodeId> {
        let href = get_attr(start, "href").or_else(|| get_attr(start, "xlink:href"));
        match &href {
            Some(target) => self.style_warning(format!(
                "Content MathML <share> reference {target:?} was not resolved; the target expression was not substituted"
            )),
            None => self.style_warning("Content MathML <share> has no href to resolve".into()),
        }
        if !empty {
            let children = self.content_children("share")?;
            if !children.is_empty() {
                return Ok(self.flatten_ids(&children));
            }
        }
        Ok(match href {
            Some(target) => self.c_text(&target),
            None => self.empty_row(),
        })
    }

    fn parse_ci(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let ty = get_attr(start, "type");
        if let Some(ty) = ty.as_deref()
            && !matches!(ty, "vector" | "matrix" | "function")
        {
            self.style_warning(format!(
                "Content MathML <ci> type {ty:?} is not represented by its identifier"
            ));
        }
        let id = match self.read_token_part("ci")?.0 {
            TokenContent::Text(text) => self.c_ident(text.trim()),
            TokenContent::Markup(id) => id,
        };
        // type="vector"/"matrix" → bold
        let ty = ty.or_else(|| get_attr(start, "mathvariant"));
        if matches!(ty.as_deref(), Some("vector") | Some("matrix")) {
            let span = self.arena.push_children_deferred(&[id]);
            return Ok(self
                .arena
                .push_node(CompactNode::Styled(TextStyle::Bold, span)));
        }
        Ok(id)
    }

    /// Read up to the token end or a number separator. Borrow a single text
    /// run directly from the input, and retain embedded markup in source order.
    fn read_token_part(&mut self, tag: &str) -> Result<(TokenContent<'a>, bool)> {
        let mut text = Cow::Borrowed("");
        let mut kids = SmallVec::<[NodeId; 4]>::new();
        let more = loop {
            let (element, empty) = match self.reader_read_event()? {
                Event::Start(e) => (e, false),
                Event::Empty(e) => (e, true),
                Event::End(e) if e.local_name().into_inner() == tag => break false,
                Event::Eof => {
                    if tag == "csymbol" {
                        self.note_unclosed(tag);
                    }
                    break false;
                },
                event => {
                    if let Some(part) = super::character_data(event) {
                        if text.is_empty() {
                            text = part;
                        } else {
                            text.to_mut().push_str(&part);
                        }
                    }
                    continue;
                },
            };
            let name = element.local_name().into_inner();
            if tag == "cn" && name == "sep" {
                if !empty && !self.content_children("sep")?.is_empty() {
                    self.style_warning(
                        "Content MathML <sep> must be empty; its children were dropped".into(),
                    );
                }
                break true;
            }
            if name == "mglyph"
                && let Some(alt) = get_attr(&element, "alt")
            {
                text.to_mut().push_str(&alt);
                if !empty {
                    self.skip_element(name)?;
                }
                continue;
            }
            if !text.trim().is_empty() {
                kids.push(self.token_text_node(tag, text.trim()));
            }
            text = Cow::Borrowed("");
            self.bump_depth(tag)?;
            kids.push(self.content_child(name, &element, empty)?);
            self.unbump_depth();
        };
        if kids.is_empty() {
            return Ok((TokenContent::Text(text), more));
        }
        if !text.trim().is_empty() {
            kids.push(self.token_text_node(tag, text.trim()));
        }
        Ok((TokenContent::Markup(self.c_row(&kids)), more))
    }

    fn token_text_node(&mut self, tag: &str, text: &str) -> NodeId {
        if tag == "cn" {
            self.c_num(text)
        } else {
            self.c_ident(text)
        }
    }

    fn parse_cn(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let ty = get_attr(start, "type").unwrap_or_default();
        let base = get_attr(start, "base");
        let (first, mut more) = self.read_token_part("cn")?;
        if !more && ty.is_empty() && base.is_none() {
            return Ok(match first {
                TokenContent::Text(text) => self.c_num(text.trim()),
                TokenContent::Markup(id) => id,
            });
        }
        let mut values: SmallVec<[TokenContent; 2]> = smallvec::smallvec![first];
        while more {
            let (part, separated) = self.read_token_part("cn")?;
            values.push(part);
            more = separated;
        }
        let parts: SmallVec<[&str; 2]> = values
            .iter()
            .filter_map(|part| match part {
                TokenContent::Text(text) => Some(text.trim()),
                TokenContent::Markup(_) => None,
            })
            .collect();
        if parts.len() != values.len() {
            self.style_warning(format!(
                "Content MathML <cn> with embedded markup was kept as presentation; numeric type {ty:?}, base {base:?} and separators were not interpreted"
            ));
            let nodes: SmallVec<[NodeId; 2]> = values
                .iter()
                .map(|part| match part {
                    TokenContent::Text(text) => self.c_num(text.trim()),
                    TokenContent::Markup(id) => *id,
                })
                .collect();
            return Ok(self.func_arg_raw(&nodes));
        }
        let expected_parts = match ty.as_str() {
            "rational" | "complex-cartesian" | "complex-polar" | "e-notation" | "enotation" => {
                Some(2)
            },
            "" | "integer" | "real" => Some(1),
            _ => None,
        };
        let separator_arity_ok = expected_parts.is_none_or(|expected| parts.len() == expected);
        if let Some(expected) = expected_parts
            && parts.len() != expected
        {
            self.style_warning(format!(
                "Content MathML <cn type=\"{}\"> expects {} separated part{}; got {}",
                if ty.is_empty() { "number" } else { ty.as_str() },
                expected,
                if expected == 1 { "" } else { "s" },
                parts.len()
            ));
        }
        if let Some(base) = base.as_deref() {
            let radix = base.parse::<u32>().ok();
            let valid_radix = radix.is_some_and(|value| (2..=36).contains(&value));
            let digits = parts.join("");
            let decimal_type = matches!(
                ty.as_str(),
                "" | "integer" | "real" | "rational" | "e-notation" | "enotation"
            );
            let valid_decimal_integer =
                matches!(ty.as_str(), "" | "integer") && valid_based_integer_literal(&digits, 10);
            let valid_nondecimal_integer = matches!(ty.as_str(), "" | "integer")
                && radix.is_some_and(|value| valid_based_integer_literal(&digits, value));
            if decimal_type
                && valid_radix
                && separator_arity_ok
                && ((base == "10" && (ty == "real" || valid_decimal_integer))
                    || (base != "10" && valid_nondecimal_integer))
            {
                if base == "10" {
                    return Ok(self.c_num(&digits));
                }
                // A base-qualified integer has no dedicated AST node. A
                // visible radix subscript preserves the authored base and
                // keeps the value together as one mathematical token.
                let value = self.c_text(&digits);
                let radix = self.c_num(base);
                return Ok(self.c_sub(value, radix));
            }
            if base != "10" || !decimal_type || !valid_radix {
                self.style_warning(format!(
                    "Content MathML <cn type=\"{}\" base=\"{}\"> has no faithful numeric-base representation",
                    if ty.is_empty() { "unknown" } else { ty.as_str() },
                    base
                ));
            }
        }
        match ty.as_str() {
            "rational" if parts.len() == 2 => {
                let n = self.c_num(parts[0]);
                let d = self.c_num(parts[1]);
                Ok(self.c_frac(n, d))
            },
            "complex-cartesian" if parts.len() == 2 => {
                let re = self.c_num(parts[0]);
                let plus = self.c_sym("+", SymbolKind::BinaryOp);
                let im = self.c_num(parts[1]);
                let i = self.c_ident("\u{2148}");
                let row = [re, plus, im, i];
                Ok(self.c_row(&row))
            },
            "complex-polar" if parts.len() == 2 => {
                let r = self.c_num(parts[0]);
                let theta = self.c_num(parts[1]);
                // Keep the modulus/argument boundary visible. Adjacent
                // numbers are ambiguous and were previously read back as
                // two unrelated operands.
                let angle = self.c_sym("\u{2220}", SymbolKind::BinaryOp);
                let row = [r, angle, theta];
                Ok(self.c_row(&row))
            },
            "e-notation" | "enotation" if parts.len() == 2 => {
                let m = self.c_num(parts[0]);
                let times = self.c_sym("\u{00D7}", SymbolKind::BinaryOp);
                let ten = self.c_num("10");
                let exp = self.c_num(parts[1]);
                let pw = self.c_sup(ten, exp);
                let row = [m, times, pw];
                Ok(self.c_row(&row))
            },
            _ => {
                let joined = parts.join(" ");
                Ok(self.c_num(joined.trim()))
            },
        }
    }

    /// Applications and strict bindings each have a head followed by qualified operands.
    #[inline(never)]
    fn parse_apply(&mut self, tag: &str) -> Result<NodeId> {
        self.bump_depth(tag)?;
        let op = self.read_content_operator()?;
        let id = if let Some(op) = op {
            let mut a = Applied::default();
            self.collect_arguments(tag, &mut a, usize::MAX)?;
            if tag == "bind" {
                a.claim_intervals(false);
                self.build_bind(&op, &mut a)
            } else {
                self.build_apply(&op, &mut a)
            }
        } else {
            if tag == "bind" {
                self.style_warning(
                    "Content MathML empty <bind> has no visible binding body".into(),
                );
            }
            self.empty_row()
        };
        self.unbump_depth();
        Ok(id)
    }

    /// Parse a child where Content MathML expects an operand or operator.
    /// Known elements take their usual path; an unknown element is kept as a
    /// named function and reported.
    pub(super) fn content_child(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
        is_empty: bool,
    ) -> Result<NodeId> {
        if is_known_element(name) {
            if is_empty {
                self.parse_empty_element(name, start)
            } else {
                self.parse_element_by_name(name, start)
            }
        } else {
            self.unknown_content_element(name, is_empty, false)
        }
    }

    /// Lower an element that is neither Presentation nor Content MathML.
    /// An empty one is a symbol: it becomes an operator named by the element
    /// (`<foobar/>` → `foobar`). One with content is a wrapper whose content
    /// is kept, except as the head of an `<apply>`, where it is the function
    /// `foobar(x)`. The warning names the element and points at it.
    fn unknown_content_element(
        &mut self,
        name: &str,
        is_empty: bool,
        head: bool,
    ) -> Result<NodeId> {
        let start = self.event_start + self.source_lead;
        let children = if is_empty {
            SmallVec::new()
        } else {
            self.content_children(name)?
        };
        let end = self.reader.buffer_position() as usize + self.source_lead;
        let span = crate::error::Span::new(start, end.max(start));
        if !is_element_name(name) {
            // Not an element name a document could mean as an operator
            // (recovered from malformed markup): keep only the children.
            self.content_warning_at(
                format!("malformed MathML element name {name:?}; only its content was kept"),
                span,
            );
            return Ok(self.flatten_ids(&children));
        }
        if !children.is_empty() && !head {
            let warning = format!(
                "unknown Content MathML element <{name}> is not represented; its content was kept"
            );
            // When the diagnostic budget is full, retain a new name visibly.
            if self.style_warnings.len() < 100 || self.style_warnings.contains(&warning) {
                self.content_warning_at(warning, span);
                return Ok(self.flatten_ids(&children));
            }
        }
        self.content_warning_at(
            format!(
                "unknown Content MathML element <{name}> was lowered to a function named {name:?}"
            ),
            span,
        );
        let label = self.c_op_named(name);
        Ok(self.apply_function(label, &children))
    }

    /// Report a Content lowering with the source span it concerns. Like
    /// `style_warning`, one message is reported once.
    #[cold]
    fn content_warning_at(&mut self, message: String, span: crate::error::Span) {
        if self.style_warnings.len() < 100 && self.style_warnings.insert(message.clone()) {
            self.push_diagnostic(
                crate::error::Diagnostic {
                    kind: crate::error::DiagnosticKind::Warning,
                    message,
                    span: Some(span),
                },
                crate::error::DiagnosticCode::ReaderInterpretation,
            );
        }
    }

    /// Read the children of a Content container up to `</tag>`, routing each
    /// element through `content_child`.
    fn content_children(&mut self, tag: &str) -> Result<SmallVec<[NodeId; 8]>> {
        self.bump_depth(tag)?;
        let mut children: SmallVec<[NodeId; 8]> = SmallVec::new();
        loop {
            match self
                .reader_read_event()
                .map_err(|error| super::event_error(tag, error))?
            {
                Event::Start(e) => {
                    let name = e.local_name().into_inner();
                    children.push(self.content_child(name, &e, false)?);
                },
                Event::Empty(e) => {
                    let name = e.local_name().into_inner();
                    children.push(self.content_child(name, &e, true)?);
                },
                Event::End(e) if e.local_name().into_inner() == tag => break,
                Event::Eof => {
                    self.note_unclosed(tag);
                    break;
                },
                event => {
                    if let Some(text) = super::character_data(event)
                        && !text.trim().is_empty()
                    {
                        children.push(self.classify_text_compact(&text));
                    }
                },
            }
        }
        self.unbump_depth();
        Ok(children)
    }

    /// Read a `<csymbol>`. A symbol of a standard content dictionary that has
    /// a MathML 3 element equivalent is returned as that element's name;
    /// any other symbol is lowered to an identifier, with a warning.
    fn parse_csymbol(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<COp> {
        if let Some(url) = get_attr(start, "definitionURL") {
            self.style_warning(format!(
                "Content MathML <csymbol> definitionURL {url:?} is not resolved; its displayed symbol was kept"
            ));
        }
        let foreign_base =
            get_attr(start, "cdbase").filter(|base| base.trim() != "http://www.openmath.org/cd");
        if let Some(base) = &foreign_base {
            self.style_warning(format!(
                "Content MathML <csymbol> cdbase {base:?} is not resolved; its displayed name or markup was kept"
            ));
        }
        match self.read_token_part("csymbol")?.0 {
            TokenContent::Text(text) => {
                let name = super::collapse_mathml_token_text(text);
                if foreign_base.is_some() {
                    return Ok(COp::Func(self.c_ident(name.trim())));
                }
                if let Some(cd) = get_attr(start, "cd")
                    && let Some(token) = strict_content_symbol(cd.trim(), name.trim())
                {
                    return Ok(COp::Strict {
                        token,
                        arity: strict_arity(cd.trim(), token),
                        name: name.into_owned(),
                    });
                }
                self.style_warning(
                    "Content MathML <csymbol> operator identity was lowered to an ordinary identifier".into(),
                );
                Ok(COp::Func(self.c_ident(name.trim())))
            },
            TokenContent::Markup(id) => {
                self.style_warning(
                    "Content MathML <csymbol> dictionary identity is not represented; its presentation was kept".into(),
                );
                Ok(COp::Func(id))
            },
        }
    }

    /// A Strict Content symbol outside an operator position: a constant
    /// keeps its glyph, an operator its name.
    fn strict_symbol_node(&mut self, token: &str) -> NodeId {
        match content_constant(token) {
            Some((text, kind)) => self.c_constant(text, kind),
            None => self.op_label(token),
        }
    }

    /// Store a qualifier, reporting a repeated one instead of overwriting it
    /// silently: the second value is kept beside the first.
    fn set_qualifier(&mut self, slot: &mut Option<NodeId>, name: &str, id: NodeId) {
        match *slot {
            None => *slot = Some(id),
            Some(previous) => {
                self.style_warning(format!(
                    "Content MathML <{name}> is repeated; the qualifiers were joined with a comma"
                ));
                *slot = Some(self.combine_qualifiers(&[previous, id]));
            },
        }
    }

    fn collect_apply_child(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
        is_empty: bool,
        acc: &mut Applied,
    ) -> Result<()> {
        match name {
            "bvar" => {
                let (v, degree) = if is_empty {
                    (self.empty_row(), None)
                } else {
                    self.parse_bvar()?
                };
                acc.bvars.push(v);
                acc.bvar_degrees.push(degree);
            },
            "lowlimit"
            | "uplimit"
            | "degree"
            | "logbase"
            | "condition"
            | "domainofapplication"
            | "momentabout" => {
                let id = self.parse_qualifier(name, is_empty)?;
                // An empty qualifier says nothing; keep the slot free.
                if self.is_empty_node(id) {
                    return Ok(());
                }
                let slot = match name {
                    "condition" => {
                        acc.conditions.push(id);
                        return Ok(());
                    },
                    "domainofapplication" => {
                        acc.domains.push(id);
                        return Ok(());
                    },
                    "lowlimit" => &mut acc.lowlimit,
                    "uplimit" => &mut acc.uplimit,
                    "degree" => &mut acc.degree,
                    "logbase" => &mut acc.logbase,
                    _ => &mut acc.momentabout,
                };
                self.set_qualifier(slot, name, id);
            },
            "interval" => {
                let id = if is_empty {
                    let (open, close) = self.interval_delimiters(start);
                    self.c_fenced(open, close, &[])
                } else {
                    self.parse_interval(start)?
                };
                // An interval qualifies only an operator that ranges over a
                // bound variable; elsewhere it is an operand (`W(2,k)` as
                // LaTeXML writes it). Reserve the last operand in `claim_intervals`.
                if acc.leading_intervals == acc.args.len() {
                    acc.leading_intervals += 1;
                }
                acc.args.push(id);
            },
            _ => {
                if acc.args.is_empty() {
                    acc.first_arg_is_list = name == "list";
                }
                let id = self.content_child(name, start, is_empty)?;
                acc.args.push(id);
            },
        }
        Ok(())
    }

    fn parse_qualifier(&mut self, name: &str, is_empty: bool) -> Result<NodeId> {
        if is_empty {
            Ok(self.empty_row())
        } else {
            let children = self.content_children(name)?;
            Ok(self.flatten_ids(&children))
        }
    }

    /// A `definitionURL` (MathML 2) or `cd` attribute on an operator element
    /// redefines it; the lowering only knows the standard meaning.
    fn report_definition_url(&mut self, name: &str, start: &quick_xml::events::BytesStart<'_>) {
        if get_attr(start, "definitionURL").is_some() || get_attr(start, "cd").is_some() {
            self.style_warning(format!(
                "Content MathML <{name}> carries a definitionURL or cd that redefines it; it was lowered with its standard meaning"
            ));
        }
    }

    fn report_operator_namespace(&mut self, element: &quick_xml::events::BytesStart<'_>) {
        use quick_xml::name::{Namespace, ResolveResult};
        let name = element.name();
        if self.namespaces.is_none() {
            if name.prefix().is_none() {
                return;
            }
            self.namespaces = Some(Default::default());
        }
        let resolver = self.namespaces.as_ref().unwrap();
        match resolver.resolve_element(name).0 {
            ResolveResult::Bound(Namespace("http://www.w3.org/1998/Math/MathML")) | ResolveResult::Unbound => {},
            ResolveResult::Bound(Namespace(uri)) => self.style_warning(format!(
                "Content MathML operator <{}> belongs to namespace {uri:?}; only its local name was interpreted",
                name.into_inner()
            )),
            ResolveResult::Unknown(prefix) => self.style_warning(format!(
                "Content MathML operator <{}> has undeclared prefix {prefix:?}; only its local name was interpreted",
                name.into_inner()
            )),
        }
    }

    /// Read the head without losing its operator identity inside a transparent wrapper.
    fn read_content_operator(&mut self) -> Result<Option<COp>> {
        let (element, empty) = loop {
            match self.reader_read_event()? {
                Event::Start(e) => break (e, false),
                Event::Empty(e) => break (e, true),
                Event::End(_) | Event::Eof => return Ok(None),
                event => {
                    if let Some(text) = super::character_data(event)
                        && !text.trim().is_empty()
                    {
                        return Ok(Some(COp::Func(self.classify_text_compact(&text))));
                    }
                },
            }
        };
        let name = element.local_name().into_inner();
        self.report_operator_namespace(&element);
        if is_op_token(name) || (name == "lambda" && empty) {
            self.report_definition_url(name, &element);
            let variant = get_attr(&element, "type");
            if !empty && !self.content_children(name)?.is_empty() {
                self.style_warning(format!(
                    "Content MathML <{name}> is an empty operator element; its children were dropped"
                ));
            }
            return Ok(Some(COp::Token {
                name: name.to_owned(),
                variant,
            }));
        }
        if !empty {
            match name {
                "csymbol" => return Ok(Some(self.parse_csymbol(&element)?)),
                "semantics" | "fn" => {
                    self.bump_depth(name)?;
                    let head = self.read_content_operator()?;
                    self.unbump_depth();
                    if let Some(head) = head {
                        // The primary expression is followed only by annotations in semantics.
                        let tail = self.content_children(name)?;
                        if tail.iter().any(|&id| !self.is_empty_node(id)) {
                            self.style_warning(format!("Content MathML <{name}> has extra expressions after the head; they were dropped"));
                        }
                        return Ok(Some(head));
                    }
                    return Ok(Some(COp::Func(self.empty_row())));
                },
                _ => {},
            }
        }
        let head = if !empty && !is_known_element(name) {
            self.unknown_content_element(name, false, true)?
        } else {
            self.content_child(name, &element, empty)?
        };
        Ok(Some(COp::Func(head)))
    }

    /// `<bvar>` may contain a variable and an optional `<degree>`.
    fn parse_bvar(&mut self) -> Result<(NodeId, Option<NodeId>)> {
        let mut vars: SmallVec<[NodeId; 2]> = SmallVec::new();
        let mut degree: Option<NodeId> = None;
        loop {
            match self.reader_read_event()? {
                Event::Start(e) => {
                    let n = e.local_name().into_inner();
                    if n == "degree" {
                        let id = self.parse_qualifier("degree", false)?;
                        self.set_qualifier(&mut degree, "degree", id);
                    } else {
                        vars.push(self.content_child(n, &e, false)?);
                    }
                },
                Event::Empty(e) => {
                    let n = e.local_name().into_inner();
                    if n != "degree" {
                        vars.push(self.content_child(n, &e, true)?);
                    }
                },
                Event::End(e) if e.local_name().into_inner() == "bvar" => {
                    break;
                },
                Event::Eof => break,
                event => {
                    if let Some(text) = super::character_data(event)
                        && !text.trim().is_empty()
                    {
                        vars.push(self.classify_text_compact(&text));
                    }
                },
            }
        }
        let var = match vars.as_slice() {
            [] => self.empty_row(),
            [only] => *only,
            _ => {
                // One bvar holds one variable; keep the extra content
                // visible rather than choosing one of them.
                self.style_warning(
                    "Content MathML <bvar> holds more than one variable; they were kept together"
                        .into(),
                );
                self.c_row(&vars)
            },
        };
        // An empty `<degree/>` carries no useful order.  Keep non-empty
        // degrees alongside the variable so `diff`/`partialdiff` can use
        // both the MathML bvar form and the sibling qualifier form.
        let degree = degree.filter(|&id| !self.is_empty_node(id));
        Ok((var, degree))
    }

    // ── containers ─────────────────────────────────────────────────────
    fn interval_delimiters(
        &mut self,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> (&'static str, &'static str) {
        let closure = get_attr(start, "closure").unwrap_or_else(|| "closed".to_owned());
        match closure.trim().to_ascii_lowercase().as_str() {
            "open" => ("(", ")"),
            "open-closed" => ("(", "]"),
            "closed-open" => ("[", ")"),
            "closed" | "closed-closed" => ("[", "]"),
            _ => {
                self.style_warning(format!(
                    "Content MathML interval closure {closure:?} is not representable; using a closed interval"
                ));
                ("[", "]")
            },
        }
    }

    fn parse_interval(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let (open, close) = self.interval_delimiters(start);
        self.parse_container("interval", open, close)
    }

    fn parse_container(&mut self, tag: &str, open: &str, close: &str) -> Result<NodeId> {
        let children = self.content_children(tag)?;
        let items = self.comma_items(&children);
        Ok(self.c_fenced(open, close, &items))
    }

    fn comma_items(&mut self, children: &[NodeId]) -> SmallVec<[NodeId; 8]> {
        let mut items: SmallVec<[NodeId; 8]> = SmallVec::new();
        for (i, &c) in children.iter().enumerate() {
            if i > 0 {
                let comma = self.c_sym(",", SymbolKind::Punctuation);
                items.push(comma);
            }
            items.push(c);
        }
        items
    }

    /// Read the children of a binding container (`set`, `list`, `lambda`,
    /// `bind`) with the same qualifier handling as `<apply>`.
    fn collect_bound(&mut self, tag: &str, acc: &mut Applied, max_args: usize) -> Result<()> {
        self.bump_depth(tag)?;
        self.collect_arguments(tag, acc, max_args)?;
        self.unbump_depth();
        acc.claim_intervals(false);
        Ok(())
    }

    fn collect_arguments(&mut self, tag: &str, acc: &mut Applied, max_args: usize) -> Result<()> {
        loop {
            let (element, empty) = match self
                .reader_read_event()
                .map_err(|e| super::event_error(tag, e))?
            {
                Event::Start(e) => (e, false),
                Event::Empty(e) => (e, true),
                Event::End(e) if e.local_name().into_inner() == tag => break,
                Event::Eof => {
                    self.note_unclosed(tag);
                    break;
                },
                event => {
                    if let Some(text) = super::character_data(event)
                        && !text.trim().is_empty()
                    {
                        if acc.args.len() >= max_args {
                            return Err(super::table_length_error());
                        }
                        acc.args.push(self.classify_text_compact(&text));
                    }
                    continue;
                },
            };
            if acc.args.len() >= max_args {
                return Err(super::table_length_error());
            }
            self.collect_apply_child(element.local_name().into_inner(), &element, empty, acc)?;
        }
        Ok(())
    }

    /// A constructor can enumerate values or specify them by a rule
    /// (MathML 3 §4.4.6.1 and §4.4.9).
    fn parse_bound_container(&mut self, tag: &str, open: &str, close: &str) -> Result<NodeId> {
        let mut a = Applied::default();
        self.collect_bound(tag, &mut a, usize::MAX)?;
        Ok(self.bound_container(tag, open, close, &mut a))
    }

    fn bound_container(&mut self, tag: &str, open: &str, close: &str, a: &mut Applied) -> NodeId {
        if !a.has_qualifiers() {
            let items = self.comma_items(&a.args);
            return self.c_fenced(open, close, &items);
        }
        let args = std::mem::take(&mut a.args);
        let body = if args.is_empty() {
            self.list_bvars(&a.bvars)
        } else {
            self.func_arg_raw(&args)
        };
        let qualifier = self.binding_predicate(a, !args.is_empty());
        self.report_unused_qualifiers(tag, a);
        let mut items: SmallVec<[NodeId; 3]> = smallvec::smallvec![body];
        if let Some(qualifier) = qualifier {
            items.push(self.c_sym("\u{2223}", SymbolKind::Relation));
            items.push(qualifier);
        }
        self.c_fenced(open, close, &items)
    }

    fn list_bvars(&mut self, bvars: &[NodeId]) -> NodeId {
        let items = self.comma_items(bvars);
        self.c_row(&items)
    }

    fn empty_matrix(&mut self) -> NodeId {
        let col_aligns = self.arena.push_children_deferred(&[]);
        let cells = self.arena.push_children_deferred(&[]);
        let inner = self.arena.push_node(CompactNode::Array {
            col_aligns,
            cells,
            num_cols: 0,
            arraystretch_pct: 100,
            add_jot: false,
            array_style: false,
            col_seps: 0,
            row_seps: 0,
        });
        self.c_fenced("(", ")", &[inner])
    }

    fn empty_piecewise(&mut self) -> NodeId {
        let col_aligns = [
            self.arena
                .push_node(CompactNode::ColAlign(crate::ast::ColumnAlign::Left)),
            self.arena
                .push_node(CompactNode::ColAlign(crate::ast::ColumnAlign::Left)),
        ];
        let col_aligns = self.arena.push_children_deferred(&col_aligns);
        let cells = self.arena.push_children_deferred(&[]);
        let inner = self.arena.push_node(CompactNode::Array {
            col_aligns,
            cells,
            num_cols: 2,
            arraystretch_pct: 100,
            add_jot: false,
            array_style: false,
            col_seps: 0,
            row_seps: 0,
        });
        let open = self.arena.push_str("{");
        let close = self.arena.push_str("");
        let content = self.arena.push_children_deferred(&[inner]);
        self.arena.push_node(CompactNode::Fenced {
            open,
            close,
            content,
        })
    }

    fn empty_lambda(&mut self) -> NodeId {
        let lambda = self.c_sym("\u{03BB}", SymbolKind::Alphabetic);
        let dot = self.c_sym(".", SymbolKind::Punctuation);
        self.c_row(&[lambda, dot])
    }

    fn parse_matrix(&mut self) -> Result<NodeId> {
        self.bump_depth("matrix")?;
        // Each child should be a matrixrow → collect rows of cells.
        let mut rows: Vec<Vec<NodeId>> = Vec::new();
        let mut max_columns = 0usize;
        loop {
            let (element, empty) = match self.reader_read_event()? {
                Event::Start(e) => (e, false),
                Event::Empty(e) => (e, true),
                Event::End(e) if e.local_name().into_inner() == "matrix" => break,
                Event::Eof => {
                    self.note_unclosed("matrix");
                    break;
                },
                _ => continue,
            };
            let name = element.local_name().into_inner();
            if rows.is_empty()
                && matches!(
                    name,
                    "bvar"
                        | "condition"
                        | "domainofapplication"
                        | "lowlimit"
                        | "uplimit"
                        | "interval"
                        | "degree"
                        | "logbase"
                        | "momentabout"
                )
            {
                // In a matrix defined by rule the body can be any Content
                // expression, including a scalar formula in two indices.
                let mut rule = Applied::default();
                self.collect_apply_child(name, &element, empty, &mut rule)?;
                self.collect_arguments("matrix", &mut rule, usize::MAX)?;
                rule.claim_intervals(true);
                if !rule.has_range_qualifiers() {
                    self.style_warning("Content MathML <matrix> has no index or domain for its rule; the operands were kept".into());
                }
                self.unbump_depth();
                return Ok(self.bound_container("matrix", "[", "]", &mut rule));
            }
            if name != "matrixrow" {
                let id = self.content_child(name, &element, empty)?;
                if !empty || !self.is_empty_node(id) {
                    self.style_warning(format!(
                        "Content MathML <matrix> holds <{name}>, which is not a <matrixrow>; it was dropped"
                    ));
                }
                continue;
            }
            let row_count = rows.len() + 1;
            if row_count > super::AstArena::MAX_CHILDREN {
                return Err(super::table_length_error());
            }
            let max_row_width = super::AstArena::MAX_CHILDREN / row_count;
            if max_columns > max_row_width {
                return Err(super::table_length_error());
            }
            let cells = if empty {
                Vec::new()
            } else {
                let mut row = Applied::default();
                self.collect_bound("matrixrow", &mut row, max_row_width)?;
                if row.has_qualifiers() {
                    vec![self.bound_container("matrixrow", "(", ")", &mut row)]
                } else {
                    row.args
                }
            };
            max_columns = max_columns.max(cells.len());
            rows.push(cells);
        }
        self.unbump_depth();
        let num_cols = u16::try_from(max_columns).map_err(|_| super::table_length_error())?;
        let mut cells: Vec<NodeId> = Vec::new();
        for r in &rows {
            for c in 0..num_cols as usize {
                let cell = r.get(c).copied().unwrap_or_else(|| self.empty_row());
                let span = self.arena.push_children_deferred(&[cell]);
                cells.push(self.arena.push_node(CompactNode::Row(span)));
            }
        }
        let col_aligns: SmallVec<[NodeId; 8]> = (0..num_cols)
            .map(|_| {
                self.arena
                    .push_node(CompactNode::ColAlign(crate::ast::ColumnAlign::Center))
            })
            .collect();
        let col_aligns = self.arena.push_children_deferred(&col_aligns);
        let cells = self.arena.push_children_deferred(&cells);
        let inner = self.arena.push_node(CompactNode::Array {
            col_aligns,
            cells,
            num_cols,
            arraystretch_pct: 100,
            add_jot: false,
            array_style: false,
            col_seps: 0,
            row_seps: 0,
        });
        Ok(self.c_fenced("(", ")", &[inner]))
    }

    fn parse_piecewise(&mut self) -> Result<NodeId> {
        self.bump_depth("piecewise")?;
        // rows: [value, condition-text]
        let mut rows: Vec<(NodeId, NodeId)> = Vec::new();
        loop {
            match self.reader_read_event()? {
                Event::Start(e) => {
                    let n = e.local_name().into_inner();
                    match n {
                        "piece" => {
                            let kids = self.content_children("piece")?;
                            let val = kids.first().copied().unwrap_or_else(|| self.empty_row());
                            let cond = if kids.len() >= 2 {
                                let label = self.c_text("if ");
                                let condition = self.extra_operands("piece", 2, &kids[1..]);
                                self.c_row(&[label, condition])
                            } else {
                                self.empty_row()
                            };
                            rows.push((val, cond));
                        },
                        "otherwise" => {
                            let kids = self.content_children("otherwise")?;
                            let val = if kids.is_empty() {
                                self.empty_row()
                            } else {
                                self.extra_operands("otherwise", 1, &kids)
                            };
                            let cond = self.c_text("otherwise");
                            rows.push((val, cond));
                        },
                        _ => {
                            // Not a case: keep it as a row of its own.
                            self.style_warning(format!(
                                "Content MathML <piecewise> holds <{n}>, which is not a <piece> or <otherwise>; it was kept as an unconditional row"
                            ));
                            let val = self.content_child(n, &e, false)?;
                            rows.push((val, self.empty_row()));
                        },
                    }
                },
                Event::Empty(e) => match e.local_name().into_inner() {
                    "piece" => rows.push((self.empty_row(), self.empty_row())),
                    "otherwise" => rows.push((self.empty_row(), self.c_text("otherwise"))),
                    n => {
                        let val = self.content_child(n, &e, true)?;
                        if !self.is_empty_node(val) {
                            self.style_warning(format!(
                                "Content MathML <piecewise> holds <{n}>, which is not a <piece> or <otherwise>; it was kept as an unconditional row"
                            ));
                            rows.push((val, self.empty_row()));
                        }
                    },
                },
                Event::End(e) if e.local_name().into_inner() == "piecewise" => {
                    break;
                },
                Event::Eof => break,
                _ => {},
            }
        }
        self.unbump_depth();
        let num_cols = 2u16;
        let mut cells: Vec<NodeId> = Vec::new();
        for (val, cond) in &rows {
            for &cell in &[*val, *cond] {
                let span = self.arena.push_children_deferred(&[cell]);
                cells.push(self.arena.push_node(CompactNode::Row(span)));
            }
        }
        let col_aligns: SmallVec<[NodeId; 8]> = (0..num_cols)
            .map(|_| {
                self.arena
                    .push_node(CompactNode::ColAlign(crate::ast::ColumnAlign::Left))
            })
            .collect();
        let col_aligns = self.arena.push_children_deferred(&col_aligns);
        let cells = self.arena.push_children_deferred(&cells);
        let inner = self.arena.push_node(CompactNode::Array {
            col_aligns,
            cells,
            num_cols,
            arraystretch_pct: 100,
            add_jot: false,
            array_style: false,
            col_seps: 0,
            row_seps: 0,
        });
        // Left brace, no right.
        let open = self.arena.push_str("{");
        let close = self.arena.push_str("");
        let content = self.arena.push_children_deferred(&[inner]);
        Ok(self.arena.push_node(CompactNode::Fenced {
            open,
            close,
            content,
        }))
    }

    fn parse_lambda(&mut self) -> Result<NodeId> {
        let mut a = Applied::default();
        self.collect_bound("lambda", &mut a, usize::MAX)?;
        Ok(self.lambda(&mut a))
    }

    /// `λ x ∈ D, cond . body` (MathML 3 §4.3.10.1).
    fn lambda(&mut self, a: &mut Applied) -> NodeId {
        if a.bvars.iter().all(|&id| self.is_empty_node(id))
            && (!a.conditions.is_empty() || !a.domains.is_empty() || a.interval.is_some())
        {
            self.style_warning(
                "Content MathML <lambda> has a restriction but no bound variable; its condition or domain was kept before the body".into(),
            );
        }
        let mut row: SmallVec<[NodeId; 8]> = SmallVec::new();
        let lambda = self.c_sym("\u{03BB}", SymbolKind::Alphabetic);
        row.push(lambda);
        row.extend(self.binding_predicate(a, true));
        let dot = self.c_sym(".", SymbolKind::Punctuation);
        row.push(dot);
        let args = std::mem::take(&mut a.args);
        if !args.is_empty() {
            let body = self.single_body("lambda", &args);
            row.push(body);
        }
        self.report_unused_qualifiers("lambda", a);
        self.prefix_row(&row)
    }

    /// Lower a Content MathML `<bind>`. A quantifier or lambda head keeps its
    /// usual presentation; any other binder becomes a visible function-like
    /// form `head(bvars): body`, with a warning that binding scope is not
    /// represented.
    fn build_bind(&mut self, op: &COp, a: &mut Applied) -> NodeId {
        let name = match op {
            COp::Token { name, .. } => name.as_str(),
            COp::Strict { token, .. } => token,
            COp::Func(_) => "",
        };
        match name {
            "forall" => return self.quantifier("\u{2200}", a),
            "exists" => return self.quantifier("\u{2203}", a),
            "lambda" => return self.lambda(a),
            _ => {},
        }
        self.style_warning(
            "Content MathML <bind> binding scope was lowered to a visible presentation form".into(),
        );
        let head = self.operator_value(op);
        self.bind_generic(head, a)
    }

    fn operator_value(&mut self, op: &COp) -> NodeId {
        match op {
            COp::Func(id) => *id,
            COp::Token { name, .. } => self.op_label(name),
            COp::Strict { token, .. } => self.strict_symbol_node(token),
        }
    }

    fn bind_generic(&mut self, head: NodeId, a: &mut Applied) -> NodeId {
        let binders = match self.binding_predicate(a, true) {
            Some(binders) => self.c_fenced("(", ")", &[binders]),
            None => self.empty_row(),
        };
        let args = std::mem::take(&mut a.args);
        let body = if args.is_empty() {
            self.empty_row()
        } else {
            self.single_body("bind", &args)
        };
        self.report_unused_qualifiers("bind", a);
        let colon = self.c_sym(":", SymbolKind::Punctuation);
        self.prefix_row(&[head, binders, colon, body])
    }

    fn c_text(&mut self, s: &str) -> NodeId {
        let sid = self.arena.push_str(s);
        self.arena
            .push_node(CompactNode::Text(TextStyle::Normal, sid))
    }

    /// Build a presentation node from an apply's operator + operands.
    /// Keep lowering temporaries off the stack while the caller reads nested operands.
    #[inline(never)]
    fn build_apply(&mut self, op: &COp, a: &mut Applied) -> NodeId {
        a.claim_intervals(matches!(op, COp::Token { name, .. } if matches!(name.as_str(), "int" | "sum" | "product")));
        let (name, variant) = match op {
            COp::Func(head) => {
                return self.generic_apply(*head, std::mem::take(a), None);
            },
            COp::Token { name, variant } => (name.as_str(), variant.as_deref()),
            COp::Strict { token, arity, name } => {
                if let Some(arity) = arity
                    && a.args.len() != *arity
                {
                    self.style_warning(format!(
                        "Content MathML <csymbol> {name} expects {arity} operand{}, got {}; its name and arguments were kept",
                        if *arity == 1 { "" } else { "s" }, a.args.len()
                    ));
                    return self.generic_named(name, a);
                }
                (*token, None)
            },
        };
        let id = self.build_token_apply(name, variant, a);
        self.report_unused_qualifiers(name, a);
        id
    }

    /// Report qualifiers that the lowering of `owner` did not use.
    fn report_unused_qualifiers(&mut self, owner: &str, a: &Applied) {
        for qualifier in a.unused_qualifiers() {
            self.style_warning(format!(
                "Content MathML qualifier <{qualifier}> is not used by <{owner}> and was dropped"
            ));
        }
    }

    /// `head ⁡ (args)`, or the head alone without arguments.
    fn apply_function(&mut self, head: NodeId, args: &[NodeId]) -> NodeId {
        if args.is_empty() {
            return head;
        }
        let compound_head = matches!(self.arena.node(head), CompactNode::Row(span) if !span.is_empty())
            || self.is_nary_node(head);
        let (head, arg) = if compound_head {
            let head = self.parenthesize(head);
            let items = self.comma_items(args);
            (head, self.c_fenced("(", ")", &items))
        } else {
            (head, self.func_arg(args))
        };
        self.function_row(head, arg)
    }

    /// The operand of an operator that takes exactly one. More operands are
    /// kept as a comma list and reported.
    fn single_body(&mut self, owner: &str, args: &[NodeId]) -> NodeId {
        match args {
            [] => self.empty_row(),
            [only] => *only,
            _ => self.extra_operands(owner, 1, args),
        }
    }

    /// Keep `args` as one comma-separated operand and report that `owner`
    /// expected `expected` of them.
    fn extra_operands(&mut self, owner: &str, expected: usize, args: &[NodeId]) -> NodeId {
        if args.len() > 1 {
            self.style_warning(format!(
                "Content MathML <{owner}> expects {expected} operand{}; the extra operands were kept as a list",
                if expected == 1 { "" } else { "s" }
            ));
        }
        self.func_arg_raw(args)
    }

    /// A function application with every qualifier shown as a script on the
    /// head: `f_{x∈D}^{b}(args)`. Standard named operators (`max`, `min`, …)
    /// use this form by convention; for any other head the scripts are an
    /// interpretation and are reported.
    fn generic_apply(&mut self, head: NodeId, mut a: Applied, token: Option<&str>) -> NodeId {
        let head = if a.has_qualifiers() {
            if !token.is_some_and(qualified_named_operator)
                || a.degree.is_some()
                || a.logbase.is_some()
                || a.momentabout.is_some()
                || a.bvar_degrees.iter().any(Option::is_some)
            {
                self.style_warning(format!(
                    "Content MathML qualifiers on {} were shown as scripts on the operator",
                    token.map_or_else(|| "a function".to_owned(), |t| format!("<{t}>"))
                ));
            }
            let notation = if matches!(token, Some("max" | "min")) {
                RangeNotation::Predicate { show_vars: true }
            } else {
                RangeNotation::Limits
            };
            self.qualified_head(head, &mut a, notation)
        } else {
            head
        };
        let args = std::mem::take(&mut a.args);
        self.apply_function(head, &args)
    }

    fn qualified_head(&mut self, head: NodeId, a: &mut Applied, notation: RangeNotation) -> NodeId {
        let (mut lower, mut upper) = self
            .lower_qualifier(a, notation)
            .map_or((None, None), |(lower, upper)| (Some(lower), upper));
        let mut lower_extra: SmallVec<[NodeId; 4]> = SmallVec::new();
        lower_extra.extend(lower.take());
        lower_extra.extend(a.logbase.take());
        lower_extra.extend(a.momentabout.take());
        let lower = (!lower_extra.is_empty()).then(|| self.combine_qualifiers(&lower_extra));
        let mut upper_parts: SmallVec<[NodeId; 2]> = SmallVec::new();
        upper_parts.extend(upper.take());
        upper_parts.extend(a.degree.take());
        upper_parts.extend(std::mem::take(&mut a.bvar_degrees).into_iter().flatten());
        let upper = (!upper_parts.is_empty()).then(|| self.combine_qualifiers(&upper_parts));
        let lower = lower.filter(|&id| !self.is_empty_node(id));
        match (lower, upper) {
            (Some(sub), Some(sup)) => self.arena.push_node(CompactNode::SubSup {
                base: head,
                sub,
                sup,
            }),
            (Some(sub), None) => self.c_sub(head, sub),
            (None, Some(sup)) => self.c_sup(head, sup),
            (None, None) => head,
        }
    }

    /// Infix operators whose meaning needs at least two operands. With fewer
    /// the symbol would vanish (`eq(a)` → `a`), so they use the named form.
    fn infix_needs_two(token: &str) -> bool {
        !matches!(
            token,
            "plus" | "times" | "and" | "or" | "xor" | "union" | "intersect" | "compose"
        )
    }

    fn build_token_apply(&mut self, token: &str, variant: Option<&str>, a: &mut Applied) -> NodeId {
        use SymbolKind::*;
        if matches!(token, "max" | "min") && a.has_range_qualifiers() && a.args.len() != 1 {
            self.style_warning(format!(
                "Content MathML qualified <{token}> expects 1 operand, got {}; its arguments were kept",
                a.args.len()
            ));
        }
        if matches!(token, "selector" | "domain" | "codomain" | "image") {
            self.style_warning(format!(
                "Content MathML operator <{token}> was lowered generically; its semantic metadata is not represented"
            ));
        }
        if let Some(op) = big_operator(token)
            && a.has_range_qualifiers()
        {
            return self.nary(op, token, a);
        }
        let mut args = std::mem::take(&mut a.args);
        if token == "tendsto"
            && args.len() != 2
            && let Some(side) = variant
        {
            self.style_warning(format!(
                "Content MathML <tendsto> direction {side:?} needs a source and a destination; its direction was dropped"
            ));
        }
        if token == "tendsto" && args.len() == 2 {
            match variant.map(str::trim) {
                None | Some("") => {},
                Some(side @ ("two-sided" | "all")) => self.style_warning(format!(
                    "Content MathML <tendsto> direction {side:?} was presented as an ordinary approach arrow"
                )),
                Some(side @ ("above" | "below")) => {
                    let sign = if side == "above" { "+" } else { "\u{2212}" };
                    let sign = self.c_sym(sign, BinaryOp);
                    let target = self.group_operator_body(args[1]);
                    args[1] = self.c_sup(target, sign);
                },
                Some(other) => self.style_warning(format!(
                    "Content MathML <tendsto type=\"{other}\"> is not a known direction; it was dropped"
                )),
            }
        }
        if matches!(token, "minus" | "unary_minus") && args.len() == 1 {
            let m = self.c_sym("\u{2212}", SymbolKind::BinaryOp);
            let arg = self.parenthesize(args[0]);
            let row = [m, arg];
            return self.c_row(&row);
        }
        if let Some(arity) = fixed_arity(token)
            && args.len() != arity
        {
            self.style_warning(format!(
                "Content MathML <{token}> expects {arity} operand{}, got {}; it was written as a named function",
                if arity == 1 { "" } else { "s" },
                args.len()
            ));
            a.args = args;
            return self.generic_named(token, a);
        }
        if let Some(spec) = Self::infix_spec(token) {
            if args.is_empty() || (args.len() == 1 && Self::infix_needs_two(token)) {
                self.style_warning(format!(
                    "Content MathML <{token}> has fewer operands than its infix form needs; it was written as a named function"
                ));
                a.args = args;
                return self.generic_named(token, a);
            }
            return self.join_classified_infix(&args, spec);
        }
        match token {
            "divide" => self.c_frac(args[0], args[1]),
            "power" => {
                let base = self.script_base(args[0]);
                self.c_sup(base, args[1])
            },
            "root" => {
                let radicand = self.single_body("root", &args);
                match a.degree.take() {
                    Some(d) if !self.is_two(d) => self
                        .arena
                        .push_node(CompactNode::Root { index: d, radicand }),
                    _ => self.arena.push_node(CompactNode::Sqrt(radicand)),
                }
            },
            "abs" | "card" => {
                let inner = self.func_arg_raw(&args);
                self.c_fenced("|", "|", &[inner])
            },
            "floor" => {
                let inner = self.func_arg_raw(&args);
                self.c_fenced("\u{230A}", "\u{230B}", &[inner])
            },
            "ceiling" => {
                let inner = self.func_arg_raw(&args);
                self.c_fenced("\u{2308}", "\u{2309}", &[inner])
            },
            "factorial" => {
                let base = self.maybe_paren(args.first().copied());
                let bang = self.c_sym("!", Ordinary);
                let row = [base, bang];
                self.c_row(&row)
            },
            "conjugate" => {
                let base = self.func_arg_raw(&args);
                self.c_overbar(base)
            },
            "mean" if !a.has_qualifiers() => {
                let base = self.func_arg_raw(&args);
                self.c_overbar(base)
            },
            "not" => {
                let arg = self.maybe_paren(args.first().copied());
                let neg = self.c_sym("\u{00AC}", Ordinary);
                let row = [neg, arg];
                self.prefix_row(&row)
            },
            "transpose" => {
                let base = self.func_arg_raw(&args);
                let base = self.script_base(base);
                let t = self.c_ident("T");
                self.c_sup(base, t)
            },
            "inverse" => {
                let base = self.func_arg_raw(&args);
                let base = self.script_base(base);
                let m1 = self.c_num("-1");
                self.c_sup(base, m1)
            },
            "real" => self.prefix_symbol("\u{211C}", &args), // ℜ
            "imaginary" => self.prefix_symbol("\u{2111}", &args), // ℑ
            "grad" => self.prefix_symbol("\u{2207}", &args),
            "laplacian" => {
                let nabla = self.c_sym("\u{2207}", Ordinary);
                let two = self.c_num("2");
                let sq = self.c_sup(nabla, two);
                let arg = self.func_arg(&args);
                let row = [sq, arg];
                self.prefix_row(&row)
            },
            "divergence" => {
                let nabla = self.c_sym("\u{2207}", Ordinary);
                let dot = self.c_sym("\u{22C5}", BinaryOp);
                let arg = self.func_arg(&args);
                let row = [nabla, dot, arg];
                self.prefix_row(&row)
            },
            "curl" => {
                let nabla = self.c_sym("\u{2207}", Ordinary);
                let cross = self.c_sym("\u{00D7}", BinaryOp);
                let arg = self.func_arg(&args);
                let row = [nabla, cross, arg];
                self.prefix_row(&row)
            },
            "forall" | "exists" => {
                a.args = args;
                let sym = if token == "forall" {
                    "\u{2200}"
                } else {
                    "\u{2203}"
                };
                self.quantifier_in(sym, token, a)
            },
            "int" => {
                a.args = args;
                self.integral(a)
            },
            "limit" => {
                a.args = args;
                self.limit(a)
            },
            "diff" | "partialdiff" => {
                a.args = args;
                self.derivative(a, token == "partialdiff")
            },
            "moment" => self.moment(&args, a),
            "lambda" => {
                a.args = args;
                let mut taken = std::mem::take(a);
                self.lambda(&mut taken)
            },
            // Functions with the token as upright label
            "log" => {
                let label = self.c_op_named("log");
                let head = if let Some(b) = a.logbase.take() {
                    self.c_sub(label, b)
                } else {
                    label
                };
                self.apply_function_always(head, &args)
            },
            _ => {
                a.args = args;
                self.generic_named(token, a)
            },
        }
    }

    /// `name(args)` with the token as an upright operator name, qualifiers
    /// shown as scripts.
    fn generic_named(&mut self, token: &str, a: &mut Applied) -> NodeId {
        let label = self.c_op_named(token);
        let taken = std::mem::take(a);
        self.generic_apply(label, taken, Some(token))
    }

    /// `head ⁡ arg`, keeping the function-application marker even for an
    /// empty argument (the historical `log` form).
    fn apply_function_always(&mut self, head: NodeId, args: &[NodeId]) -> NodeId {
        let arg = self.func_arg(args);
        self.function_row(head, arg)
    }

    fn function_row(&mut self, head: NodeId, arg: NodeId) -> NodeId {
        let af = self.c_sym("\u{2061}", SymbolKind::Ordinary);
        if matches!(self.arena.node(arg), CompactNode::Fenced { .. }) {
            self.c_row(&[head, af, arg])
        } else {
            self.prefix_row(&[head, af, arg])
        }
    }

    /// `⟨X^{n}⟩_{p}`: the n-th moment of X about p (MathML 3 `moment` with `degree` and `momentabout`).
    fn moment(&mut self, args: &[NodeId], a: &mut Applied) -> NodeId {
        let inner = self.func_arg_raw(args);
        let inner = match a.degree.take() {
            Some(degree) => {
                let base = if self.is_simple(inner) {
                    inner
                } else {
                    self.c_fenced("(", ")", &[inner])
                };
                self.c_sup(base, degree)
            },
            None => inner,
        };
        let angle = self.c_fenced("\u{27E8}", "\u{27E9}", &[inner]);
        match a.momentabout.take() {
            Some(about) => self.c_sub(angle, about),
            None => angle,
        }
    }

    /// Like `func_arg`, but never strips to a bare leaf — used where we always
    /// want the raw single content (e.g. inside |·|).
    fn func_arg_raw(&mut self, args: &[NodeId]) -> NodeId {
        match args.len() {
            0 => self.empty_row(),
            1 => args[0],
            _ => {
                let mut items: SmallVec<[NodeId; 8]> = SmallVec::new();
                for (i, &x) in args.iter().enumerate() {
                    if i > 0 {
                        let c = self.c_sym(",", SymbolKind::Punctuation);
                        items.push(c);
                    }
                    items.push(x);
                }
                self.c_row(&items)
            },
        }
    }

    fn maybe_paren(&mut self, arg: Option<NodeId>) -> NodeId {
        match arg {
            None => self.empty_row(),
            Some(id) if self.is_simple(id) => id,
            Some(id) => self.c_fenced("(", ")", &[id]),
        }
    }

    fn prefix_symbol(&mut self, sym: &str, args: &[NodeId]) -> NodeId {
        // `ℜ` and `ℑ` are letters, as `\Re` and `\Im` are; `∇` is not.
        let s = if sym.chars().all(char::is_alphabetic) {
            self.c_ident(sym)
        } else {
            self.c_sym(sym, SymbolKind::Ordinary)
        };
        if args.is_empty() {
            return s;
        }
        let arg = self.func_arg(args);
        let row = [s, arg];
        self.prefix_row(&row)
    }

    fn is_two(&self, id: NodeId) -> bool {
        if let CompactNode::Number(sid) = self.arena.node(id) {
            return self.arena.str_val(*sid).trim() == "2";
        }
        false
    }

    fn op_label(&mut self, token: &str) -> NodeId {
        self.c_op_named(token)
    }

    fn quantifier(&mut self, sym: &str, a: &mut Applied) -> NodeId {
        let owner = if sym == "\u{2200}" {
            "forall"
        } else {
            "exists"
        };
        let id = self.quantifier_in(sym, owner, a);
        self.report_unused_qualifiers(owner, a);
        id
    }

    /// `∀ x ∈ D, cond : body` (MathML 3 §4.3.7).
    fn quantifier_in(&mut self, sym: &str, owner: &str, a: &mut Applied) -> NodeId {
        let mut row: SmallVec<[NodeId; 8]> = SmallVec::new();
        let q = self.c_sym(sym, SymbolKind::Ordinary);
        row.push(q);
        row.extend(self.binding_predicate(a, true));
        let args = std::mem::take(&mut a.args);
        if !args.is_empty() {
            let body = self.single_body(owner, &args);
            let colon = self.c_sym(":", SymbolKind::Punctuation);
            row.push(colon);
            row.push(body);
        }
        self.prefix_row(&row)
    }

    /// A row inside a large operator's body needs visible grouping in linear notation.
    fn group_operator_body(&mut self, id: NodeId) -> NodeId {
        if matches!(self.arena.node(id), CompactNode::Row(span) if !span.is_empty()) {
            self.parenthesize(id)
        } else {
            id
        }
    }

    /// A big operator `∑`, `∏`, `⋃`, … with its qualifiers as limits.
    fn nary(&mut self, op: char, owner: &str, a: &mut Applied) -> NodeId {
        let (sub, sup) = match self.lower_qualifier(a, RangeNotation::Limits) {
            Some((lower, upper)) => (lower, upper.unwrap_or_else(|| self.empty_row())),
            None => (self.empty_row(), self.empty_row()),
        };
        let args = std::mem::take(&mut a.args);
        let body = self.single_body(owner, &args);
        let body = self.group_operator_body(body);
        self.arena.push_node(CompactNode::Nary {
            op,
            sub,
            sup,
            body,
            limits: LimitStyle::Default,
        })
    }

    /// The endpoints of a closed two-element interval, `[a, b]`.
    fn closed_interval_bounds(&self, id: NodeId) -> Option<(NodeId, NodeId)> {
        let CompactNode::Fenced {
            open,
            close,
            content,
        } = *self.arena.node(id)
        else {
            return None;
        };
        if self.arena.str_val(open) != "[" || self.arena.str_val(close) != "]" {
            return None;
        }
        match *self.arena.children(content) {
            [low, comma, high] if matches!(self.arena.node(comma), CompactNode::Symbol(SymbolKind::Punctuation, sid) if self.arena.str_val(*sid) == ",") => {
                Some((low, high))
            },
            _ => None,
        }
    }

    fn binding_predicate(&mut self, a: &mut Applied, show_vars: bool) -> Option<NodeId> {
        self.lower_qualifier(a, RangeNotation::Predicate { show_vars })
            .map(|(predicate, _)| predicate)
    }

    /// Binder predicates keep both endpoints beside the variable. Only limit
    /// scripts use the lower endpoint as an initial value and split off the upper.
    fn lower_qualifier(
        &mut self,
        a: &mut Applied,
        notation: RangeNotation,
    ) -> Option<(NodeId, Option<NodeId>)> {
        let variable_count = a.bvars.len();
        let vars = (variable_count > 0).then(|| self.list_bvars(&a.bvars));
        a.bvars.clear();
        let mut show_vars = matches!(
            notation,
            RangeNotation::Limits | RangeNotation::Predicate { show_vars: true }
        );
        let mut parts: SmallVec<[NodeId; 4]> = SmallVec::new();
        let mut low = a.lowlimit.take();
        let mut upper = a.uplimit.take();
        let mut interval = a.interval.take();

        if variable_count > 1 && (low.is_some() || upper.is_some()) {
            self.style_warning("Content MathML lowlimit/uplimit with multiple bound variables were shown as joint limits".into());
        }
        if matches!(notation, RangeNotation::Predicate { .. }) {
            if low.is_some() || upper.is_some() {
                let mut bounds: SmallVec<[NodeId; 5]> = SmallVec::new();
                if let Some(vars) = vars {
                    if let Some(low) = low {
                        bounds.extend([low, self.c_sym("≤", SymbolKind::Relation)]);
                    }
                    bounds.push(vars);
                    if let Some(high) = upper.take() {
                        bounds.extend([self.c_sym("≤", SymbolKind::Relation), high]);
                    }
                    show_vars = false;
                } else {
                    self.style_warning("Content MathML limit qualifiers have no bound variable; the endpoints were shown as a range".into());
                    bounds.extend(low);
                    bounds.push(self.c_sym("…", SymbolKind::Ordinary));
                    bounds.extend(upper.take());
                }
                parts.push(self.c_row(&bounds));
            }
        } else {
            if variable_count <= 1
                && low.is_none()
                && upper.is_none()
                && let Some((from, to)) = interval.and_then(|id| self.closed_interval_bounds(id))
            {
                low = Some(from);
                upper = Some(to);
                interval = None;
            }
            if let Some(low) = low {
                if let Some(vars) = vars
                    && matches!(notation, RangeNotation::Limits)
                {
                    let eq = self.c_sym("=", SymbolKind::Relation);
                    parts.push(self.c_row(&[vars, eq, low]));
                    show_vars = false;
                } else {
                    parts.push(low);
                }
            }
        }
        let mut domains = std::mem::take(&mut a.domains);
        if let Some(interval) = interval {
            domains.insert(0, interval);
        }
        if let Some(domain) = self.join_restrictions(&domains, "intersect") {
            if let Some(vars) = vars {
                let vars = if variable_count > 1 {
                    self.c_fenced("(", ")", &[vars])
                } else {
                    vars
                };
                let belongs = self.c_sym("∈", SymbolKind::Relation);
                parts.push(self.c_row(&[vars, belongs, domain]));
                show_vars = false;
            } else {
                parts.push(domain);
            }
        }
        if show_vars {
            parts.extend(vars);
        }
        parts.extend(self.join_restrictions(&a.conditions, "and"));
        a.conditions.clear();
        if parts.is_empty() && upper.is_none() {
            return None;
        }
        Some((self.combine_qualifiers(&parts), upper))
    }

    /// Multiple domains intersect and multiple conditions are conjoined (MathML 3 §4.6).
    fn join_restrictions(&mut self, parts: &[NodeId], operator: &str) -> Option<NodeId> {
        match parts {
            [] => None,
            [part] => Some(*part),
            _ => Some(self.join_classified_infix(parts, Self::infix_spec(operator).unwrap())),
        }
    }

    fn combine_qualifiers(&mut self, parts: &[NodeId]) -> NodeId {
        match parts {
            [] => self.empty_row(),
            [only] => *only,
            _ => {
                let mut row: SmallVec<[NodeId; 8]> = SmallVec::new();
                for (i, &part) in parts.iter().enumerate() {
                    if i > 0 {
                        row.push(self.c_sym(",", SymbolKind::Punctuation));
                    }
                    row.push(part);
                }
                self.c_row(&row)
            },
        }
    }

    /// `∫_{low}^{up} f dx dy`: bound variables become the differentials,
    /// every other range qualifier a part of the lower limit.
    fn integral(&mut self, a: &mut Applied) -> NodeId {
        let bvars = a.bvars.clone();
        let degrees = std::mem::take(&mut a.bvar_degrees);
        if degrees.iter().any(Option::is_some) {
            self.style_warning(
                "Content MathML <degree> on an <int> bound variable was shown as a power on the differential variable; the integration order is not represented".into(),
            );
        }
        let (sub, sup) = match self.lower_qualifier(a, RangeNotation::Integral) {
            Some((lower, upper)) => (lower, upper.unwrap_or_else(|| self.empty_row())),
            None => (self.empty_row(), self.empty_row()),
        };
        let args = std::mem::take(&mut a.args);
        let integrand = self.single_body("int", &args);
        // body = integrand d(bvar₁) d(bvar₂) …
        let mut body: SmallVec<[NodeId; 8]> = SmallVec::new();
        body.push(self.group_operator_body(integrand));
        for (index, &bv) in bvars.iter().enumerate() {
            let d = self.c_ident("d");
            body.push(d);
            let bv = match degrees.get(index).copied().flatten() {
                Some(degree) => self.c_sup(bv, degree),
                None => bv,
            };
            body.push(bv);
        }
        let body = self.c_row(&body);
        self.arena.push_node(CompactNode::Nary {
            op: '\u{222B}',
            sub,
            sup,
            body,
            limits: LimitStyle::SubSup,
        })
    }

    /// `lim_{x → a, cond} f`.
    fn limit(&mut self, a: &mut Applied) -> NodeId {
        let lim = self.c_op_named("lim");
        let mut parts: SmallVec<[NodeId; 4]> = SmallVec::new();
        let bvars = std::mem::take(&mut a.bvars);
        let mut bvar_list = (!bvars.is_empty()).then(|| self.list_bvars(&bvars));
        if let Some(low) = a.lowlimit.take() {
            match bvar_list.take() {
                Some(vars) => {
                    let to = self.c_sym("\u{2192}", SymbolKind::Relation);
                    parts.push(self.c_row(&[vars, to, low]));
                },
                None => parts.push(low),
            }
        }
        parts.extend(bvar_list);
        parts.extend(self.join_restrictions(&a.conditions, "and"));
        a.conditions.clear();
        let under = self.combine_qualifiers(&parts);
        let head = self.arena.push_node(CompactNode::Underscript {
            base: lim,
            under,
            movable_limits: true,
        });
        let args = std::mem::take(&mut a.args);
        let body = self.single_body("limit", &args);
        let body = self.group_operator_body(body);
        self.prefix_row(&[head, body])
    }

    fn numeric_degree(&self, id: NodeId) -> Option<u32> {
        let CompactNode::Number(sid) = *self.arena.node(id) else {
            return None;
        };
        self.arena.str_val(sid).trim().parse().ok()
    }

    fn degree_for_bvar(&self, a: &Applied, index: usize) -> Option<NodeId> {
        let per_bvar = a.bvar_degrees.get(index).copied().flatten();
        per_bvar.or_else(|| (a.bvars.len() == 1).then_some(a.degree).flatten())
    }

    fn derivative_order(&mut self, a: &Applied) -> Option<NodeId> {
        if let Some(degree) = a.degree.filter(|&id| !self.is_empty_node(id)) {
            return Some(degree);
        }
        if a.bvars.len() == 1 {
            return self.degree_for_bvar(a, 0);
        }
        if a.bvar_degrees.iter().all(Option::is_none) {
            // A mixed derivative has one differentiation for each bvar.
            return Some(self.c_num(a.bvars.len().to_string().as_str()));
        }

        // Sum per-bvar orders.  Numeric orders can stay a compact literal;
        // symbolic orders are kept as an explicit `n + m` superscript rather
        // than being replaced by the number of variables.
        let mut terms: SmallVec<[NodeId; 4]> = SmallVec::new();
        let mut total = 0u32;
        let mut numeric = true;
        for index in 0..a.bvars.len() {
            let degree = a
                .bvar_degrees
                .get(index)
                .copied()
                .flatten()
                .unwrap_or_else(|| self.c_num("1"));
            if let Some(value) = self.numeric_degree(degree) {
                let Some(sum) = total.checked_add(value) else {
                    // Keep the authored numeric terms and render their sum
                    // explicitly below; saturating here would silently turn
                    // a requested order into a different derivative.
                    numeric = false;
                    terms.push(degree);
                    continue;
                };
                total = sum;
            } else {
                numeric = false;
            }
            terms.push(degree);
        }
        if numeric {
            Some(self.c_num(total.to_string().as_str()))
        } else {
            let mut order: SmallVec<[NodeId; 8]> = SmallVec::new();
            for (index, term) in terms.iter().copied().enumerate() {
                if index > 0 {
                    order.push(self.c_sym("+", SymbolKind::BinaryOp));
                }
                order.push(term);
            }
            Some(self.c_row(&order))
        }
    }

    fn degree_is_one(&self, id: NodeId) -> bool {
        self.numeric_degree(id) == Some(1)
    }

    fn derivative_numerator(&mut self, marker: NodeId, order: Option<NodeId>) -> NodeId {
        match order {
            Some(order) if !self.is_empty_node(order) && !self.degree_is_one(order) => {
                self.c_sup(marker, order)
            },
            _ => marker,
        }
    }

    fn derivative_denominator(&mut self, marker: &str, a: &Applied) -> NodeId {
        let mut den: SmallVec<[NodeId; 8]> = SmallVec::new();
        for (index, &bv) in a.bvars.iter().enumerate() {
            den.push(self.c_sym(marker, SymbolKind::Ordinary));
            let variable = match self.degree_for_bvar(a, index) {
                Some(degree) if !self.is_empty_node(degree) && !self.degree_is_one(degree) => {
                    self.c_sup(bv, degree)
                },
                _ => bv,
            };
            den.push(variable);
        }
        self.c_row(&den)
    }

    fn derivative_body(&mut self, id: NodeId) -> NodeId {
        // The derivative operator applies to the complete Content operand;
        // keep products, function applications, and other compound bodies
        // together just as we already do for sums and relations.
        self.parenthesize(id)
    }

    /// Lower the standard function form of `<partialdiff>`.  In this form the
    /// first argument is a Content MathML list of argument positions and the
    /// second argument is the function itself, for example
    /// `partialdiff(list(1, 1, 3), f)`.  The presentation AST has no dedicated
    /// partial-derivative operator, so retain the complete operation as
    /// `D_(1,1,3) f` instead of returning only the list or only the function.
    fn partialdiff_function_form(&mut self, args: &[NodeId]) -> Option<NodeId> {
        let [list, function] = args else {
            return None;
        };
        let CompactNode::Fenced {
            open,
            close,
            content,
        } = *self.arena.node(*list)
        else {
            return None;
        };
        if self.arena.str_val(open) != "[" || self.arena.str_val(close) != "]" {
            return None;
        }
        let indices = self.arena.children(content).to_vec();
        if indices.is_empty() {
            return None;
        }
        let d = self.c_ident("D");
        let index_list = self.c_row(&indices);
        let derivative = self.c_sub(d, index_list);
        let function = self.derivative_body(*function);
        Some(self.prefix_row(&[derivative, function]))
    }

    fn derivative(&mut self, a: &mut Applied, partial: bool) -> NodeId {
        let owner = if partial { "partialdiff" } else { "diff" };
        let args = std::mem::take(&mut a.args);
        if a.bvars.is_empty()
            && partial
            && a.first_arg_is_list
            && let Some(function_form) = self.partialdiff_function_form(&args)
        {
            return function_form;
        }
        let f = self.single_body(owner, &args);
        if a.bvars.is_empty() {
            if partial {
                self.style_warning(
                    "Content MathML partialdiff has no bound variable or function index list; the variables of the partial derivative are not represented"
                        .into(),
                );
                // Keep the operation visible: `∂ f`.
                let marker = self.c_sym("\u{2202}", SymbolKind::Ordinary);
                let body = self.derivative_body(f);
                return self.prefix_row(&[marker, body]);
            }
            if a.degree.take().is_some() {
                self.style_warning(
                    "Content MathML diff degree has no bound variable; derivative order was not represented"
                        .into(),
                );
            }
            // With no bound variable there is no faithful denominator.  Keep
            // the historical prime fallback rather than inventing one.
            let prime = self.c_sym("\u{2032}", SymbolKind::Ordinary);
            return self.c_sup(f, prime);
        }

        let marker = if partial {
            self.c_sym("\u{2202}", SymbolKind::Ordinary)
        } else {
            self.c_ident("d")
        };
        let order = self.derivative_order(a);
        let numerator = self.derivative_numerator(marker, order);
        let denominator = self.derivative_denominator(if partial { "\u{2202}" } else { "d" }, a);
        a.bvars.clear();
        a.bvar_degrees.clear();
        a.degree = None;
        let frac = self.c_frac(numerator, denominator);
        let body = self.derivative_body(f);
        self.prefix_row(&[frac, body])
    }
}
