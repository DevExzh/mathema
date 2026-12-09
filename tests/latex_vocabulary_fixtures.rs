//! The LaTeX writer's command vocabulary, pinned.
//!
//! Every control sequence and environment the writer emits (with the default
//! configuration) for a fixed set of inputs must be on one of the lists
//! below: [`PORTABLE`] for what MathJax 3 and 4 in their default
//! configuration, KaTeX and pdfLaTeX all read, or one of the lists of known
//! limitations, which `docs/latex-output.md` describes. A command that is on
//! none fails this test: check it in those engines before adding it.
//!
//! The inputs (`tests/fixtures/latex-vocabulary/inputs.tsv`) are, for each
//! command the writer was seen to write over the fuzz corpora, the repository's
//! tests and generated rows, the shortest input that makes it write it. Every
//! character with a LaTeX command is also written as a MathML identifier and
//! operator.

use mathema::{Format, convert};
use std::collections::BTreeMap;

/// Commands and environments (`env:name`) that MathJax 3.2.2 and 4.1.3 with
/// their default TeX packages (autoloading included), KaTeX 0.16.47 and
/// pdfLaTeX with amsmath, amssymb, xcolor and the optional packages of
/// `docs/latex-output.md` all read.
const PORTABLE: &[&str] = &[
    r"\ ",
    r"\!",
    r"\#",
    r"\$",
    r"\%",
    r"\&",
    r"\,",
    r"\:",
    r"\;",
    r"\And",
    r"\Big",
    r"\Bigg",
    r"\Biggl",
    r"\Biggm",
    r"\Biggr",
    r"\Bigl",
    r"\Bigm",
    r"\Bigr",
    r"\Bumpeq",
    r"\Cap",
    r"\Cup",
    r"\Delta",
    r"\Downarrow",
    r"\Finv",
    r"\Game",
    r"\Gamma",
    r"\Huge",
    r"\Im",
    r"\LARGE",
    r"\Lambda",
    r"\Large",
    r"\Leftarrow",
    r"\Leftrightarrow",
    r"\Lleftarrow",
    r"\Longleftarrow",
    r"\Longleftrightarrow",
    r"\Longrightarrow",
    r"\Lsh",
    r"\Omega",
    r"\Phi",
    r"\Pi",
    r"\Pr",
    r"\Psi",
    r"\Re",
    r"\Rightarrow",
    r"\Rrightarrow",
    r"\Rsh",
    r"\Sigma",
    r"\Subset",
    r"\Supset",
    r"\Theta",
    r"\Uparrow",
    r"\Updownarrow",
    r"\Upsilon",
    r"\Vdash",
    r"\Vert",
    r"\Vvdash",
    r"\Xi",
    r"\\",
    r"\^",
    r"\_",
    r"\acute",
    r"\aleph",
    r"\alpha",
    r"\amalg",
    r"\angle",
    r"\approx",
    r"\approxeq",
    r"\arccos",
    r"\arcsin",
    r"\arctan",
    r"\arg",
    r"\ast",
    r"\asymp",
    r"\backepsilon",
    r"\backprime",
    r"\backsim",
    r"\backsimeq",
    r"\backslash",
    r"\bar",
    r"\barwedge",
    r"\bcancel",
    r"\because",
    r"\begin",
    r"\beta",
    r"\beth",
    r"\between",
    r"\big",
    r"\bigcap",
    r"\bigcirc",
    r"\bigcup",
    r"\bigg",
    r"\biggl",
    r"\biggm",
    r"\biggr",
    r"\bigl",
    r"\bigm",
    r"\bigodot",
    r"\bigoplus",
    r"\bigotimes",
    r"\bigr",
    r"\bigsqcup",
    r"\bigstar",
    r"\bigtriangledown",
    r"\bigtriangleup",
    r"\biguplus",
    r"\bigvee",
    r"\bigwedge",
    r"\binom",
    r"\blacklozenge",
    r"\blacksquare",
    r"\blacktriangle",
    r"\blacktriangledown",
    r"\blacktriangleleft",
    r"\blacktriangleright",
    r"\bmod",
    r"\boldsymbol",
    r"\bot",
    r"\bowtie",
    r"\boxdot",
    r"\boxed",
    r"\boxminus",
    r"\boxplus",
    r"\boxtimes",
    r"\breve",
    r"\bullet",
    r"\bumpeq",
    r"\cancel",
    r"\cap",
    r"\cdot",
    r"\cdotp",
    r"\cdots",
    r"\centerdot",
    r"\cfrac",
    r"\check",
    r"\checkmark",
    r"\chi",
    r"\circ",
    r"\circeq",
    r"\circlearrowleft",
    r"\circlearrowright",
    r"\circledR",
    r"\circledS",
    r"\circledast",
    r"\circledcirc",
    r"\circleddash",
    r"\clubsuit",
    r"\colon",
    r"\colorbox",
    r"\complement",
    r"\cong",
    r"\coprod",
    r"\cos",
    r"\cosh",
    r"\cot",
    r"\coth",
    r"\csc",
    r"\cup",
    r"\curlyeqprec",
    r"\curlyeqsucc",
    r"\curlyvee",
    r"\curlywedge",
    r"\curvearrowleft",
    r"\curvearrowright",
    r"\dagger",
    r"\daleth",
    r"\dashleftarrow",
    r"\dashrightarrow",
    r"\dashv",
    r"\ddagger",
    r"\ddddot",
    r"\dddot",
    r"\ddot",
    r"\ddots",
    r"\deg",
    r"\delta",
    r"\det",
    r"\dfrac",
    r"\diagdown",
    r"\diagup",
    r"\diamond",
    r"\diamondsuit",
    r"\dim",
    r"\displaystyle",
    r"\div",
    r"\divideontimes",
    r"\dot",
    r"\doteq",
    r"\doteqdot",
    r"\dotplus",
    r"\doublebarwedge",
    r"\downarrow",
    r"\downdownarrows",
    r"\downharpoonleft",
    r"\downharpoonright",
    r"\ell",
    r"\emptyset",
    r"\end",
    r"\enspace",
    r"\epsilon",
    r"\eqcirc",
    r"\eqsim",
    r"\eqslantgtr",
    r"\eqslantless",
    r"\equiv",
    r"\eta",
    r"\eth",
    r"\exists",
    r"\exp",
    r"\fallingdotseq",
    r"\fcolorbox",
    r"\flat",
    r"\forall",
    r"\frac",
    r"\frown",
    r"\gamma",
    r"\gcd",
    r"\genfrac",
    r"\geq",
    r"\geqq",
    r"\geqslant",
    r"\gg",
    r"\ggg",
    r"\gimel",
    r"\gnapprox",
    r"\gneq",
    r"\gneqq",
    r"\gnsim",
    r"\grave",
    r"\gtrapprox",
    r"\gtrdot",
    r"\gtreqless",
    r"\gtreqqless",
    r"\gtrless",
    r"\gtrsim",
    r"\hat",
    r"\hbar",
    r"\hdashline",
    r"\heartsuit",
    r"\hline",
    r"\hom",
    r"\hookleftarrow",
    r"\hookrightarrow",
    r"\hphantom",
    r"\hspace",
    r"\huge",
    r"\iiint",
    r"\iint",
    r"\imath",
    r"\in",
    r"\inf",
    r"\infty",
    r"\injlim",
    r"\int",
    r"\intercal",
    r"\intop",
    r"\iota",
    r"\jmath",
    r"\kappa",
    r"\ker",
    r"\kern",
    r"\lVert",
    r"\lambda",
    r"\langle",
    r"\large",
    r"\lbrack",
    r"\lceil",
    r"\ldotp",
    r"\ldots",
    r"\leadsto",
    r"\left",
    r"\leftarrow",
    r"\leftarrowtail",
    r"\leftharpoondown",
    r"\leftharpoonup",
    r"\leftleftarrows",
    r"\leftrightarrow",
    r"\leftrightarrows",
    r"\leftrightharpoons",
    r"\leftrightsquigarrow",
    r"\leftthreetimes",
    r"\leq",
    r"\leqq",
    r"\leqslant",
    r"\lessapprox",
    r"\lessdot",
    r"\lesseqgtr",
    r"\lesseqqgtr",
    r"\lessgtr",
    r"\lesssim",
    r"\lfloor",
    r"\lg",
    r"\lgroup",
    r"\lhd",
    r"\lim",
    r"\liminf",
    r"\limits",
    r"\limsup",
    r"\ll",
    r"\llcorner",
    r"\lll",
    r"\lmoustache",
    r"\ln",
    r"\lnapprox",
    r"\lneq",
    r"\lneqq",
    r"\lnsim",
    r"\log",
    r"\longleftarrow",
    r"\longleftrightarrow",
    r"\longmapsto",
    r"\longrightarrow",
    r"\looparrowleft",
    r"\looparrowright",
    r"\lozenge",
    r"\lrcorner",
    r"\ltimes",
    r"\lvert",
    r"\maltese",
    r"\mapsto",
    r"\mathbb",
    r"\mathbf",
    r"\mathbin",
    r"\mathcal",
    r"\mathchoice",
    r"\mathclose",
    r"\mathfrak",
    r"\mathinner",
    r"\mathit",
    r"\mathop",
    r"\mathopen",
    r"\mathord",
    r"\mathpunct",
    r"\mathrel",
    r"\mathring",
    r"\mathrm",
    r"\mathsf",
    r"\mathtt",
    r"\max",
    r"\measuredangle",
    r"\mho",
    r"\mid",
    r"\middle",
    r"\min",
    r"\mkern",
    r"\models",
    r"\mp",
    r"\mu",
    r"\multimap",
    r"\nLeftarrow",
    r"\nLeftrightarrow",
    r"\nRightarrow",
    r"\nVDash",
    r"\nVdash",
    r"\nabla",
    r"\natural",
    r"\ncong",
    r"\nearrow",
    r"\neg",
    r"\negmedspace",
    r"\negthickspace",
    r"\neq",
    r"\nexists",
    r"\ngeq",
    r"\ngtr",
    r"\ni",
    r"\nleftarrow",
    r"\nleftrightarrow",
    r"\nleq",
    r"\nless",
    r"\nmid",
    r"\nolimits",
    r"\normalsize",
    r"\not",
    r"\notin",
    r"\nparallel",
    r"\nprec",
    r"\npreceq",
    r"\nrightarrow",
    r"\nsim",
    r"\nsubseteq",
    r"\nsucc",
    r"\nsucceq",
    r"\nsupseteq",
    r"\ntriangleleft",
    r"\ntrianglelefteq",
    r"\ntriangleright",
    r"\ntrianglerighteq",
    r"\nu",
    r"\nvDash",
    r"\nvdash",
    r"\nwarrow",
    r"\odot",
    r"\oint",
    r"\omega",
    r"\ominus",
    r"\operatorname",
    r"\oplus",
    r"\oslash",
    r"\otimes",
    r"\overbrace",
    r"\overleftarrow",
    r"\overleftrightarrow",
    r"\overline",
    r"\overrightarrow",
    r"\overset",
    r"\parallel",
    r"\partial",
    r"\perp",
    r"\phantom",
    r"\phi",
    r"\pi",
    r"\pitchfork",
    r"\pm",
    r"\prec",
    r"\precapprox",
    r"\preccurlyeq",
    r"\preceq",
    r"\precnapprox",
    r"\precneqq",
    r"\precnsim",
    r"\precsim",
    r"\prime",
    r"\prod",
    r"\projlim",
    r"\propto",
    r"\psi",
    r"\qquad",
    r"\quad",
    r"\rVert",
    r"\rangle",
    r"\rbrack",
    r"\rceil",
    r"\rfloor",
    r"\rgroup",
    r"\rhd",
    r"\rho",
    r"\right",
    r"\rightarrow",
    r"\rightarrowtail",
    r"\rightharpoondown",
    r"\rightharpoonup",
    r"\rightleftarrows",
    r"\rightleftharpoons",
    r"\rightrightarrows",
    r"\rightthreetimes",
    r"\risingdotseq",
    r"\rmoustache",
    r"\rtimes",
    r"\rule",
    r"\rvert",
    r"\scriptscriptstyle",
    r"\scriptsize",
    r"\scriptstyle",
    r"\searrow",
    r"\sec",
    r"\setminus",
    r"\sharp",
    r"\sigma",
    r"\sim",
    r"\simeq",
    r"\sin",
    r"\sinh",
    r"\small",
    r"\smallsmile",
    r"\smash",
    r"\spadesuit",
    r"\sphericalangle",
    r"\sqcap",
    r"\sqcup",
    r"\sqrt",
    r"\sqsubset",
    r"\sqsubseteq",
    r"\sqsupset",
    r"\sqsupseteq",
    r"\square",
    r"\star",
    r"\subset",
    r"\subseteq",
    r"\subseteqq",
    r"\subsetneq",
    r"\succ",
    r"\succapprox",
    r"\succcurlyeq",
    r"\succeq",
    r"\succnapprox",
    r"\succneqq",
    r"\succnsim",
    r"\succsim",
    r"\sum",
    r"\sup",
    r"\supset",
    r"\supseteq",
    r"\supseteqq",
    r"\supsetneq",
    r"\surd",
    r"\swarrow",
    r"\tan",
    r"\tanh",
    r"\tau",
    r"\text",
    r"\textbf",
    r"\textcolor",
    r"\textit",
    r"\textsf",
    r"\textstyle",
    r"\texttt",
    r"\tfrac",
    r"\therefore",
    r"\theta",
    r"\tilde",
    r"\times",
    r"\tiny",
    r"\top",
    r"\triangle",
    r"\triangledown",
    r"\triangleleft",
    r"\trianglelefteq",
    r"\triangleq",
    r"\triangleright",
    r"\trianglerighteq",
    r"\twoheadleftarrow",
    r"\twoheadrightarrow",
    r"\ulcorner",
    r"\underbrace",
    r"\underleftarrow",
    r"\underleftrightarrow",
    r"\underline",
    r"\underrightarrow",
    r"\underset",
    r"\unlhd",
    r"\unrhd",
    r"\uparrow",
    r"\updownarrow",
    r"\upharpoonleft",
    r"\upharpoonright",
    r"\uplus",
    r"\upsilon",
    r"\upuparrows",
    r"\urcorner",
    r"\varDelta",
    r"\varGamma",
    r"\varLambda",
    r"\varOmega",
    r"\varPhi",
    r"\varPi",
    r"\varPsi",
    r"\varSigma",
    r"\varTheta",
    r"\varUpsilon",
    r"\varXi",
    r"\varepsilon",
    r"\varkappa",
    r"\varphi",
    r"\varpi",
    r"\varrho",
    r"\varsigma",
    r"\vartheta",
    r"\vartriangle",
    r"\vartriangleleft",
    r"\vartriangleright",
    r"\vdash",
    r"\vdots",
    r"\vec",
    r"\vee",
    r"\veebar",
    r"\vphantom",
    r"\wedge",
    r"\widehat",
    r"\widetilde",
    r"\wp",
    r"\wr",
    r"\xcancel",
    r"\xi",
    r"\yen",
    r"\zeta",
    r"\{",
    r"\|",
    r"\}",
    r"\~",
    r"env:aligned",
    r"env:array",
    r"env:cases",
    r"env:gathered",
    r"env:matrix",
    r"env:smallmatrix",
];

/// mathtools: MathJax needs its `mathtools` extension (`\vcentcolon` is not in it, and `\simcolon` only in MathJax 4); pdfLaTeX needs `mathtools`; KaTeX lacks `smallmatrix*`.
const MATHTOOLS: &[&str] = &[
    r"\Colonapprox",
    r"\Coloneq",
    r"\Coloneqq",
    r"\Colonsim",
    r"\Eqcolon",
    r"\Eqqcolon",
    r"\approxcolon",
    r"\colonapprox",
    r"\coloneq",
    r"\coloneqq",
    r"\colonsim",
    r"\dblcolon",
    r"\eqcolon",
    r"\eqqcolon",
    r"\overbracket",
    r"\simcolon",
    r"\underbracket",
    r"\vcentcolon",
    r"env:dcases",
    r"env:dcases*",
    r"env:drcases",
    r"env:matrix*",
    r"env:rcases",
    r"env:rcases*",
    r"env:smallmatrix*",
];

/// KaTeX commands that neither MathJax nor amsmath, amssymb and mathtools define.
const KATEX_ONLY: &[&str] = &[
    r"\Overrightarrow",
    r"\angl",
    r"\approxcoloncolon",
    r"\imageof",
    r"\lBrace",
    r"\llbracket",
    r"\minuso",
    r"\origof",
    r"\overgroup",
    r"\overleftharpoon",
    r"\overlinesegment",
    r"\overrightharpoon",
    r"\rBrace",
    r"\rrbracket",
    r"\simcoloncolon",
    r"\undergroup",
    r"\underlinesegment",
    r"\utilde",
    r"\widecheck",
];

/// LaTeX text symbols MathJax lacks (`\degree` is gensymb's: MathJax's `gensymb` extension and pdfLaTeX's `gensymb` package).
const TEXT_SYMBOLS: &[&str] = &[r"\copyright", r"\degree", r"\pounds"];

/// Missing in MathJax 3 only; `\oiint` and `\oiiint` need a package in pdfLaTeX, `\iddots` is also missing in KaTeX and needs `mathdots`.
const MATHJAX_3: &[&str] = &[
    r"\char",
    r"\footnotesize",
    r"\iddots",
    r"\oiiint",
    r"\oiint",
];

/// Missing in KaTeX 0.16.47.
const NOT_KATEX: &[&str] = &[
    r"\Arrowvert",
    r"\arrowvert",
    r"\bracevert",
    r"\idotsint",
    r"\iiiint",
];

/// Table, box and package commands some of the three lack.
const PACKAGES: &[&str] = &[
    r"\cellcolor",
    r"\centernot",
    r"\mapsfrom",
    r"\mathreflectbox",
    r"\multicolumn",
    r"\ointctrclockwise",
    r"\raisebox",
    r"\reflectbox",
    r"\varointclockwise",
];

/// Written only with `LatexProfile::PdfLaTeX`, where they are exact: KaTeX
/// 0.16.47 and MathJax 3 lack `\ointop`, and KaTeX and MathJax 3 and 4 lack
/// `\displaylimits`. The default profile writes `\mathop{\oint}_a^b` and
/// `\mathop{\iint}_a^b` instead, so neither is on [`allowed`].
const PDFLATEX_ONLY: &[&str] = &[r"\displaylimits", r"\ointop"];

/// Every allowed token and the list it is on.
fn allowed() -> BTreeMap<&'static str, &'static str> {
    let lists: [(&str, &[&str]); 7] = [
        ("PORTABLE", PORTABLE),
        ("MATHTOOLS", MATHTOOLS),
        ("KATEX_ONLY", KATEX_ONLY),
        ("TEXT_SYMBOLS", TEXT_SYMBOLS),
        ("MATHJAX_3", MATHJAX_3),
        ("NOT_KATEX", NOT_KATEX),
        ("PACKAGES", PACKAGES),
    ];
    let mut allowed = BTreeMap::new();
    for (name, list) in lists {
        for &token in list {
            assert!(
                allowed.insert(token, name).is_none(),
                "{token} is on two lists"
            );
        }
    }
    allowed
}

/// The control words, control symbols and environments (`env:name`) of
/// `text`.
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        rest = &rest[at + 1..];
        let end = rest
            .find(|ch: char| !(ch.is_ascii_alphabetic() || ch == '@'))
            .unwrap_or(rest.len());
        if end > 0 {
            let word = &rest[..end];
            if word == "begin"
                && let Some(name) = rest[end..].strip_prefix('{')
                && let Some(close) = name.find('}')
            {
                out.push(format!("env:{}", &name[..close]));
            }
            out.push(format!("\\{word}"));
            rest = &rest[end..];
        } else if let Some(ch) = rest.chars().next() {
            out.push(format!("\\{ch}"));
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('u') => {
                let code: String = chars.by_ref().skip(1).take_while(|&ch| ch != '}').collect();
                out.push(char::from_u32(u32::from_str_radix(&code, 16).unwrap()).unwrap());
            },
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// The fixture's inputs: the token each was chosen for, its format and text.
fn inputs() -> Vec<(String, Format, String)> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/latex-vocabulary/inputs.tsv"
    );
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.splitn(3, '\t');
            let token = fields.next().unwrap().to_owned();
            let format = match fields.next().unwrap() {
                "L" => Format::LaTeX,
                "M" => Format::MathML,
                other => panic!("unknown format {other}"),
            };
            (token, format, unescape(fields.next().unwrap()))
        })
        .collect()
}

/// TeX's delimiters, as the writer spells them after `\left`, `\middle` and
/// `\right`: what TeX (with amssymb) and MathJax take there. KaTeX lacks the
/// three of [`NOT_KATEX`] and takes no corner there.
const DELIMITERS: &[&str] = &[
    "(",
    ")",
    "[",
    "]",
    "/",
    "|",
    ".",
    "<",
    ">",
    r"\{",
    r"\}",
    r"\|",
    r"\backslash",
    r"\langle",
    r"\rangle",
    r"\lceil",
    r"\rceil",
    r"\lfloor",
    r"\rfloor",
    r"\uparrow",
    r"\downarrow",
    r"\updownarrow",
    r"\Uparrow",
    r"\Downarrow",
    r"\Updownarrow",
    r"\vert",
    r"\Vert",
    r"\lvert",
    r"\rvert",
    r"\lVert",
    r"\rVert",
    r"\lgroup",
    r"\rgroup",
    r"\lmoustache",
    r"\rmoustache",
    r"\ulcorner",
    r"\urcorner",
    r"\llcorner",
    r"\lrcorner",
    r"\arrowvert",
    r"\Arrowvert",
    r"\bracevert",
];

/// Check that every `\left`, `\middle` and `\right` in `latex` is followed
/// by one of [`DELIMITERS`].
fn check_fence_delimiters(latex: &str, input: &str) {
    let mut rest = latex;
    while let Some(at) = rest.find('\\') {
        rest = &rest[at + 1..];
        let end = rest
            .find(|ch: char| !ch.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let word = &rest[..end];
        rest = &rest[end.max(1).min(rest.len())..];
        if !matches!(word, "left" | "middle" | "right") {
            continue;
        }
        let delimiter = match rest.strip_prefix('\\') {
            Some(after) => {
                let len = after
                    .find(|ch: char| !ch.is_ascii_alphabetic())
                    .unwrap_or(after.len())
                    .max(1)
                    .min(after.len());
                &rest[..1 + len]
            },
            None => rest
                .get(..rest.chars().next().map_or(0, char::len_utf8))
                .unwrap_or(""),
        };
        assert!(
            DELIMITERS.contains(&delimiter),
            "\\{word} {delimiter:?} in {latex:?} (from {input:?}) is no TeX delimiter"
        );
    }
}

/// The commands whose argument KaTeX takes `\limits` and `\nolimits` after:
/// it rejects them after any other group, such as a brace's
/// (`\overbrace{x}\nolimits`), with "Limit controls must follow a math
/// operator".
const LIMIT_CONTROL_GROUPS: &[&str] = &[r"\mathop", r"\operatorname", r"\operatorname*"];

/// Check that every `\limits` and `\nolimits` in `latex` that follows a
/// group follows the argument of one of [`LIMIT_CONTROL_GROUPS`].
fn check_limit_controls(latex: &str, input: &str) {
    let bytes = latex.as_bytes();
    let escaped = |at: usize| {
        bytes[..at]
            .iter()
            .rev()
            .take_while(|&&b| b == b'\\')
            .count()
            % 2
            == 1
    };
    for (at, _) in latex.match_indices("limits") {
        let start = match at.checked_sub(3) {
            Some(start) if &latex[start..at] == r"\no" => start,
            _ if at >= 1 && &latex[at - 1..at] == "\\" => at - 1,
            _ => continue,
        };
        if latex[at + 6..].starts_with(|ch: char| ch.is_ascii_alphabetic()) {
            continue;
        }
        // Skip earlier limit controls: the last one wins.
        let mut end = start;
        while let Some(before) = latex[..end]
            .strip_suffix(r"\limits")
            .or_else(|| latex[..end].strip_suffix(r"\nolimits"))
        {
            end = before.len();
        }
        if !latex[..end].ends_with('}') || escaped(end - 1) {
            continue;
        }
        let mut depth = 0usize;
        let mut open = None;
        for index in (0..end).rev() {
            match bytes[index] {
                b'}' if !escaped(index) => depth += 1,
                b'{' if !escaped(index) => {
                    depth -= 1;
                    if depth == 0 {
                        open = Some(index);
                        break;
                    }
                },
                _ => {},
            }
        }
        let open = open.unwrap_or_else(|| panic!("unbalanced {latex:?}"));
        let owner = LIMIT_CONTROL_GROUPS
            .iter()
            .find(|command| latex[..open].ends_with(*command));
        assert!(
            owner.is_some(),
            "{} after a group in {latex:?} (from {input:?}): KaTeX takes it only after {}",
            &latex[start..at + 6],
            LIMIT_CONTROL_GROUPS.join(", ")
        );
    }
}

/// Check the tokens of the LaTeX written for `input`, and return them.
fn check(
    allowed: &BTreeMap<&str, &str>,
    input: &str,
    format: Format,
    unknown: &mut Vec<String>,
) -> Vec<String> {
    let Ok(latex) = convert(input, format, Format::LaTeX) else {
        return Vec::new();
    };
    let tokens = tokens(&latex);
    for token in &tokens {
        if !allowed.contains_key(token.as_str()) {
            unknown.push(format!("{token} in {latex:?} (from {input:?})"));
        }
    }
    tokens
}

#[test]
fn every_command_the_writer_emits_is_classified() {
    let allowed = allowed();
    let mut unknown = Vec::new();
    for (token, format, input) in inputs() {
        if let Ok(latex) = convert(&input, format, Format::LaTeX) {
            check_fence_delimiters(&latex, &input);
            check_limit_controls(&latex, &input);
        }
        let written = check(&allowed, &input, format, &mut unknown);
        assert!(
            written.contains(&token),
            "{input:?} no longer writes {token}: choose another input for it"
        );
    }
    for ch in (0x20..0x3_0000).filter_map(char::from_u32) {
        if mathema::unicode::symbols::unicode_to_latex(ch).is_none() {
            continue;
        }
        let escaped = match ch {
            '<' => "&lt;".to_owned(),
            '&' => "&amp;".to_owned(),
            _ => ch.to_string(),
        };
        for element in ["mi", "mo"] {
            let mathml = format!("<math><{element}>{escaped}</{element}></math>");
            check(&allowed, &mathml, Format::MathML, &mut unknown);
        }
    }
    unknown.sort();
    unknown.dedup();
    assert!(
        unknown.is_empty(),
        "commands on no list (check them in MathJax, KaTeX and pdfLaTeX):\n{}",
        unknown.join("\n")
    );
}

/// MathJax 3 and 4 have no `\relax`: the writer never uses it as a
/// separator. Nor does it write text commands they lack.
#[test]
fn the_writer_does_not_write_relax() {
    assert!(!allowed().contains_key(r"\relax"));
    for (source, latex) in [
        (
            r"\begin{matrix}a\\{[}b]\end{matrix}",
            r"\begin{matrix} a \\ \mathord{[}b] \end{matrix}",
        ),
        (
            r"\xymatrix{a\\[b]c}",
            r"\begin{array}{c} a \\[0pt] [b]c \end{array}",
        ),
        (r"a\\\relax*b", r"a\\[0pt] * b"),
        (r"\foo{a}", r"\mathord{\text{$\backslash$foo}\{a\}}"),
        (
            r"\text{a\textasciicircum b\textasciitilde c}",
            r"\text{a\^{}b\~{}c}",
        ),
        (
            r"\textbf{a\textbackslash b}",
            r"\textbf{a$\boldsymbol{\backslash}$b}",
        ),
        (r"x\nsubset y\notni z", r"x\not\subset y\not\ni z"),
        (r"\dag x\ddag", r"\mathord{\dagger}x\mathord{\ddagger}"),
    ] {
        assert_eq!(
            convert(source, Format::LaTeX, Format::LaTeX).unwrap(),
            latex
        );
        assert_eq!(convert(latex, Format::LaTeX, Format::LaTeX).unwrap(), latex);
    }
    let mathml = "<math><menclose notation='actuarial'><mi>&#x301;</mi></menclose></math>";
    assert_eq!(
        convert(mathml, Format::MathML, Format::LaTeX).unwrap(),
        r"\angl{$\char769 $}"
    );
}

/// Only TeX's delimiters follow `\left`, `\middle` and `\right`; other text
/// is an atom of the delimiter's class beside a null one.
#[test]
fn fences_take_only_tex_delimiters() {
    for (mathml, latex) in [
        (
            r#"<math><mfenced open="(" close=","><mi>a</mi></mfenced></math>"#,
            r"\left( a\mathclose{,} \right.",
        ),
        (
            r#"<math><mfenced open="+" close="]"><mi>a</mi></mfenced></math>"#,
            r"\left. \mathopen{+}a \right]",
        ),
        (
            r#"<math><mfenced open="/" close="|"><mi>a</mi></mfenced></math>"#,
            r"\left/ a \right|",
        ),
        (
            r#"<math><mfenced open="&#x27E6;" close="&#x2192;"><mi>a</mi></mfenced></math>"#,
            r"\left. \mathopen{\llbracket}a\mathclose{\rightarrow} \right.",
        ),
        (
            r#"<math><mfenced open="&#x2223;" close="&#x2984;"><mi>a</mi></mfenced></math>"#,
            r"\left. \mathopen{\mid}a\mathclose{\rBrace} \right.",
        ),
        (
            r#"<math><mfenced open="&#x3008;" close="&#x232A;"><mi>a</mi></mfenced></math>"#,
            r"\left\langle a \right\rangle",
        ),
    ] {
        let written = convert(mathml, Format::MathML, Format::LaTeX).unwrap();
        assert_eq!(written, latex);
        assert_eq!(
            convert(&written, Format::LaTeX, Format::LaTeX).unwrap(),
            latex
        );
    }
}

/// Whatever a fence holds, what follows `\left`, `\middle` and `\right` is a
/// TeX delimiter.
#[test]
fn every_fence_character_is_written_as_a_delimiter() {
    let candidates = (0x21..0x3_0000).filter_map(char::from_u32).filter(|&ch| {
        ch.is_ascii_punctuation()
            || (!ch.is_alphanumeric()
                && (mathema::unicode::symbols::unicode_to_latex(ch).is_some()
                    || ('\u{2000}'..='\u{2BFF}').contains(&ch)
                    || ('\u{3000}'..='\u{303F}').contains(&ch)))
    });
    for ch in candidates {
        let mathml = format!(
            "<math><mfenced open=\"&#x{code:X};\" close=\"&#x{code:X};\" separators=\"&#x{code:X};\"><mi>a</mi><mi>b</mi></mfenced></math>",
            code = u32::from(ch)
        );
        if let Ok(latex) = convert(&mathml, Format::MathML, Format::LaTeX) {
            check_fence_delimiters(&latex, &mathml);
        }
    }
}

/// `\limits` and `\nolimits` follow an operator KaTeX knows, also on a
/// horizontal brace, whatever format it is written from.
#[test]
fn limit_controls_follow_an_operator() {
    for (format, source) in [
        (Format::LaTeX, r"a\overbrace{x}\nolimits_o b"),
        (Format::LaTeX, r"\underbracket{x}\nolimits^o_a"),
        (Format::LaTeX, r"K\bf\overbracket*\nolimits_o\rm."),
        (Format::LaTeX, r"{}_c\underbrace{x}\nolimits_o"),
        (
            Format::LaTeX,
            r"\mathop{\overbrace{x}}\limits_o\operatorname*{f}\nolimits_a\sum\limits_a",
        ),
        (
            Format::MathML,
            "<math><msub><munder><mi>x</mi><mo>\u{23DF}</mo></munder><mi>n</mi></msub></math>",
        ),
        (
            Format::MathML,
            "<math><msub><mrow><mover><mi>x</mi><mo>\u{23DE}</mo></mover></mrow><mi>n</mi></msub></math>",
        ),
        (Format::UnicodeMath, "a〖⏟x〗_o b"),
    ] {
        let latex = convert(source, format, Format::LaTeX).unwrap();
        assert!(latex.contains("limits"), "{latex:?}");
        check_limit_controls(&latex, source);
    }
    for bad in [
        r"\overbrace{x}\nolimits_o",
        r"{\sum}\limits_a",
        r"\mathop{x}\nolimits{\underbrace{x}}\limits\nolimits_o",
    ] {
        let caught = std::panic::catch_unwind(|| check_limit_controls(bad, bad));
        assert!(caught.is_err(), "{bad:?} passes");
    }
}

/// [`PDFLATEX_ONLY`] is written with `LatexProfile::PdfLaTeX` only, for
/// MathML's movable contour and double integrals; the default profile writes
/// neither (it is checked against [`allowed`] above).
#[test]
fn pdflatex_only_commands_follow_the_profile() {
    let config = mathema::Config::default().with_latex_profile(mathema::LatexProfile::PdfLaTeX);
    let mut seen = std::collections::BTreeSet::new();
    for (_, format, input) in inputs() {
        if let Ok(latex) = convert(&input, format, Format::LaTeX) {
            for token in tokens(&latex) {
                assert!(
                    !PDFLATEX_ONLY.contains(&token.as_str()),
                    "{token} in {latex:?}"
                );
            }
        }
        if let Ok(latex) = mathema::convert_with(&input, format, Format::LaTeX, &config) {
            seen.extend(
                tokens(&latex)
                    .into_iter()
                    .filter(|t| PDFLATEX_ONLY.contains(&t.as_str())),
            );
        }
    }
    for token in PDFLATEX_ONLY {
        assert!(
            seen.contains(*token),
            "no input writes {token} with the pdfLaTeX profile"
        );
    }
}
