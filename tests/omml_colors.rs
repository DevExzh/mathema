//! Color never changes the formula that is read from OMML, and every letter
//! has the color that Word gives it: that of its run, or black. The formulas
//! are generated, with names and numbers split into runs as Word splits them.

use mathema::from_omml;

#[path = "support/unicode_math_roundtrip.rs"]
#[allow(dead_code)]
mod roundtrip;

const COLORS: [&str; 4] = ["000000", "FF0000", "0000FF", "00B050"];

/// A formula with a place for the color of each run and each `m:ctrlPr`.
/// Runs that are parts of one name share a place.
struct Generator {
    state: u64,
    places: usize,
    /// The letters and digits, with the place of their run.
    letters: Vec<(char, usize)>,
}

impl Generator {
    fn below(&mut self, n: u64) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state >> 16) % n
    }

    fn place(&mut self) -> usize {
        self.places += 1;
        self.places - 1
    }

    fn run(&mut self, text: &str, upright: bool, place: usize) -> String {
        self.letters.extend(
            text.replace("&amp;", "")
                .chars()
                .filter(|c| c.is_alphanumeric())
                .map(|c| (c, place)),
        );
        let style = if upright {
            r#"<m:rPr><m:sty m:val="p"/></m:rPr>"#
        } else {
            ""
        };
        format!("<m:r>{style}[r{place}]<m:t>{text}</m:t></m:r>")
    }

    /// `text` in one run, in two, or in one for each character.
    fn split(&mut self, text: &str, upright: bool) -> String {
        let place = self.place();
        match self.below(4) {
            3 => text
                .chars()
                .map(|c| self.run(c.encode_utf8(&mut [0; 4]), upright, place))
                .collect(),
            0 if text.len() > 1 => {
                let (a, b) = text.split_at(1 + self.below(text.len() as u64 - 1) as usize);
                self.run(a, upright, place) + &self.run(b, upright, place)
            },
            _ => self.run(text, upright, place),
        }
    }

    fn sign(&mut self) -> String {
        let place = self.place();
        format!("<m:ctrlPr>[c{place}]</m:ctrlPr>")
    }

    /// A row of an equation array, with its alignment point in a run of its
    /// own or with what is beside it.
    fn aligned_row(&mut self, depth: usize) -> String {
        let before = if self.below(2) == 0 {
            self.formula(depth)
        } else {
            String::new()
        };
        let text =
            ["&amp;", "a&amp;=b", "&amp;=2", "x+&amp;", "a&amp;b&amp;c"][self.below(5) as usize];
        let place = self.place();
        let mark = self.run(text, false, place);
        before + &mark + &self.formula(depth)
    }

    fn formula(&mut self, depth: usize) -> String {
        let pieces = 1 + self.below(3);
        (0..pieces).map(|_| self.piece(depth)).collect()
    }

    fn piece(&mut self, depth: usize) -> String {
        if depth == 0 {
            return match self.below(5) {
                0 => self.split("123", false),
                1 => self.split("=", false),
                2 => self.split("ab", false),
                3 => self.split("4.5", false),
                _ => self.split("x+y", false),
            };
        }
        let d = depth - 1;
        let sign = self.sign();
        match self.below(18) {
            0 => format!(
                "<m:f><m:fPr>{sign}</m:fPr><m:num>{}</m:num><m:den>{}</m:den></m:f>",
                self.formula(d),
                self.formula(d)
            ),
            1 => format!(
                "<m:rad><m:radPr>{sign}</m:radPr><m:deg>{}</m:deg><m:e>{}</m:e></m:rad>",
                self.formula(d),
                self.formula(d)
            ),
            2 => format!(
                "<m:sSup><m:sSupPr>{sign}</m:sSupPr><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>",
                self.split("x", false),
                self.formula(d)
            ),
            3 => format!(
                "<m:sSubSup><m:e>{}</m:e><m:sub>{}</m:sub><m:sup>{}</m:sup></m:sSubSup>",
                self.split("x", false),
                self.formula(d),
                self.formula(d)
            ),
            4 | 5 => format!(
                r#"<m:nary><m:naryPr><m:chr m:val="∑"/>{sign}</m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:nary>"#,
                self.formula(d),
                self.formula(d),
                self.formula(d)
            ),
            6 | 7 => {
                let name = ["sin", "log", "erf"][self.below(3) as usize];
                format!(
                    "<m:func><m:funcPr>{sign}</m:funcPr><m:fName>{}</m:fName><m:e>{}</m:e></m:func>",
                    self.split(name, true),
                    self.formula(d)
                )
            },
            8 => format!(
                "<m:func><m:fName><m:limLow><m:e>{}</m:e><m:lim>{}</m:lim></m:limLow></m:fName><m:e>{}</m:e></m:func>",
                self.split("lim", true),
                self.formula(d),
                self.formula(d)
            ),
            9 => format!(
                r#"<m:acc><m:accPr><m:chr m:val="̂"/>{sign}</m:accPr><m:e>{}</m:e></m:acc>"#,
                self.formula(d)
            ),
            10 => format!(
                r#"<m:groupChr><m:groupChrPr><m:chr m:val="⏞"/><m:pos m:val="top"/>{sign}</m:groupChrPr><m:e>{}</m:e></m:groupChr>"#,
                self.formula(d)
            ),
            11 => format!(
                "<m:borderBox><m:borderBoxPr>{sign}</m:borderBoxPr><m:e>{}</m:e></m:borderBox>",
                self.formula(d)
            ),
            12 => format!(
                "<m:m><m:mr><m:e>{}</m:e><m:e>{}</m:e></m:mr></m:m>",
                self.formula(d),
                self.formula(d)
            ),
            13 => format!(
                r#"<w:ins w:id="1" w:author="a">{}</w:ins>"#,
                self.formula(d)
            ),
            // What most documents have: cases and aligned equations.
            14 | 15 => format!(
                r#"<m:d><m:dPr><m:begChr m:val="{{"/><m:endChr m:val=""/>{sign}</m:dPr><m:e><m:eqArr><m:e>{}</m:e><m:e>{}</m:e></m:eqArr></m:e></m:d>"#,
                self.aligned_row(d),
                self.aligned_row(d)
            ),
            16 => format!(
                "<m:eqArr><m:e>{}</m:e><m:e>{}</m:e></m:eqArr>",
                self.aligned_row(d),
                self.aligned_row(d)
            ),
            _ => format!(
                "<m:d><m:dPr>{sign}</m:dPr><m:e>{}</m:e><m:e>{}</m:e></m:d>",
                self.formula(d),
                self.formula(d)
            ),
        }
    }
}

/// `template` with a color, or none, in each place.
fn paint(template: &str, colors: &[Option<&str>]) -> String {
    let mut out = String::from(
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    );
    let mut parts = template.split('[');
    out.push_str(parts.next().unwrap());
    for part in parts {
        let (place, rest) = part.split_once(']').unwrap();
        if let Some(color) = colors[place[1..].parse::<usize>().unwrap()] {
            out.push_str(&format!(r#"<w:rPr><w:color w:val="{color}"/></w:rPr>"#));
        }
        out.push_str(rest);
    }
    out + "</m:oMath>"
}

/// The letters and digits of MathML with the color each is shown in.
fn colored_letters(mathml: &str) -> Vec<(char, String)> {
    fn walk(node: roxmltree::Node<'_, '_>, color: &str, out: &mut Vec<(char, String)>) {
        let color = node.attribute("mathcolor").unwrap_or(color);
        if let Some(text) = node.text().filter(|_| node.is_text()) {
            let letters = text.chars().filter(|c| c.is_alphanumeric());
            out.extend(letters.map(|c| (c, color.trim_start_matches('#').to_uppercase())));
        }
        node.children().for_each(|child| walk(child, color, out));
    }
    let document = roxmltree::Document::parse(mathml).unwrap();
    let mut out = Vec::new();
    walk(document.root(), "000000", &mut out);
    out.sort();
    out
}

#[test]
fn color_changes_no_formula() {
    for seed in 1..=600_u64 {
        let mut generator = Generator {
            state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15),
            places: 0,
            letters: Vec::new(),
        };
        let template = generator.formula(1 + seed as usize % 3);
        let places = generator.places;
        let read = |colors: &[Option<&str>]| {
            let omml = paint(&template, colors);
            match from_omml(&omml) {
                Ok(read) => read.to_mathml().unwrap(),
                Err(error) => panic!("seed {seed}: {error}: {omml}"),
            }
        };
        // A row with a color is an `mstyle`.
        let structure = |mathml: &str| roundtrip::structure(mathml).replace("mstyle(", "mrow(");
        let expected = structure(&read(&vec![None; places]));
        let signs: Vec<bool> = (0..places)
            .map(|place| template.contains(&format!("[c{place}]")))
            .collect();
        for policy in 0..7 {
            let colors: Vec<Option<&str>> = signs
                .iter()
                .map(|&sign| {
                    let any = generator.below(5) as usize;
                    let random = COLORS.get(any).copied();
                    match (policy, sign) {
                        // All of it, as a user who selects the formula has it.
                        (0, _) | (1, true) => Some("FF0000"),
                        (2, true) => Some("000000"),
                        (3, true) | (4, false) | (5, _) => random,
                        // The signs in one color, and some runs in it, too.
                        (6, true) => Some("0000FF"),
                        (6, false) => (any < 2).then_some("0000FF"),
                        _ => None,
                    }
                })
                .collect();
            let mathml = read(&colors);
            let omml = || paint(&template, &colors);
            assert_eq!(
                structure(&mathml),
                expected,
                "seed {seed}, policy {policy}: {}",
                omml()
            );
            let mut letters: Vec<(char, String)> = generator
                .letters
                .iter()
                .map(|&(c, place)| (c, colors[place].unwrap_or("000000").to_owned()))
                .collect();
            letters.sort();
            assert_eq!(
                colored_letters(&mathml),
                letters,
                "seed {seed}, policy {policy}: {}\n{mathml}",
                omml()
            );
        }
    }
}

/// An `&` that is no alignment point has its color, too, alone or not.
#[test]
fn a_literal_ampersand_is_black() {
    for text in ["&amp;", "a&amp;b"] {
        let template = format!(
            "<m:d><m:dPr><m:ctrlPr>[c0]</m:ctrlPr></m:dPr><m:e><m:r>[r1]<m:t>{text}</m:t></m:r></m:e></m:d>"
        );
        let latex = from_omml(&paint(&template, &[Some("FF0000"), None]))
            .unwrap()
            .to_latex()
            .unwrap();
        assert!(latex.contains(r"\textcolor{#000000}{\&}"), "{latex}");
    }
}
