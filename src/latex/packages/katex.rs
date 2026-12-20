//! KaTeX built-in convenience macros.
//!
//! See [`super`] (`packages/mod.rs`) for the per-package file contract.
//!
//! KaTeX predefines a few shorthands that belong to no LaTeX package: the
//! blackboard-bold number sets (`\R`, `\N`, `\Z` and their HTML-entity style
//! spellings) and the section/paragraph signs `\S` and `\P`, which KaTeX
//! accepts in math as well as text mode. They expand to the same input the
//! author would otherwise write, so every writer and the renderer see the
//! usual `\mathbb` letter.

use super::SymbolClass;

/// Builtin macros contributed by this package: `(name, param_count, body)`.
pub const MACROS: &[(&str, u8, &str)] = &[
    ("N", 0, r"\mathbb{N}"),
    ("R", 0, r"\mathbb{R}"),
    ("Z", 0, r"\mathbb{Z}"),
    ("natnums", 0, r"\mathbb{N}"),
    ("Reals", 0, r"\mathbb{R}"),
    ("reals", 0, r"\mathbb{R}"),
    ("Complex", 0, r"\mathbb{C}"),
    ("cnums", 0, r"\mathbb{C}"),
    ("S", 0, "\u{00A7}"), // § SECTION SIGN
    ("P", 0, "\u{00B6}"), // ¶ PILCROW SIGN
    ("sect", 0, "\u{00A7}"),
    ("Bbb", 1, r"\mathbb{#1}"),
    ("frak", 1, r"\mathfrak{#1}"),
    ("bold", 1, r"\mathbf{#1}"),
    ("AA", 0, "\u{00C5}"),
    ("aa", 0, "\u{00E5}"),
    ("space", 0, r"\ "),
    ("nobreakspace", 0, "~"),
    ("lparen", 0, "("),
    ("rparen", 0, ")"),
    ("lq", 0, "`"),
    ("rq", 0, "'"),
    ("ordinarycolon", 0, ":"),
    ("operatornamewithlimits", 0, r"\operatorname*"),
    ("DOTSB", 0, ""),
    ("DOTSI", 0, ""),
    ("DOTSX", 0, ""),
    ("bull", 0, r"\bullet"),
    ("infin", 0, r"\infty"),
    ("plusmn", 0, r"\pm"),
    ("sdot", 0, r"\cdot"),
    ("sube", 0, r"\subseteq"),
    ("supe", 0, r"\supseteq"),
    ("clubs", 0, r"\clubsuit"),
    ("diamonds", 0, r"\diamondsuit"),
    ("hearts", 0, r"\heartsuit"),
    ("spades", 0, r"\spadesuit"),
];

/// Symbol entries for the parser fallback: `(command_name, unicode_str, class)`.
pub const SYMBOLS: &[(&str, &str, SymbolClass)] = &[
    // amssymb's, whose glyphs have no other command here.
    ("backsimeq", "\u{22CD}", SymbolClass::Relation),
    ("Doteq", "\u{2251}", SymbolClass::Relation),
    ("backepsilon", "\u{220D}", SymbolClass::Relation),
    ("varvdots", "\u{22EE}", SymbolClass::Ordinary),
];

/// The color of a named shade of KaTeX (`\blueA{x}`), as `#rrggbb`.
pub fn shade(name: &str) -> Option<&'static str> {
    Some(match name {
        "blueA" => "#ccfaff",
        "blueB" => "#80f6ff",
        "blueC" => "#63d9ea",
        "blueD" => "#11accd",
        "blueE" => "#0c7f99",
        "tealA" => "#94fff5",
        "tealB" => "#26edd5",
        "tealC" => "#01d1c1",
        "tealD" => "#01a995",
        "tealE" => "#208170",
        "greenA" => "#b6ffb0",
        "greenB" => "#8af281",
        "greenC" => "#74cf70",
        "greenD" => "#1fab54",
        "greenE" => "#0d923f",
        "goldA" => "#ffd0a9",
        "goldB" => "#ffbb71",
        "goldC" => "#ff9c39",
        "goldD" => "#e07d10",
        "goldE" => "#a75a05",
        "redA" => "#fca9a9",
        "redB" => "#ff8482",
        "redC" => "#f9685d",
        "redD" => "#e84d39",
        "redE" => "#bc2612",
        "maroonA" => "#ffbde0",
        "maroonB" => "#ff92c6",
        "maroonC" => "#ed5fa6",
        "maroonD" => "#ca337c",
        "maroonE" => "#9e034e",
        "purpleA" => "#ddd7ff",
        "purpleB" => "#c6b9fc",
        "purpleC" => "#aa87ff",
        "purpleD" => "#7854ab",
        "purpleE" => "#543b78",
        "mintA" => "#f5f9e8",
        "mintB" => "#edf2df",
        "mintC" => "#e0e5cc",
        "grayA" => "#f6f7f7",
        "grayB" => "#f0f1f2",
        "grayC" => "#e3e5e6",
        "grayD" => "#d6d8da",
        "grayE" => "#babec2",
        "grayF" => "#888d93",
        "grayG" => "#626569",
        "grayH" => "#3b3e40",
        "grayI" => "#21242c",
        "kaBlue" => "#314453",
        "kaGreen" => "#71b307",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use crate::convert;

    fn mathml(latex: &str) -> String {
        convert::from_latex(latex)
            .expect("parse should succeed")
            .to_mathml()
            .expect("mathml should succeed")
    }

    #[test]
    fn number_sets_are_blackboard_letters() {
        for (alias, canonical) in [
            (r"\R", r"\mathbb{R}"),
            (r"\Reals", r"\mathbb{R}"),
            (r"\reals", r"\mathbb{R}"),
            (r"\N", r"\mathbb{N}"),
            (r"\natnums", r"\mathbb{N}"),
            (r"\Z", r"\mathbb{Z}"),
            (r"\Complex", r"\mathbb{C}"),
            (r"\cnums", r"\mathbb{C}"),
        ] {
            assert_eq!(mathml(alias), mathml(canonical), "{alias}");
        }
    }

    #[test]
    fn section_and_paragraph_signs() {
        assert!(mathml(r"\S 3").contains('\u{00A7}'));
        assert!(mathml(r"\P").contains('\u{00B6}'));
    }

    #[test]
    fn user_definitions_override_the_shorthands() {
        assert_eq!(mathml(r"\renewcommand{\R}{x}\R"), mathml("x"));
    }
}
