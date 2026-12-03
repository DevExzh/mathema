/// Whether unescaped braces pair up.
pub(crate) fn balanced(latex: &str) -> bool {
    let mut depth = 0usize;
    let mut chars = latex.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if chars.as_str().starts_with("verb") => return true,
            '\\' => {
                chars.next();
            },
            '{' => depth += 1,
            '}' => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => return false,
            },
            _ => {},
        }
    }
    depth == 0
}

/// Parse `latex` back in Strict mode, after checking its groups.
pub(crate) fn reread(latex: &str) -> mathema::ConvertResult {
    assert!(balanced(latex), "unbalanced groups: {latex}");
    let read = mathema::from_latex(latex).unwrap_or_else(|e| panic!("{latex:?}: {e}"));
    assert!(read.diagnostics().is_empty(), "{latex:?} has diagnostics");
    read
}
