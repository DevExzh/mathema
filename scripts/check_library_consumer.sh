#!/usr/bin/env bash
# Build a throwaway crate that depends on mathema with default features, as a
# library user would, and check that none of the CLI dependencies come along.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/mathema-consumer.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT

mkdir "$scratch/src"
cat >"$scratch/Cargo.toml" <<TOML
[package]
name = "mathema-consumer"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
mathema = { path = "$root" }

[features]
# Construct every option struct from outside the crate, as a user must once
# they are non-exhaustive: through Default, constructors and with_* builders.
options = ["mathema/raster", "mathema/serde"]

[workspace]
TOML
cat >"$scratch/src/main.rs" <<'RS'
fn main() {
    let mathml = mathema::convert("x^2", mathema::Format::LaTeX, mathema::Format::MathML).unwrap();
    assert!(mathml.contains("<msup>"));
    #[cfg(feature = "options")]
    options();
}

#[cfg(feature = "options")]
fn options() {
    use mathema::ast::{BoxShape, FractionKind, LengthUnit, LimitStyle, OperatorAttr, Rational, RuleThickness};
    use mathema::{
        Config, Diagnostic, DiagnosticKind, ImageFormat, LatexProfile, MathExpr, MathNode,
        MathmlOptions, MathmlProfile, MtefWriteOptions, MtefVersion, OmmlOptions,
        OmmlRunProperties, OutputLimits, PngCompression, PngFilter, RasterLimits, RasterOptions,
        RasterRequestLimits, RenderOptions, Strictness, SvgLimits, SvgMode, SvgOptions,
        TypesettingPolicy, UndefinedCommands,
    };

    let config = Config::default()
        .with_strictness(Strictness::Lenient)
        .with_max_input_bytes(Some(1 << 20))
        .with_max_output_bytes(Some(1 << 20))
        .with_max_pixels(1 << 24)
        .with_max_nodes(Some(1 << 16))
        .with_max_depth(64)
        .with_undefined_commands(UndefinedCommands::Escape)
        .with_typesetting(TypesettingPolicy::default())
        .with_latex_profile(LatexProfile::PdfLaTeX)
        .with_source_ranges(true)
        .with_ignore_color(true);
    let result = mathema::from_latex_with(r"\textcolor{red}{a \above 2pt b}", &config).unwrap();
    assert!(!result.to_latex().unwrap().contains("color"));

    let mathml = MathmlOptions::standard().with_profile(MathmlProfile::Standard);
    result.to_mathml_with_options(&mathml).unwrap();
    let omml = OmmlOptions::default()
        .with_run_properties(OmmlRunProperties::WordprocessingMl)
        .with_display_block(None);
    result.to_omml_with_options(&omml).unwrap();
    let _ = MtefWriteOptions::new(MtefVersion::V5);
    let _ = MtefWriteOptions::default();
    let _ = OutputLimits::with_max_bytes(1 << 20);

    let render = RenderOptions::default()
        .with_font_size_px(20.0)
        .with_display_mode(true)
        .with_fg_color("black")
        .with_font_family("serif");
    let svg = SvgOptions::new(render.clone())
        .with_mode(SvgMode::Text)
        .with_title("t")
        .with_aria_label("a")
        .with_source_metadata(false);
    result.to_svg_with_svg_options(&svg).unwrap();
    let _ = SvgLimits::default();

    let raster = RasterOptions::default()
        .with_render(render)
        .with_format(ImageFormat::Png)
        .with_scale(2.0)
        .with_background([255, 255, 255, 255])
        .with_quality(90)
        .with_png_compression(PngCompression::custom(6, PngFilter::None));
    assert!(result.to_png_with(&raster).unwrap().starts_with(b"\x89PNG"));
    let _ = RasterLimits::default().with_max_width(4096);
    let _ = RasterRequestLimits::new().with_output_limits(OutputLimits::default());

    // AST values a user builds by hand.
    let fraction = MathNode::fraction_with_thickness(
        FractionKind::Normal,
        MathNode::Identifier("a".into()),
        MathNode::Operator(OperatorAttr::new("sin", LimitStyle::Default)),
        RuleThickness::length(Rational::new(2, 1), LengthUnit::Pt),
    );
    let boxed = MathNode::boxed(MathNode::fraction(FractionKind::Normal, MathNode::Identifier("c".into()), MathNode::Identifier("d".into())), Some("red".into()), None, BoxShape::Padded);
    let root = MathNode::root(MathNode::Number("3".into()), MathNode::subscript(MathNode::Identifier("x".into()), MathNode::Number("1".into())));
    // Every struct-like variant is matched with `..`.
    assert!(matches!(&root, MathNode::Root { index, .. } if **index == MathNode::Number("3".into())));
    let _ = mathema::ast::compact::CompactNode::subscript;
    // Error and layout payloads too: built with constructors, matched with `..`.
    let error = mathema::Error::mathml_parse("bad".into());
    assert!(matches!(&error, mathema::Error::MathmlParse { message, .. } if message == "bad"));
    let _ = mathema::ast::FontSize::logical;
    let _ = mathema::render::layout::BoxKind::rule;
    let _ = mathema::render::arena::ArenaBoxKind::rule;
    let expr = MathExpr::inline(vec![fraction, boxed, root]);
    let latex = mathema::write_expr(&expr, mathema::Format::LaTeX, &Config::default()).unwrap();
    assert!(latex.contains("genfrac") && latex.contains("colorbox") && latex.contains(r"\sqrt[3]"), "{latex}");
    let _ = mathema::render::arena::ArenaPositionedBox::new;
    let _ = Diagnostic::new(DiagnosticKind::Warning, "w", None);
}
RS
# Start from the repository's lock file so the consumer resolves the same versions.
cp "$root/Cargo.lock" "$scratch/Cargo.lock"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}/consumer"
cargo run --quiet --manifest-path "$scratch/Cargo.toml"
cargo run --quiet --manifest-path "$scratch/Cargo.toml" --features options
tree=$(cargo tree --manifest-path "$scratch/Cargo.toml" --edges normal --prefix none)
if grep -E '^(clap|miette|indicatif|same-file|unicode-normalization|caseless|signal-hook|libc) ' <<<"$tree"; then
    echo "a default-features dependency on mathema pulls in CLI crates" >&2
    exit 1
fi
echo "library-only consumer builds with $(sort -u <<<"$tree" | wc -l) normal dependencies, no CLI crates"
