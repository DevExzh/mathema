//! Arrows as long as their labels, as text in the font of mathematics.
//!
//! Office stretches an arrow only as the character of an `m:groupChr`, which
//! Word for Windows 2019 draws on the wrong side of a smaller label. In normal
//! text, U+23AF HORIZONTAL LINE EXTENSION joins the arrow beside it, so
//! `⎯⎯→` is one arrow in every version.

/// The extension of an arrow with one line.
const LINE: char = '\u{23AF}';

/// Widths in hundredths of an em of Cambria Math: `→`, and [`LINE`].
const ARROW: u32 = 94;
const EXTENSION: u32 = 57;

/// How much longer than its label an arrow is.
const MARGIN: u32 = 40;

/// The widest label an arrow is made as long as, which bounds its characters.
pub(super) const LONGEST_LABEL: u32 = 4000;

/// Arrows with two lines or a bar, which have no extension, and their long forms.
const LONG: [(char, char); 4] = [
    ('\u{21D0}', '\u{27F8}'),
    ('\u{21D2}', '\u{27F9}'),
    ('\u{21D4}', '\u{27FA}'),
    ('\u{21A6}', '\u{27FC}'),
];

/// `arrow` made long enough for a label `label` hundredths of an em wide, or
/// `None` if it is, or cannot be stretched. An arrow without a label is that of
/// `\ce`, which is a long one.
pub(super) fn stretched(arrow: char, label: u32) -> Option<String> {
    let missing = match label {
        0 => EXTENSION,
        _ => (label.min(LONGEST_LABEL) + MARGIN).checked_sub(ARROW + 1)? + 1,
    };
    let line = |count: u32| std::iter::repeat_n(LINE, count as usize);
    let count = missing.div_ceil(EXTENSION);
    Some(match arrow {
        '\u{2190}' => std::iter::once(arrow).chain(line(count)).collect(),
        '\u{2192}' => line(count).chain([arrow]).collect(),
        // Its second head makes it longer already.
        '\u{2194}' => std::iter::once('\u{2190}')
            .chain(line(count.saturating_sub(1)))
            .chain(['\u{2192}'])
            .collect(),
        _ => LONG
            .iter()
            .find(|(short, _)| *short == arrow)?
            .1
            .to_string(),
    })
}

/// The arrow that [`stretched`] made `text` of with [`LINE`].
pub(crate) fn unstretched(text: &str) -> Option<char> {
    let line = text.trim_matches(LINE);
    let lined = line.len() < text.len();
    match line {
        "\u{2190}" if lined && text.starts_with(line) => Some('\u{2190}'),
        "\u{2192}" if lined && text.ends_with(line) => Some('\u{2192}'),
        _ => {
            if let Some(inner) = text
                .strip_prefix('\u{2190}')
                .and_then(|text| text.strip_suffix('\u{2192}'))
            {
                return inner.chars().all(|ch| ch == LINE).then_some('\u{2194}');
            }
            None
        },
    }
}

/// The arrow whose long form is `text`, which stands for it only with a label.
pub(crate) fn shortened(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let long = chars.next().filter(|_| chars.as_str().is_empty())?;
    LONG.iter()
        .find(|&&(_, l)| l == long)
        .map(|&(short, _)| short)
}

/// About how wide a character of a label is, in hundredths of the size of the
/// text beside it: a label is in the size of a script.
pub(super) fn letter_width(ch: char) -> u32 {
    match ch {
        '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' => 0,
        'i' | 'j' | 'l' | 't' | 'f' | 'r' | 'I' | ' ' | '.' | ',' | ':' | ';' | '!' | '|' | '('
        | ')' | '[' | ']' | '\u{2236}' => 24,
        // Written as `−` and `∗`.
        '-' | '*' => 73,
        'm' | 'w' | 'M' | 'W' => 65,
        'A'..='Z' | 'Α'..='Ω' => 47,
        ' '..='~' | 'α'..='ω' => 40,
        // Signs and letters of other scripts, which can be as wide as high.
        _ => 73,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stretched_arrow_is_read_back() {
        for arrow in "←→↔⇐⇒⇔↦".chars() {
            for label in [0, 100, 330, u32::MAX] {
                let text = stretched(arrow, label).unwrap();
                assert_eq!(
                    unstretched(&text).or(shortened(&text)),
                    Some(arrow),
                    "{text}"
                );
                assert!(text.chars().count() < 80);
            }
            assert_eq!(stretched(arrow, 30), None);
            assert_eq!(unstretched(arrow.encode_utf8(&mut [0; 4])), None);
        }
        for other in ["", "⎯", "⎯⎯", "⎯←", "→⎯", "a", "⟶", "⎯⎯→⎯"] {
            assert_eq!(unstretched(other), None, "{other}");
        }
    }
}
