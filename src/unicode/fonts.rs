use crate::ast::TextStyle;

/// Map a plain ASCII letter to its styled Unicode equivalent.
///
/// This covers the Mathematical Alphanumeric Symbols block (U+1D400–U+1D7FF)
/// and related ranges.
#[inline]
pub fn styled_char(ch: char, style: TextStyle) -> Option<char> {
    let offset = match style {
        TextStyle::Normal => return Some(ch),
        TextStyle::Italic => italic_offset(ch)?,
        TextStyle::Bold => bold_offset(ch)?,
        TextStyle::BoldItalic => bold_italic_offset(ch)?,
        TextStyle::Script => script_offset(ch)?,
        TextStyle::BoldScript => bold_script_offset(ch)?,
        TextStyle::Fraktur => fraktur_offset(ch)?,
        TextStyle::BoldFraktur => bold_fraktur_offset(ch)?,
        TextStyle::DoubleStruck => double_struck_offset(ch)?,
        TextStyle::SansSerif => sans_offset(ch)?,
        TextStyle::SansSerifBold => sans_bold_offset(ch)?,
        TextStyle::SansSerifItalic => sans_italic_offset(ch)?,
        TextStyle::SansSerifBoldItalic => sans_bold_italic_offset(ch)?,
        TextStyle::Monospace => monospace_offset(ch)?,
    };
    char::from_u32(offset)
}

/// Attempt to detect the style of a Unicode mathematical alphanumeric character
/// and return (base_char, style).
///
/// This is the inverse of [`styled_char`] and recognizes all 13 styled forms,
/// including the BMP "hole" codepoints (e.g. script `ℬ` U+212C, fraktur `ℭ`
/// U+212D) that the Mathematical Alphanumeric Symbols block leaves to legacy
/// Letterlike Symbols. Without these, styles such as BoldItalic, Script,
/// Fraktur and the SansSerif family would be silently lost on round-trips.
#[inline]
pub fn unstyled_char(ch: char) -> Option<(char, TextStyle)> {
    let cp = ch as u32;

    // BMP "hole" codepoints: letters whose Mathematical Alphanumeric SMP slot is
    // reserved because a legacy Letterlike Symbols codepoint is used instead.
    // These must be checked before the contiguous SMP ranges below.
    match cp {
        0x210E => return Some(('h', TextStyle::Italic)),
        // Script uppercase
        0x212C => return Some(('B', TextStyle::Script)),
        0x2130 => return Some(('E', TextStyle::Script)),
        0x2131 => return Some(('F', TextStyle::Script)),
        0x210B => return Some(('H', TextStyle::Script)),
        0x2110 => return Some(('I', TextStyle::Script)),
        0x2112 => return Some(('L', TextStyle::Script)),
        0x2133 => return Some(('M', TextStyle::Script)),
        0x211B => return Some(('R', TextStyle::Script)),
        // Script lowercase
        0x212F => return Some(('e', TextStyle::Script)),
        0x210A => return Some(('g', TextStyle::Script)),
        0x2134 => return Some(('o', TextStyle::Script)),
        // Fraktur
        0x212D => return Some(('C', TextStyle::Fraktur)),
        0x210C => return Some(('H', TextStyle::Fraktur)),
        0x2111 => return Some(('I', TextStyle::Fraktur)),
        0x211C => return Some(('R', TextStyle::Fraktur)),
        0x2128 => return Some(('Z', TextStyle::Fraktur)),
        // Double-struck
        0x2102 => return Some(('C', TextStyle::DoubleStruck)),
        0x210D => return Some(('H', TextStyle::DoubleStruck)),
        0x2115 => return Some(('N', TextStyle::DoubleStruck)),
        0x2119 => return Some(('P', TextStyle::DoubleStruck)),
        0x211A => return Some(('Q', TextStyle::DoubleStruck)),
        0x211D => return Some(('R', TextStyle::DoubleStruck)),
        0x2124 => return Some(('Z', TextStyle::DoubleStruck)),
        // Mathematical partial/nabla variants are outside the contiguous
        // Greek ranges, but TeX has stable command spellings for them.
        0x1D6DB => return Some(('\u{2202}', TextStyle::Bold)),
        0x1D715 => return Some(('\u{2202}', TextStyle::Italic)),
        0x1D74F => return Some(('\u{2202}', TextStyle::BoldItalic)),
        0x1D6C1 => return Some(('\u{2207}', TextStyle::Bold)),
        0x1D73F => return Some(('\u{2207}', TextStyle::BoldItalic)),
        _ => {},
    }

    // Every remaining inverse mapping is in the Mathematical Alphanumeric
    // Symbols block.  The legacy Letterlike Symbols and partial/nabla cases
    // above are the only mappings outside this range.  Rejecting the common
    // ordinary-text path here avoids the sparse Greek reverse search for every
    // ASCII or BMP character.
    if !(0x1D400..=0x1D7FF).contains(&cp) {
        return None;
    }

    // Greek mathematical-alphanumeric glyphs are interleaved with reserved
    // code points, so they cannot be represented by the contiguous ranges
    // below. Use the forward table as the source of truth for these sparse
    // mappings.
    if let Some(found) = unstyled_greek(ch) {
        return Some(found);
    }

    // Contiguous SMP ranges: (start, end_inclusive, ascii_base, style).
    const RANGES: &[(u32, u32, u8, TextStyle)] = &[
        // Letters
        (0x1D400, 0x1D419, b'A', TextStyle::Bold),
        (0x1D41A, 0x1D433, b'a', TextStyle::Bold),
        (0x1D434, 0x1D44D, b'A', TextStyle::Italic),
        (0x1D44E, 0x1D467, b'a', TextStyle::Italic),
        (0x1D468, 0x1D481, b'A', TextStyle::BoldItalic),
        (0x1D482, 0x1D49B, b'a', TextStyle::BoldItalic),
        (0x1D49C, 0x1D4B5, b'A', TextStyle::Script),
        (0x1D4B6, 0x1D4CF, b'a', TextStyle::Script),
        (0x1D4D0, 0x1D4E9, b'A', TextStyle::BoldScript),
        (0x1D4EA, 0x1D503, b'a', TextStyle::BoldScript),
        (0x1D504, 0x1D51D, b'A', TextStyle::Fraktur),
        (0x1D51E, 0x1D537, b'a', TextStyle::Fraktur),
        (0x1D538, 0x1D551, b'A', TextStyle::DoubleStruck),
        (0x1D552, 0x1D56B, b'a', TextStyle::DoubleStruck),
        (0x1D56C, 0x1D585, b'A', TextStyle::BoldFraktur),
        (0x1D586, 0x1D59F, b'a', TextStyle::BoldFraktur),
        (0x1D5A0, 0x1D5B9, b'A', TextStyle::SansSerif),
        (0x1D5BA, 0x1D5D3, b'a', TextStyle::SansSerif),
        (0x1D5D4, 0x1D5ED, b'A', TextStyle::SansSerifBold),
        (0x1D5EE, 0x1D607, b'a', TextStyle::SansSerifBold),
        (0x1D608, 0x1D621, b'A', TextStyle::SansSerifItalic),
        (0x1D622, 0x1D63B, b'a', TextStyle::SansSerifItalic),
        (0x1D63C, 0x1D655, b'A', TextStyle::SansSerifBoldItalic),
        (0x1D656, 0x1D66F, b'a', TextStyle::SansSerifBoldItalic),
        (0x1D670, 0x1D689, b'A', TextStyle::Monospace),
        (0x1D68A, 0x1D6A3, b'a', TextStyle::Monospace),
        // Digits
        (0x1D7CE, 0x1D7D7, b'0', TextStyle::Bold),
        (0x1D7D8, 0x1D7E1, b'0', TextStyle::DoubleStruck),
        (0x1D7E2, 0x1D7EB, b'0', TextStyle::SansSerif),
        (0x1D7EC, 0x1D7F5, b'0', TextStyle::SansSerifBold),
        (0x1D7F6, 0x1D7FF, b'0', TextStyle::Monospace),
    ];

    for &(start, end, base, style) in RANGES {
        if (start..=end).contains(&cp) {
            return Some((char::from_u32(cp - start + base as u32)?, style));
        }
    }

    None
}

/// A Greek capital, which TeX sets upright where MathML and OMML make a lone
/// letter italic. The AST holds an upright one as itself and an italic one as
/// its mathematical alphanumeric symbol.
pub(crate) fn is_greek_capital(ch: char) -> bool {
    matches!(ch, '\u{0391}'..='\u{03A1}' | '\u{03A3}'..='\u{03A9}')
}

/// [`is_greek_capital`] of a lone letter.
pub(crate) fn is_lone_greek_capital(text: &str) -> bool {
    matches!(text.as_bytes(), [0xCE, _]) && text.chars().all(is_greek_capital)
}

/// `text` with its Greek capitals in math italic.
pub(crate) fn italic_greek_capitals(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains(is_greek_capital) {
        return text.into();
    }
    text.chars()
        .map(|ch| match ch {
            ch if is_greek_capital(ch) => styled_char(ch, TextStyle::Italic).unwrap_or(ch),
            ch => ch,
        })
        .collect::<String>()
        .into()
}

/// The Greek capital whose math italic `ch` is.
pub(crate) fn upright_greek_capital(ch: char) -> Option<char> {
    let offset = u32::from(ch).checked_sub(0x1D6E2)?;
    char::from_u32(0x0391 + offset).filter(|&capital| offset < 25 && is_greek_capital(capital))
}

/// The Greek letter and style of a bold, italic or bold-italic Greek math
/// alphanumeric. Each style's block holds 58 code points in one order
/// (`Α…Ρ ϴ Σ…Ω ∇ α…ω ∂ ϵ ϑ ϰ ϕ ϱ ϖ`); the forward table confirms the slot.
fn unstyled_greek(ch: char) -> Option<(char, TextStyle)> {
    const START: u32 = 0x1D6A8;
    const BLOCK: u32 = 58;
    let offset = (ch as u32).checked_sub(START)?;
    let style = match offset / BLOCK {
        0 => TextStyle::Bold,
        1 => TextStyle::Italic,
        2 => TextStyle::BoldItalic,
        _ => return None,
    };
    let base = match offset % BLOCK {
        slot @ 0..=16 => 0x0391 + slot,
        // `ϴ` has no reverse mapping (TeX has no command for it).
        17 => return None,
        slot @ 18..=24 => 0x03A3 + slot - 18,
        25 => 0x2207,
        slot @ 26..=50 => 0x03B1 + slot - 26,
        51 => 0x2202,
        52 => 0x03F5,
        53 => 0x03D1,
        54 => 0x03F0,
        55 => 0x03D5,
        56 => 0x03F1,
        _ => 0x03D6,
    };
    let base = char::from_u32(base)?;
    (styled_char(base, style) == Some(ch)).then_some((base, style))
}

// --- Offset helpers ---
// Each returns a u32 codepoint for the styled character, or None if not mappable.

#[inline]
fn bold_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D400 + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D41A + (ch as u32 - b'a' as u32)),
        '0'..='9' => Some(0x1D7CE + (ch as u32 - b'0' as u32)),
        // Bold uppercase Greek: Α(U+0391)..Ρ(U+03A1) → U+1D6A8..
        '\u{0391}'..='\u{03A1}' => Some(0x1D6A8 + (ch as u32 - 0x0391)),
        // Bold uppercase Greek: Σ(U+03A3)..Ω(U+03A9) → U+1D6BA..
        // (U+03A2 is unassigned in Unicode, so we skip it)
        '\u{03A3}'..='\u{03A9}' => Some(0x1D6BA + (ch as u32 - 0x03A3)),
        // Bold lowercase Greek: α(U+03B1)..ρ(U+03C1) → U+1D6C2..
        '\u{03B1}'..='\u{03C1}' => Some(0x1D6C2 + (ch as u32 - 0x03B1)),
        // Bold lowercase Greek: ς(U+03C2, final sigma) → U+1D6D3
        '\u{03C2}' => Some(0x1D6D3),
        // Bold lowercase Greek: σ(U+03C3)..ω(U+03C9) → U+1D6D4..
        '\u{03C3}'..='\u{03C9}' => Some(0x1D6D4 + (ch as u32 - 0x03C3)),
        // Bold special math symbols
        '\u{2202}' => Some(0x1D6DB), // ∂ → bold partial
        '\u{2207}' => Some(0x1D6C1), // ∇ → bold nabla
        '\u{03F5}' => Some(0x1D6DC), // ϵ → bold epsilon symbol
        '\u{03D1}' => Some(0x1D6DD), // ϑ → bold theta symbol
        '\u{03F0}' => Some(0x1D6DE), // ϰ → bold kappa symbol
        '\u{03D5}' => Some(0x1D6DF), // ϕ → bold phi symbol
        '\u{03F1}' => Some(0x1D6E0), // ϱ → bold rho symbol
        '\u{03D6}' => Some(0x1D6E1), // ϖ → bold pi symbol
        _ => None,
    }
}

#[inline]
fn italic_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D434 + (ch as u32 - b'A' as u32)),
        'h' => Some(0x210E),
        'a'..='z' => Some(0x1D44E + (ch as u32 - b'a' as u32)),
        // Greek uppercase Α-Ρ → U+1D6E2-U+1D6F2, Σ-Ω → U+1D6F4-U+1D6FA
        '\u{0391}'..='\u{03A1}' => Some(0x1D6E2 + (ch as u32 - 0x0391)),
        '\u{03A3}'..='\u{03A9}' => Some(0x1D6F4 + (ch as u32 - 0x03A3)),
        // Greek lowercase α-ρ → U+1D6FC-U+1D70C
        '\u{03B1}'..='\u{03C1}' => Some(0x1D6FC + (ch as u32 - 0x03B1)),
        // Greek ς (final sigma) → U+1D70D
        '\u{03C2}' => Some(0x1D70D),
        // Greek σ-ω → U+1D70E-U+1D714
        '\u{03C3}'..='\u{03C9}' => Some(0x1D70E + (ch as u32 - 0x03C3)),
        // Greek variants: ϵ ϑ ϰ ϕ ϱ ϖ
        '\u{03F5}' => Some(0x1D716),
        '\u{03D1}' => Some(0x1D717),
        '\u{03F0}' => Some(0x1D718),
        '\u{03D5}' => Some(0x1D719),
        '\u{03F1}' => Some(0x1D71A),
        '\u{03D6}' => Some(0x1D71B),
        _ => None,
    }
}

#[inline]
fn bold_italic_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D468 + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D482 + (ch as u32 - b'a' as u32)),
        // Bold italic uppercase Greek: Α(U+0391)..Ρ(U+03A1) → U+1D71C..
        '\u{0391}'..='\u{03A1}' => Some(0x1D71C + (ch as u32 - 0x0391)),
        // Bold italic uppercase Greek: Σ(U+03A3)..Ω(U+03A9) → U+1D72E..
        '\u{03A3}'..='\u{03A9}' => Some(0x1D72E + (ch as u32 - 0x03A3)),
        // Bold italic lowercase Greek: α(U+03B1)..ρ(U+03C1) → U+1D736..
        '\u{03B1}'..='\u{03C1}' => Some(0x1D736 + (ch as u32 - 0x03B1)),
        // Bold italic lowercase Greek: ς(U+03C2, final sigma) → U+1D747
        '\u{03C2}' => Some(0x1D747),
        // Bold italic lowercase Greek: σ(U+03C3)..ω(U+03C9) → U+1D748..
        '\u{03C3}'..='\u{03C9}' => Some(0x1D748 + (ch as u32 - 0x03C3)),
        _ => None,
    }
}

#[inline]
fn script_offset(ch: char) -> Option<u32> {
    match ch {
        // Several script uppercase letters have dedicated codepoints
        'B' => Some(0x212C),
        'E' => Some(0x2130),
        'F' => Some(0x2131),
        'H' => Some(0x210B),
        'I' => Some(0x2110),
        'L' => Some(0x2112),
        'M' => Some(0x2133),
        'R' => Some(0x211B),
        'A'..='Z' => Some(0x1D49C + (ch as u32 - b'A' as u32)),
        // Lowercase letters with dedicated codepoints (SMP slots are unassigned)
        'e' => Some(0x212F),
        'g' => Some(0x210A),
        'o' => Some(0x2134),
        'a'..='z' => Some(0x1D4B6 + (ch as u32 - b'a' as u32)),
        _ => None,
    }
}

#[inline]
fn bold_script_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D4D0 + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D4EA + (ch as u32 - b'a' as u32)),
        _ => None,
    }
}

#[inline]
fn fraktur_offset(ch: char) -> Option<u32> {
    match ch {
        'C' => Some(0x212D),
        'H' => Some(0x210C),
        'I' => Some(0x2111),
        'R' => Some(0x211C),
        'Z' => Some(0x2128),
        'A'..='Z' => Some(0x1D504 + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D51E + (ch as u32 - b'a' as u32)),
        _ => None,
    }
}

#[inline]
fn bold_fraktur_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D56C + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D586 + (ch as u32 - b'a' as u32)),
        _ => None,
    }
}

#[inline]
fn double_struck_offset(ch: char) -> Option<u32> {
    match ch {
        'C' => Some(0x2102),
        'H' => Some(0x210D),
        'N' => Some(0x2115),
        'P' => Some(0x2119),
        'Q' => Some(0x211A),
        'R' => Some(0x211D),
        'Z' => Some(0x2124),
        'A'..='Z' => Some(0x1D538 + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D552 + (ch as u32 - b'a' as u32)),
        '0'..='9' => Some(0x1D7D8 + (ch as u32 - b'0' as u32)),
        _ => None,
    }
}

#[inline]
fn sans_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D5A0 + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D5BA + (ch as u32 - b'a' as u32)),
        '0'..='9' => Some(0x1D7E2 + (ch as u32 - b'0' as u32)),
        _ => None,
    }
}

#[inline]
fn sans_bold_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D5D4 + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D5EE + (ch as u32 - b'a' as u32)),
        '0'..='9' => Some(0x1D7EC + (ch as u32 - b'0' as u32)),
        _ => None,
    }
}

#[inline]
fn sans_italic_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D608 + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D622 + (ch as u32 - b'a' as u32)),
        _ => None,
    }
}

#[inline]
fn sans_bold_italic_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D63C + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D656 + (ch as u32 - b'a' as u32)),
        _ => None,
    }
}

#[inline]
fn monospace_offset(ch: char) -> Option<u32> {
    match ch {
        'A'..='Z' => Some(0x1D670 + (ch as u32 - b'A' as u32)),
        'a'..='z' => Some(0x1D68A + (ch as u32 - b'a' as u32)),
        '0'..='9' => Some(0x1D7F6 + (ch as u32 - b'0' as u32)),
        _ => None,
    }
}

/// Map a LaTeX font command to a TextStyle.
#[inline]
pub fn latex_font_to_style(command: &str) -> Option<TextStyle> {
    match command {
        "mathrm" | "textrm" | "text" | "mathup" => Some(TextStyle::Normal),
        "mathbf" | "textbf" | "mathbfup" => Some(TextStyle::Bold),
        "mathit" | "textit" | "mathnormal" => Some(TextStyle::Italic),
        // amsbsy/bm: `\boldsymbol`, `\bm` and `\pmb` bold the symbol while
        // preserving the math-italic shape of letters/Greek → bold-italic
        // (distinct from `\mathbf`, which is bold-upright).
        "mathbfit" | "boldsymbol" | "bm" | "pmb" => Some(TextStyle::BoldItalic),
        "mathtt" | "texttt" => Some(TextStyle::Monospace),
        "mathsf" | "textsf" | "mathsfup" => Some(TextStyle::SansSerif),
        "mathbfsfup" => Some(TextStyle::SansSerifBold),
        "mathbfsfit" => Some(TextStyle::SansSerifBoldItalic),
        "mathsfit" => Some(TextStyle::SansSerifItalic),
        "mathbb" => Some(TextStyle::DoubleStruck),
        "mathcal" | "mathscr" => Some(TextStyle::Script),
        "mathbfcal" | "mathbfscr" => Some(TextStyle::BoldScript),
        "mathfrak" => Some(TextStyle::Fraktur),
        "mathbffrak" => Some(TextStyle::BoldFraktur),
        _ => None,
    }
}

/// Map a TextStyle to its preferred LaTeX font command.
#[inline]
pub fn style_to_latex_font(style: TextStyle) -> &'static str {
    match style {
        TextStyle::Normal => "mathrm",
        TextStyle::Bold => "mathbf",
        TextStyle::Italic => "mathit",
        TextStyle::BoldItalic => "boldsymbol",
        TextStyle::Monospace => "mathtt",
        TextStyle::SansSerif => "mathsf",
        TextStyle::SansSerifBold => "mathsf",
        TextStyle::SansSerifItalic => "mathsf",
        TextStyle::SansSerifBoldItalic => "mathsf",
        TextStyle::DoubleStruck => "mathbb",
        TextStyle::Script => "mathcal",
        TextStyle::BoldScript => "mathcal",
        TextStyle::Fraktur => "mathfrak",
        TextStyle::BoldFraktur => "mathfrak",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unicode's Greek capitals and their math italics, from the names in
    /// UnicodeData.txt (`MATHEMATICAL ITALIC CAPITAL ALPHA`, …).
    const GREEK_CAPITALS: &str = "Α𝛢 Β𝛣 Γ𝛤 Δ𝛥 Ε𝛦 Ζ𝛧 Η𝛨 Θ𝛩 Ι𝛪 Κ𝛫 Λ𝛬 Μ𝛭 Ν𝛮 Ξ𝛯 Ο𝛰 Π𝛱 Ρ𝛲 \
                                  Σ𝛴 Τ𝛵 Υ𝛶 Φ𝛷 Χ𝛸 Ψ𝛹 Ω𝛺";

    #[test]
    fn greek_capitals_map_to_their_italics_and_back() {
        let pairs: Vec<(char, char)> = GREEK_CAPITALS
            .split_whitespace()
            .map(|pair| {
                let mut chars = pair.chars();
                (chars.next().unwrap(), chars.next().unwrap())
            })
            .collect();
        assert_eq!(pairs.len(), 24);
        let mut all = String::new();
        let mut italics = String::new();
        for &(capital, italic) in &pairs {
            assert!(is_greek_capital(capital), "{capital}");
            assert!(is_lone_greek_capital(capital.encode_utf8(&mut [0; 4])));
            assert_eq!(
                styled_char(capital, TextStyle::Italic),
                Some(italic),
                "{capital}"
            );
            assert_eq!(upright_greek_capital(italic), Some(capital), "{italic}");
            assert!(!is_greek_capital(italic));
            all.push(capital);
            italics.push(italic);
        }
        assert_eq!(italic_greek_capitals(&all), italics);
        assert_eq!(italic_greek_capitals("xΔy"), "x𝛥y");
        assert!(!is_lone_greek_capital(&all));
        // The gap at U+03A2, capital theta symbol U+03F4, a lowercase letter,
        // and around the italics: U+1D6F3 is the italic of U+03F4, U+1D6FB the
        // italic nabla, U+1D6E1 a bold symbol.
        for other in ['\u{03A2}', '\u{03F4}', '\u{0390}', '\u{03AA}', 'α', 'A'] {
            assert!(!is_greek_capital(other), "{other:?}");
        }
        for other in ['\u{1D6F3}', '\u{1D6FB}', '\u{1D6E1}', '\u{1D6FC}'] {
            assert_eq!(upright_greek_capital(other), None, "{other:?}");
        }
        assert_eq!(italic_greek_capitals("ϴα"), "ϴα");
    }

    /// The Greek reverse lookup agrees with a search of the forward table.
    #[test]
    fn greek_reverse_matches_forward_search() {
        let bases: Vec<char> = ('\u{0391}'..='\u{03A9}')
            .chain('\u{03B1}'..='\u{03C9}')
            .chain([
                '\u{03F5}', '\u{03D1}', '\u{03F0}', '\u{03D5}', '\u{03F1}', '\u{03D6}', '\u{2202}',
                '\u{2207}',
            ])
            .collect();
        for cp in 0x1D400..=0x1D7FF {
            let Some(ch) = char::from_u32(cp) else {
                continue;
            };
            let searched = [TextStyle::Bold, TextStyle::Italic, TextStyle::BoldItalic]
                .into_iter()
                .find_map(|style| {
                    bases
                        .iter()
                        .find(|&&base| styled_char(base, style) == Some(ch))
                        .map(|&base| (base, style))
                });
            assert_eq!(unstyled_greek(ch), searched, "U+{cp:X}");
        }
    }

    #[test]
    fn bold_mapping() {
        assert_eq!(styled_char('A', TextStyle::Bold), Some('\u{1D400}'));
        assert_eq!(styled_char('z', TextStyle::Bold), Some('\u{1D433}'));
        assert_eq!(styled_char('0', TextStyle::Bold), Some('\u{1D7CE}'));
    }

    #[test]
    fn italic_mapping() {
        assert_eq!(styled_char('A', TextStyle::Italic), Some('\u{1D434}'));
        assert_eq!(styled_char('h', TextStyle::Italic), Some('\u{210E}'));
    }

    #[test]
    fn double_struck_special() {
        assert_eq!(styled_char('R', TextStyle::DoubleStruck), Some('\u{211D}'));
        assert_eq!(styled_char('Z', TextStyle::DoubleStruck), Some('\u{2124}'));
    }

    #[test]
    fn round_trip_bold() {
        for ch in 'A'..='Z' {
            let styled = styled_char(ch, TextStyle::Bold).unwrap();
            let (base, style) = unstyled_char(styled).unwrap();
            assert_eq!(base, ch);
            assert_eq!(style, TextStyle::Bold);
        }
    }

    #[test]
    fn round_trip_all_styles_letters() {
        // Every styled letter must reverse back to its base char and style for
        // all 13 styles (the original `unstyled_char` only reversed 4).
        let styles = [
            TextStyle::Bold,
            TextStyle::Italic,
            TextStyle::BoldItalic,
            TextStyle::Script,
            TextStyle::BoldScript,
            TextStyle::Fraktur,
            TextStyle::BoldFraktur,
            TextStyle::DoubleStruck,
            TextStyle::SansSerif,
            TextStyle::SansSerifBold,
            TextStyle::SansSerifItalic,
            TextStyle::SansSerifBoldItalic,
            TextStyle::Monospace,
        ];
        for style in styles {
            for ch in ('A'..='Z').chain('a'..='z') {
                let styled = styled_char(ch, style)
                    .unwrap_or_else(|| panic!("no styled form for {ch} {style:?}"));
                let (base, got) = unstyled_char(styled)
                    .unwrap_or_else(|| panic!("could not unstyle {styled:?} ({ch} {style:?})"));
                assert_eq!(base, ch, "base mismatch for {ch} {style:?}");
                assert_eq!(got, style, "style mismatch for {ch} {style:?}");
            }
        }
    }

    #[test]
    fn round_trip_styled_digits() {
        for style in [
            TextStyle::Bold,
            TextStyle::DoubleStruck,
            TextStyle::SansSerif,
            TextStyle::SansSerifBold,
            TextStyle::Monospace,
        ] {
            for ch in '0'..='9' {
                let styled = styled_char(ch, style).unwrap();
                let (base, got) = unstyled_char(styled).unwrap();
                assert_eq!(base, ch, "digit base mismatch for {ch} {style:?}");
                assert_eq!(got, style, "digit style mismatch for {ch} {style:?}");
            }
        }
    }

    #[test]
    fn unstyle_bmp_hole_codepoints() {
        // Letterlike Symbols codepoints used as Mathematical Alphanumeric holes.
        assert_eq!(unstyled_char('\u{212C}'), Some(('B', TextStyle::Script)));
        assert_eq!(unstyled_char('\u{2110}'), Some(('I', TextStyle::Script)));
        assert_eq!(unstyled_char('\u{212D}'), Some(('C', TextStyle::Fraktur)));
        assert_eq!(unstyled_char('\u{2128}'), Some(('Z', TextStyle::Fraktur)));
        assert_eq!(unstyled_char('\u{210E}'), Some(('h', TextStyle::Italic)));
    }

    #[test]
    fn unstyle_plain_ascii_is_none() {
        assert_eq!(unstyled_char('x'), None);
        assert_eq!(unstyled_char('5'), None);
    }

    #[test]
    fn unstyle_outside_math_alphanumeric_block_is_none() {
        for ch in ['x', '\u{400}', '\u{10000}', '\u{1D800}', '\u{10FFFF}'] {
            assert_eq!(
                unstyled_char(ch),
                None,
                "unexpected mapping for U+{:X}",
                ch as u32
            );
        }
    }

    #[test]
    fn normal_passthrough() {
        assert_eq!(styled_char('x', TextStyle::Normal), Some('x'));
    }

    #[test]
    fn font_command_mapping() {
        assert_eq!(latex_font_to_style("mathbb"), Some(TextStyle::DoubleStruck));
        assert_eq!(latex_font_to_style("mathfrak"), Some(TextStyle::Fraktur));
        assert_eq!(latex_font_to_style("unknown"), None);
    }

    #[test]
    fn bold_greek_lowercase() {
        // α (U+03B1) → bold alpha U+1D6C2 '𝛂'
        assert_eq!(styled_char('\u{03B1}', TextStyle::Bold), Some('\u{1D6C2}'));
        // β (U+03B2) → bold beta U+1D6C3
        assert_eq!(styled_char('\u{03B2}', TextStyle::Bold), Some('\u{1D6C3}'));
        // ω (U+03C9) → bold omega U+1D6DA
        assert_eq!(styled_char('\u{03C9}', TextStyle::Bold), Some('\u{1D6DA}'));
        // σ (U+03C3) → bold sigma U+1D6D4
        assert_eq!(styled_char('\u{03C3}', TextStyle::Bold), Some('\u{1D6D4}'));
        // ς (U+03C2, final sigma) → U+1D6D3
        assert_eq!(styled_char('\u{03C2}', TextStyle::Bold), Some('\u{1D6D3}'));
    }

    #[test]
    fn bold_greek_uppercase() {
        // Α (U+0391) → bold Alpha U+1D6A8
        assert_eq!(styled_char('\u{0391}', TextStyle::Bold), Some('\u{1D6A8}'));
        // Σ (U+03A3) → bold Sigma U+1D6BA
        assert_eq!(styled_char('\u{03A3}', TextStyle::Bold), Some('\u{1D6BA}'));
        // Ω (U+03A9) → bold Omega U+1D6C0
        assert_eq!(styled_char('\u{03A9}', TextStyle::Bold), Some('\u{1D6C0}'));
    }

    #[test]
    fn bold_special_math_symbols() {
        assert_eq!(styled_char('\u{2202}', TextStyle::Bold), Some('\u{1D6DB}')); // ∂
        assert_eq!(styled_char('\u{2207}', TextStyle::Bold), Some('\u{1D6C1}')); // ∇
        assert_eq!(styled_char('\u{03F5}', TextStyle::Bold), Some('\u{1D6DC}')); // ϵ
        assert_eq!(styled_char('\u{03D1}', TextStyle::Bold), Some('\u{1D6DD}')); // ϑ
        assert_eq!(styled_char('\u{03D5}', TextStyle::Bold), Some('\u{1D6DF}')); // ϕ
    }

    #[test]
    fn bold_italic_greek() {
        // α (U+03B1) → bold italic alpha U+1D736
        assert_eq!(
            styled_char('\u{03B1}', TextStyle::BoldItalic),
            Some('\u{1D736}')
        );
        // Α (U+0391) → bold italic Alpha U+1D71C
        assert_eq!(
            styled_char('\u{0391}', TextStyle::BoldItalic),
            Some('\u{1D71C}')
        );
        // Σ (U+03A3) → bold italic Sigma U+1D72E
        assert_eq!(
            styled_char('\u{03A3}', TextStyle::BoldItalic),
            Some('\u{1D72E}')
        );
        // ω (U+03C9) → bold italic omega U+1D74E
        assert_eq!(
            styled_char('\u{03C9}', TextStyle::BoldItalic),
            Some('\u{1D74E}')
        );
    }
}
