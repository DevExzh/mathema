use mathema::error::{Config, Strictness};

#[path = "support/latex_groups.rs"]
mod latex_groups;
use latex_groups::reread;

/// MTEF shapes that once wrote unbalanced braces, or a script argument that
/// is not one token: an n-ary operator without a LaTeX command as a whole
/// script (the writer before `1e7a6142` failed its debug assertion on it), and
/// a relation without one as a whole limit. The fixtures were written by
/// mathema's MTEF writer; their README gives the sources.
#[test]
fn mtef_fuzz_inputs() {
    let lenient = Config::default().with_strictness(Strictness::Lenient);
    for (data, fragment) in [
        (
            &include_bytes!("fixtures/latex-escaping/mtef-brace-operator.bin")[..],
            r"^{\mathop{\}}\nolimits_t",
        ),
        (
            &include_bytes!("fixtures/latex-escaping/mtef-relation-in-script.bin")[..],
            r"\mathrel{",
        ),
    ] {
        let latex = mathema::from_mtef_bytes_with(data, &lenient)
            .unwrap()
            .to_latex()
            .unwrap();
        assert!(latex.contains(fragment), "{latex}");
        assert_eq!(reread(&latex).to_latex().unwrap(), latex);
    }
}
