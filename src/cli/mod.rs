pub mod detect;
pub mod error;
mod output;

#[cfg(feature = "render")]
use std::io::Write as _;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand, ValueEnum};
use indicatif::{ProgressBar, ProgressStyle};
use mathema::Format;

use self::error::CliError;

#[derive(Parser)]
#[command(
    name = "mathema",
    version,
    about = "Convert math formulas between LaTeX, MathML, OMML, MTEF, and UnicodeMath"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Convert between math formats
    Convert(ConvertArgs),
    /// Validate input without producing output
    Validate(ValidateArgs),
    /// Render math to SVG, PNG, or JPEG
    #[cfg(feature = "render")]
    Render(RenderArgs),
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum OmmlDialect {
    /// Pure OMML without host run properties.
    Pure,
    /// OMML embedded in WordprocessingML.
    #[value(alias = "wordprocessingml")]
    Word,
    /// OMML embedded in DrawingML, used by PowerPoint.
    #[value(alias = "drawingml")]
    Drawing,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum OmmlAtomBoxesArg {
    /// Write boxes, so that the OMML reads back the same.
    Keep,
    /// Leave boxes out, for output that looks right in Word.
    Omit,
}

/// The OMML options given on the command line, if any.
fn omml_options(
    dialect: Option<OmmlDialect>,
    atom_boxes: Option<OmmlAtomBoxesArg>,
) -> Option<mathema::OmmlOptions> {
    if dialect.is_none() && atom_boxes.is_none() {
        return None;
    }
    let options = dialect.unwrap_or(OmmlDialect::Pure).options();
    Some(match atom_boxes {
        None => options,
        Some(OmmlAtomBoxesArg::Keep) => options.with_atom_boxes(mathema::OmmlAtomBoxes::Keep),
        Some(OmmlAtomBoxesArg::Omit) => options.with_atom_boxes(mathema::OmmlAtomBoxes::Omit),
    })
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum LatexOutputProfile {
    /// Historical KaTeX-oriented fragment spelling.
    Katex,
    /// A fragment intended for pdfLaTeX with amsmath, amssymb and xcolor.
    Pdflatex,
}

impl LatexOutputProfile {
    fn config(self, config: mathema::Config) -> mathema::Config {
        config.with_latex_profile(match self {
            Self::Katex => mathema::LatexProfile::KaTeX,
            Self::Pdflatex => mathema::LatexProfile::PdfLaTeX,
        })
    }
}

impl OmmlDialect {
    fn options(self) -> mathema::OmmlOptions {
        let run_properties = match self {
            Self::Pure => mathema::OmmlRunProperties::None,
            Self::Word => mathema::OmmlRunProperties::WordprocessingMl,
            Self::Drawing => mathema::OmmlRunProperties::DrawingMl,
        };
        mathema::OmmlOptions::default().with_run_properties(run_properties)
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum MathmlProfileArg {
    /// Presentation MathML with private round-trip attributes retained.
    RoundTrip,
    /// Schema-oriented Presentation MathML without private metadata.
    Standard,
}

impl MathmlProfileArg {
    fn options(self) -> mathema::MathmlOptions {
        let profile = match self {
            Self::RoundTrip => mathema::MathmlProfile::RoundTrip,
            Self::Standard => mathema::MathmlProfile::Standard,
        };
        mathema::MathmlOptions::default().with_profile(profile)
    }
}

#[cfg(feature = "render")]
#[derive(Args, Clone, Copy)]
struct SvgMetadataArgs {
    /// Include TeX for every SVG input (tex) or omit automatic metadata (none)
    #[arg(long, value_name = "tex|none", value_parser = parse_source_metadata, conflicts_with = "no_source_metadata")]
    source_metadata: Option<bool>,

    /// Omit the automatic SVG title, description and TeX annotation
    #[arg(long)]
    no_source_metadata: bool,
}

#[cfg(feature = "render")]
impl SvgMetadataArgs {
    fn enabled(self) -> Option<bool> {
        self.source_metadata
            .or(self.no_source_metadata.then_some(false))
    }
}

#[cfg(feature = "render")]
fn parse_source_metadata(value: &str) -> Result<bool, String> {
    match value {
        "tex" => Ok(true),
        "none" => Ok(false),
        _ => Err("expected tex or none".into()),
    }
}

#[derive(Args)]
pub struct ConvertArgs {
    /// Maximum output bytes per equation, or "unlimited".
    #[arg(long, value_parser = parse_budget)]
    max_output_bytes: Option<Budget>,

    /// Input format (auto-detected if omitted)
    #[arg(short, long, value_parser = parse_format)]
    pub from: Option<Format>,

    /// Output format (required)
    #[arg(short, long, value_parser = parse_format)]
    pub to: Format,

    /// SVG backend when the output format is SVG.
    #[cfg(feature = "render")]
    #[arg(long, default_value = "standalone", value_parser = parse_svg_mode)]
    pub svg_mode: SvgMode,

    #[cfg(feature = "render")]
    #[command(flatten)]
    metadata: SvgMetadataArgs,

    /// Output file or directory (stdout if omitted or `-`)
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Use lenient parsing (collect warnings instead of failing)
    #[arg(long)]
    pub lenient: bool,

    /// Discard every color of the input.
    #[arg(long)]
    pub ignore_color: bool,

    /// Also print informational diagnostics to stderr (warnings are always shown)
    #[arg(long)]
    pub diagnostics: bool,

    /// Select the OMML host dialect: pure, word, or drawing.
    #[arg(long, value_enum)]
    omml_dialect: Option<OmmlDialect>,

    /// Whether m:box keeps TeX atom classes in OMML. Word draws such boxes
    /// badly, so the word and drawing dialects omit them by default.
    #[arg(long, value_enum)]
    omml_atom_boxes: Option<OmmlAtomBoxesArg>,

    /// Select the emitted LaTeX consumer profile.
    #[arg(long, value_enum)]
    latex_profile: Option<LatexOutputProfile>,

    /// Select the MathML output profile: round-trip or standard.
    #[arg(long, value_enum)]
    mathml_profile: Option<MathmlProfileArg>,

    /// Mark a named function and its argument with MathML 4 `intent` for
    /// screen readers, where the input has no U+2061 between them. Not
    /// allowed with `--mathml-profile standard`, which writes MathML 3.
    #[arg(long)]
    function_intent: bool,

    /// Read input as raw binary MTEF from a file or stdin. Implies `--from mtef`.
    #[arg(long = "mtef-binary", visible_alias = "binary")]
    pub mtef_binary: bool,

    /// Treat the single positional argument as an expression, even if a file
    /// of that name exists or it looks like a path.
    #[arg(long, conflicts_with = "mtef_binary")]
    pub inline: bool,

    /// Input: file paths, `-` for stdin, or an inline expression (reads stdin
    /// if omitted). A lone `-` reads stdin, not the expression `-`: pass
    /// `--inline -` for that, and `./-` for a file named `-`
    pub input: Vec<String>,
}

#[derive(Args)]
pub struct ValidateArgs {
    /// Input format (auto-detected if omitted)
    #[arg(short, long, value_parser = parse_format)]
    pub from: Option<Format>,

    /// Use lenient parsing
    #[arg(long)]
    pub lenient: bool,

    /// Also print informational diagnostics to stderr (warnings are always shown)
    #[arg(long)]
    pub diagnostics: bool,

    /// Read input as raw binary MTEF from a file or stdin. Implies `--from mtef`.
    #[arg(long = "mtef-binary", visible_alias = "binary")]
    pub mtef_binary: bool,

    /// Treat the single positional argument as an expression, even if a file
    /// of that name exists or it looks like a path.
    #[arg(long, conflicts_with = "mtef_binary")]
    pub inline: bool,

    /// Input: file paths, `-` for stdin, or an inline expression (reads stdin
    /// if omitted). A lone `-` reads stdin, not the expression `-`: pass
    /// `--inline -` for that, and `./-` for a file named `-`
    pub input: Vec<String>,
}

#[cfg(feature = "render")]
#[derive(Args)]
pub struct RenderArgs {
    /// Maximum encoded bytes per image, or "unlimited".
    #[arg(long, value_parser = parse_budget)]
    max_output_bytes: Option<Budget>,

    /// Maximum pixels per raster image, or "unlimited" within the per-side ceiling.
    #[cfg(feature = "raster")]
    #[arg(long, value_parser = parse_budget)]
    max_pixels: Option<Budget>,

    /// Input format (auto-detected if omitted)
    #[arg(short, long, value_parser = parse_format)]
    pub from: Option<Format>,

    /// Output format: svg (default), png, jpeg
    #[arg(long, default_value = "svg", value_parser = parse_render_format)]
    pub format: Format,

    /// SVG backend: embedded outlines (default) or client-font text.
    #[arg(long, default_value = "standalone", value_parser = parse_svg_mode)]
    pub svg_mode: SvgMode,

    #[command(flatten)]
    metadata: SvgMetadataArgs,

    /// Font size in pixels
    #[arg(long, default_value = "16")]
    pub font_size: f64,

    /// Output scale applied to the font size (e.g. 2 for twice the resolution)
    #[arg(long, default_value = "1")]
    pub scale: f64,

    /// PNG compression: none, fastest, fast, balanced (default: level 6
    /// without a row filter) or high (level 9 without a filter), or
    /// LEVEL:FILTER with a DEFLATE level 0-9 and a filter none, sub, up,
    /// average, paeth, adaptive or min-entropy (e.g. 6:adaptive, the png
    /// crate's default). Level 0 stores the rows unfiltered.
    #[cfg(feature = "raster")]
    #[arg(long, default_value = "balanced", value_parser = parse_png_compression)]
    pub png_compression: mathema::PngCompression,

    /// Foreground color (default: currentColor)
    #[arg(long, default_value = "currentColor")]
    pub color: String,

    /// Accessible SVG title.
    #[arg(long)]
    pub title: Option<String>,

    /// Accessible SVG label.
    #[arg(long = "aria-label")]
    pub aria_label: Option<String>,

    /// Prefix generated SVG IDs for document composition.
    #[arg(long)]
    pub id_prefix: Option<String>,

    /// Write PNG or JPEG bytes to stdout even when it is a terminal.
    #[arg(long)]
    pub force: bool,

    /// Output file or directory (stdout if omitted or `-`)
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Use lenient parsing
    #[arg(long)]
    pub lenient: bool,

    /// Discard every color of the input.
    #[arg(long)]
    pub ignore_color: bool,

    /// Also print informational diagnostics to stderr (warnings are always shown)
    #[arg(long)]
    pub diagnostics: bool,

    /// Read input as raw binary MTEF from a file or stdin. Implies `--from mtef`.
    #[arg(long = "mtef-binary", visible_alias = "binary")]
    pub mtef_binary: bool,

    /// Treat the single positional argument as an expression, even if a file
    /// of that name exists or it looks like a path.
    #[arg(long, conflicts_with = "mtef_binary")]
    pub inline: bool,

    /// Input: file paths, `-` for stdin, or an inline expression (reads stdin
    /// if omitted). A lone `-` reads stdin, not the expression `-`: pass
    /// `--inline -` for that, and `./-` for a file named `-`
    pub input: Vec<String>,
}

#[cfg(feature = "render")]
type SvgMode = mathema::SvgMode;

#[derive(Clone, Copy)]
struct Budget(Option<usize>);

fn parse_budget(value: &str) -> Result<Budget, String> {
    if value == "unlimited" {
        Ok(Budget(None))
    } else {
        value
            .parse()
            .map(|n| Budget(Some(n)))
            .map_err(|_| "expected a nonnegative integer or unlimited".into())
    }
}

fn parse_format(s: &str) -> Result<Format, String> {
    s.parse().map_err(|_| {
        format!(
            "unknown format '{s}'. Expected: latex, mathml, omml, mtef, unicodemath{}{}",
            if cfg!(feature = "render") {
                ", svg"
            } else {
                ""
            },
            if cfg!(feature = "raster") {
                ", png, jpeg"
            } else {
                ""
            },
        )
    })
}

#[cfg(feature = "render")]
fn parse_render_format(s: &str) -> Result<Format, String> {
    let format = s.parse::<Format>().map_err(|_| {
        format!(
            "unknown render format '{s}'. Expected: svg{}",
            if cfg!(feature = "raster") {
                ", png, jpeg"
            } else {
                ""
            },
        )
    })?;
    match format {
        #[cfg(feature = "render")]
        Format::Svg => Ok(format),
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => Ok(format),
        _ => Err(format!("'{s}' is not a render output format")),
    }
}

#[cfg(feature = "raster")]
fn parse_png_compression(s: &str) -> Result<mathema::PngCompression, String> {
    use mathema::{PngCompression, PngFilter};
    let value = s.to_ascii_lowercase();
    Ok(match value.as_str() {
        "none" => PngCompression::None,
        "fastest" => PngCompression::Fastest,
        "fast" => PngCompression::Fast,
        "balanced" => PngCompression::Balanced,
        "high" => PngCompression::High,
        _ => {
            let error = || {
                "unknown PNG compression. Expected: none, fastest, fast, balanced, high, \
                 or LEVEL:FILTER (level 0-9; filter none, sub, up, average, paeth, \
                 adaptive or min-entropy)"
                    .to_string()
            };
            let (level, filter) = value.split_once(':').ok_or_else(error)?;
            let level = level
                .parse::<u8>()
                .ok()
                .filter(|level| *level <= 9)
                .ok_or_else(error)?;
            let filter = match filter {
                "none" => PngFilter::None,
                "sub" => PngFilter::Sub,
                "up" => PngFilter::Up,
                "average" | "avg" => PngFilter::Average,
                "paeth" => PngFilter::Paeth,
                "adaptive" => PngFilter::Adaptive,
                "min-entropy" | "minentropy" => PngFilter::MinEntropy,
                _ => return Err(error()),
            };
            PngCompression::custom(level, filter)
        },
    })
}

#[cfg(feature = "render")]
fn parse_svg_mode(s: &str) -> Result<SvgMode, String> {
    match s.to_ascii_lowercase().as_str() {
        "standalone" | "embedded" | "outline" | "outlines" => Ok(mathema::SvgMode::Standalone),
        "text" => Ok(mathema::SvgMode::Text),
        _ => Err("unknown SVG mode. Expected: standalone or text".into()),
    }
}

/// Main entry point — parse args and dispatch.
pub fn run() -> Result<(), CliError> {
    let cli = Cli::parse();
    match cli.command {
        Command::Convert(args) => run_convert(args),
        Command::Validate(args) => run_validate(args),
        #[cfg(feature = "render")]
        Command::Render(args) => run_render(args),
    }
}

fn run_convert(args: ConvertArgs) -> Result<(), CliError> {
    let mut config = make_config(args.lenient)
        .with_ignore_color(args.ignore_color)
        .with_function_intent(args.function_intent);
    if let Some(Budget(limit)) = args.max_output_bytes {
        config = config.with_max_output_bytes(limit);
    }
    if let Some(profile) = args.latex_profile {
        if args.to != Format::LaTeX {
            return Err(CliError::Unsupported(
                "--latex-profile requires --to latex".into(),
            ));
        }
        config = profile.config(config);
    }
    let inputs = resolve_inputs(args.input, args.inline)?;
    validate_mtef_binary(args.mtef_binary, args.from, &inputs)?;
    validate_omml_dialect(args.omml_dialect, args.to)?;
    if args.omml_atom_boxes.is_some() && args.to != Format::Omml {
        return Err(CliError::Unsupported(
            "--omml-atom-boxes requires --to omml".into(),
        ));
    }
    validate_mathml_profile(args.mathml_profile, args.to)?;
    if args.function_intent && args.to != Format::MathML {
        return Err(CliError::Unsupported(
            "--function-intent requires --to mathml".into(),
        ));
    }
    if args.function_intent && matches!(args.mathml_profile, Some(MathmlProfileArg::Standard)) {
        // The standard profile writes MathML 3, which has no `intent`.
        return Err(CliError::Unsupported(
            "--function-intent conflicts with --mathml-profile standard".into(),
        ));
    }
    #[cfg(feature = "render")]
    validate_svg_mode(args.svg_mode, args.to)?;
    let is_batch = inputs.len() > 1;
    let output = output_path(args.output, is_batch)?;

    if is_batch {
        return run_convert_batch(
            inputs,
            output,
            &config,
            ConvertOptions {
                from: args.from,
                to: args.to,
                include_info: args.diagnostics,
                mtef_binary: args.mtef_binary,
                omml_options: omml_options(args.omml_dialect, args.omml_atom_boxes),
                mathml_profile: args.mathml_profile,
                #[cfg(feature = "render")]
                svg_mode: args.svg_mode,
                #[cfg(feature = "render")]
                source_metadata: args.metadata.enabled(),
            },
        );
    }

    // Single input. Check the output path before doing any work.
    let input = &inputs[0];
    let plan = single_output_plan(input, output.as_deref(), format_extension(args.to))?;
    let source_name = input_source_name(input);
    let (result, diagnostics) = if args.mtef_binary {
        let bytes = read_binary_input(input, &config)?;
        convert_binary_input(
            &bytes,
            args.to,
            &config,
            &source_name,
            ConversionOutputOptions {
                omml_options: omml_options(args.omml_dialect, args.omml_atom_boxes),
                mathml_profile: args.mathml_profile,
                #[cfg(feature = "render")]
                svg_mode: args.svg_mode,
                #[cfg(feature = "render")]
                source_metadata: args.metadata.enabled(),
            },
        )?
    } else {
        let (content, path) = read_text_input(input, &config)?;
        let from = resolve_format(args.from, path.as_deref(), &content)?;
        convert_text_input(
            input_for_format(&content, from),
            from,
            args.to,
            &config,
            &source_name,
            ConversionOutputOptions {
                omml_options: omml_options(args.omml_dialect, args.omml_atom_boxes),
                mathml_profile: args.mathml_profile,
                #[cfg(feature = "render")]
                svg_mode: args.svg_mode,
                #[cfg(feature = "render")]
                source_metadata: args.metadata.enabled(),
            },
        )?
    };
    print_diagnostics(&source_name, &diagnostics, args.diagnostics);

    match plan {
        Some(mut plan) => {
            plan.stage(0, result.as_bytes())?;
            plan.commit()?;
        },
        None => {
            println!("{result}");
        },
    }

    Ok(())
}

fn run_convert_batch(
    inputs: Vec<Input>,
    output: Option<PathBuf>,
    config: &mathema::Config,
    options: ConvertOptions,
) -> Result<(), CliError> {
    // If output is given, it must be a directory. Every target is checked
    // before the directory is created or any file is written, and outputs
    // are only moved into place once every input has converted.
    let mut plan = batch_output_plan(&inputs, output.as_deref(), format_extension(options.to))?;
    if let Some(dir) = output.as_deref() {
        plan.create_dir(dir)?;
    }

    let total = inputs.len() as u64;
    let pb = ProgressBar::new(total);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{spinner:.green} [{bar:40.cyan/blue}] {pos}/{len} {msg}")
            .expect("valid template")
            .progress_chars("#>-"),
    );

    let mut failures: Vec<(String, CliError)> = Vec::new();
    let mut success_count: u64 = 0;

    for (index, input) in inputs.iter().enumerate() {
        let path = match input {
            Input::File(p) => p,
            _ => unreachable!("batch mode only has File inputs"),
        };
        pb.set_message(path.display().to_string());
        let source_name = path.display().to_string();
        let conversion = if options.mtef_binary {
            match read_binary_input(input, config) {
                Ok(bytes) => convert_binary_input(
                    &bytes,
                    options.to,
                    config,
                    &source_name,
                    options.output_options(),
                ),
                Err(error) => Err(error),
            }
        } else {
            match read_file(path, config) {
                Ok(content) => match resolve_format(options.from, Some(path), &content) {
                    Ok(fmt) => convert_text_input(
                        input_for_format(&content, fmt),
                        fmt,
                        options.to,
                        config,
                        &source_name,
                        options.output_options(),
                    ),
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            }
        };

        match conversion {
            Ok((result, diagnostics)) => {
                print_diagnostics(&source_name, &diagnostics, options.include_info);
                match plan.stage(index, result.as_bytes()) {
                    Ok(()) => success_count += 1,
                    Err(e) => failures.push((source_name, e)),
                }
            },
            Err(e) => {
                failures.push((source_name, e));
            },
        }
        pb.inc(1);
    }

    pb.finish_and_clear();

    finish_batch(plan, inputs.len(), success_count, failures, "Converted")
}

fn run_validate(args: ValidateArgs) -> Result<(), CliError> {
    let config = make_config(args.lenient);
    let inputs = resolve_inputs(args.input, args.inline)?;
    validate_mtef_binary(args.mtef_binary, args.from, &inputs)?;
    let is_batch = inputs.len() > 1;

    let pb = if is_batch {
        let bar = ProgressBar::new(inputs.len() as u64);
        bar.set_style(
            ProgressStyle::default_bar()
                .template("{spinner:.green} [{bar:40.cyan/blue}] {pos}/{len} {msg}")
                .expect("valid template")
                .progress_chars("#>-"),
        );
        Some(bar)
    } else {
        None
    };

    let mut failures: Vec<(String, CliError)> = Vec::new();
    let mut success_count: u64 = 0;

    for input in &inputs {
        // Parse the actual input to validate it. Do not rewrite it to the same
        // format: validation should report reader diagnostics, not losses
        // caused solely by that round trip.
        let source_name = input_source_name(input);
        if let Input::File(path) = input
            && let Some(ref bar) = pb
        {
            bar.set_message(path.display().to_string());
        }
        let (from, parsed) = if args.mtef_binary {
            let bytes = match read_binary_input(input, &config) {
                Ok(bytes) => bytes,
                Err(error) => {
                    if !is_batch {
                        return Err(error);
                    }
                    failures.push((source_name, error));
                    if let Some(ref bar) = pb {
                        bar.inc(1);
                    }
                    continue;
                },
            };
            (
                Format::Mtef,
                parse_binary_input(&bytes, &config, &source_name, args.diagnostics),
            )
        } else {
            let (content, path) = match read_text_input(input, &config) {
                Ok(value) => value,
                Err(error) => {
                    if !is_batch {
                        return Err(error);
                    }
                    failures.push((source_name, error));
                    if let Some(ref bar) = pb {
                        bar.inc(1);
                    }
                    continue;
                },
            };
            let from = match resolve_format(args.from, path.as_deref(), &content) {
                Ok(format) => format,
                Err(error) => {
                    if !is_batch {
                        return Err(error);
                    }
                    failures.push((source_name, error));
                    if let Some(ref bar) = pb {
                        bar.inc(1);
                    }
                    continue;
                },
            };
            (
                from,
                parse_input(
                    input_for_format(&content, from),
                    from,
                    &config,
                    &source_name,
                    args.diagnostics,
                ),
            )
        };

        match parsed {
            Ok(_) => {
                if !is_batch {
                    println!("{source_name}: valid ({from:?})");
                }
                success_count += 1;
            },
            Err(e) => {
                if !is_batch {
                    return Err(e);
                }
                failures.push((source_name, e));
            },
        }
        if let Some(ref bar) = pb {
            bar.inc(1);
        }
    }

    if let Some(bar) = pb {
        bar.finish_and_clear();
    }

    if is_batch {
        let total = inputs.len();
        if failures.is_empty() {
            eprintln!("Validated {total} files: all valid.");
        } else {
            eprintln!(
                "Validated {total} files: {success_count} valid, {} invalid.",
                failures.len()
            );
            for (name, err) in &failures {
                eprintln!("  {name}: {err}");
            }
            return Err(failures.into_iter().next().unwrap().1);
        }
    }

    Ok(())
}

/// Print non-fatal diagnostics on stderr so conversion output on stdout stays
/// suitable for piping to another program or redirecting to an output file.
fn print_diagnostics(source_name: &str, diagnostics: &[mathema::Diagnostic], include_info: bool) {
    for diagnostic in diagnostics {
        if !include_info && diagnostic.kind == mathema::DiagnosticKind::Info {
            continue;
        }
        let severity = match diagnostic.kind {
            mathema::DiagnosticKind::Warning => "warning",
            mathema::DiagnosticKind::Info => "info",
            _ => "diagnostic",
        };
        if let Some(span) = diagnostic.span {
            eprintln!(
                "{source_name}: {severity}: {} (bytes {}..{})",
                diagnostic.message, span.start, span.end
            );
        } else {
            eprintln!("{source_name}: {severity}: {}", diagnostic.message);
        }
    }
}

#[cfg(feature = "render")]
fn run_render(args: RenderArgs) -> Result<(), CliError> {
    let mut config = make_config(args.lenient).with_ignore_color(args.ignore_color);
    if let Some(Budget(limit)) = args.max_output_bytes {
        config = config.with_max_output_bytes(limit);
    }
    #[cfg(feature = "raster")]
    if let Some(Budget(limit)) = args.max_pixels {
        config = config.with_max_pixels(limit.unwrap_or(usize::MAX));
    }
    let inputs = resolve_inputs(args.input, args.inline)?;
    validate_mtef_binary(args.mtef_binary, args.from, &inputs)?;
    let is_batch = inputs.len() > 1;

    if !args.scale.is_finite() || args.scale <= 0.0 {
        return Err(CliError::Render(
            "scale must be finite and greater than zero".into(),
        ));
    }
    let render_opts = mathema::RenderOptions::default()
        .with_font_size_px(args.font_size * args.scale)
        .with_fg_color(args.color.clone());
    let mut svg_opts = mathema::SvgOptions::new(render_opts.clone())
        .with_mode(args.svg_mode)
        .with_source_metadata(args.metadata.enabled());
    if let Some(title) = args.title {
        svg_opts = svg_opts.with_title(title);
    }
    if let Some(label) = args.aria_label {
        svg_opts = svg_opts.with_aria_label(label);
    }
    if let Some(prefix) = args.id_prefix {
        svg_opts = svg_opts
            .with_id_prefix(prefix)
            .map_err(CliError::from_render)?;
    }

    let output = output_path(args.output, is_batch)?;
    if is_batch {
        return run_render_batch(
            inputs,
            args.format,
            output,
            &config,
            &svg_opts,
            args.svg_mode,
            InputOptions {
                #[cfg(feature = "raster")]
                png_compression: args.png_compression,
                from: args.from,
                include_info: args.diagnostics,
                mtef_binary: args.mtef_binary,
            },
        );
    }

    // Single input. Check where the output goes before doing any work.
    let input = &inputs[0];
    let mut output = single_output_plan(input, output.as_deref(), format_extension(args.format))?;
    if args.format != Format::Svg {
        // Stdout, or an explicit terminal device such as `-o /dev/stdout`.
        let to_terminal = match &output {
            None => io::IsTerminal::is_terminal(&io::stdout()),
            Some(plan) => output_is_terminal(plan.shown(0)),
        };
        check_binary_stdout(args.format, to_terminal, args.force)?;
    }
    let source_name = input_source_name(input);
    let conv = if args.mtef_binary {
        let bytes = read_binary_input(input, &config)?;
        parse_binary_input(&bytes, &config, &source_name, args.diagnostics)?
    } else {
        let (content, path) = read_text_input(input, &config)?;
        let from = resolve_format(args.from, path.as_deref(), &content)?;
        parse_input(
            input_for_format(&content, from),
            from,
            &config,
            &source_name,
            args.diagnostics,
        )?
    };

    match args.format {
        Format::Svg => {
            let svg = if args.svg_mode == SvgMode::Text {
                if args.diagnostics {
                    let (svg, diagnostics) = conv
                        .to_svg_text_with_svg_options_and_diagnostics(&svg_opts)
                        .map_err(CliError::from_render)?;
                    print_diagnostics(&source_name, &diagnostics, true);
                    svg
                } else {
                    conv.to_svg_text_with_svg_options(&svg_opts)
                        .map_err(CliError::from_render)?
                }
            } else if args.diagnostics {
                let (svg, diagnostics) = conv
                    .to_svg_with_svg_options_and_diagnostics(&svg_opts)
                    .map_err(CliError::from_render)?;
                print_diagnostics(&source_name, &diagnostics, true);
                svg
            } else {
                conv.to_svg_with_svg_options(&svg_opts)
                    .map_err(CliError::from_render)?
            };
            write_output(svg.as_bytes(), output.take())?;
        },
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => {
            let bytes = render_raster(
                &conv,
                args.format,
                &render_opts,
                args.png_compression,
                &source_name,
                args.diagnostics,
            )?;
            write_output(&bytes, output.take())?;
        },
        _ => {
            return Err(CliError::Unsupported(format!(
                "render format: {:?}",
                args.format
            )));
        },
    }

    Ok(())
}

/// Parse the input and report its reader diagnostics for validation and rendering.
fn parse_input(
    input: &str,
    from: Format,
    config: &mathema::Config,
    source_name: &str,
    include_info: bool,
) -> Result<mathema::ConvertResult, CliError> {
    let parsed = parse_input_result(input, from, config, source_name)?;
    print_diagnostics(source_name, parsed.diagnostics(), include_info);
    Ok(parsed)
}

fn parse_input_result(
    input: &str,
    from: Format,
    config: &mathema::Config,
    source_name: &str,
) -> Result<mathema::ConvertResult, CliError> {
    let result = match from {
        Format::LaTeX => mathema::from_latex_with(input, config),
        Format::MathML => mathema::from_mathml_with(input, config),
        Format::Omml => mathema::from_omml_with(input, config),
        Format::Mtef => mathema::from_mtef_with(input, config),
        Format::UnicodeMath => mathema::from_unicode_math_with(input, config),
        _ => {
            return Err(CliError::Unsupported(format!(
                "{from:?} is not a parseable format"
            )));
        },
    };
    result.map_err(|e| CliError::from_mathema(e, input, source_name))
}

fn convert_text_input(
    input: &str,
    from: Format,
    to: Format,
    config: &mathema::Config,
    source_name: &str,
    output_options: ConversionOutputOptions,
) -> Result<(String, Vec<mathema::Diagnostic>), CliError> {
    if let Some(profile) = output_options.mathml_profile {
        let parsed = parse_input_result(input, from, config, source_name)?;
        let mut diagnostics = parsed.diagnostics().to_vec();
        let (output, writer_diagnostics) = parsed
            .to_mathml_with_options_and_diagnostics(&profile.options())
            .map_err(|e| CliError::from_mathema(e, input, source_name))?;
        diagnostics.extend(writer_diagnostics);
        return Ok((output, diagnostics));
    }
    if let Some(options) = output_options.omml_options {
        let parsed = parse_input_result(input, from, config, source_name)?;
        let mut diagnostics = parsed.diagnostics().to_vec();
        let (output, writer_diagnostics) = parsed
            .to_omml_with_options(&options)
            .map_err(|e| CliError::from_mathema(e, input, source_name))?;
        diagnostics.extend(writer_diagnostics);
        return Ok((output, diagnostics));
    }
    #[cfg(feature = "render")]
    if to == Format::Svg {
        return mathema::convert_with_config_and_svg_options_and_diagnostics(
            input,
            from,
            to,
            config,
            &output_options.svg_options(),
        )
        .map_err(|e| CliError::from_mathema(e, input, source_name));
    }
    mathema::convert_with_config_and_diagnostics(input, from, to, config)
        .map_err(|e| CliError::from_mathema(e, input, source_name))
}

/// Parse raw MTEF bytes for validation or rendering.
fn parse_binary_input(
    input: &[u8],
    config: &mathema::Config,
    source_name: &str,
    include_info: bool,
) -> Result<mathema::ConvertResult, CliError> {
    let parsed = mathema::from_mtef_bytes_with(input, config)
        .map_err(|e| CliError::from_mathema(e, "", source_name))?;
    print_diagnostics(source_name, parsed.diagnostics(), include_info);
    Ok(parsed)
}

/// Convert raw MTEF bytes through the same reusable conversion result used by
/// the library's parse-once API. Text output remains suitable for stdout and
/// piping, while `--mtef-binary` only changes how the source is read.
fn convert_binary_input(
    input: &[u8],
    to: Format,
    config: &mathema::Config,
    source_name: &str,
    output_options: ConversionOutputOptions,
) -> Result<(String, Vec<mathema::Diagnostic>), CliError> {
    let parsed = mathema::from_mtef_bytes_with(input, config)
        .map_err(|e| CliError::from_mathema(e, "", source_name))?;
    let mut diagnostics = parsed.diagnostics().to_vec();
    let (output, writer_diagnostics) = match to {
        Format::LaTeX => parsed
            .to_latex_with_diagnostics()
            .map_err(|e| CliError::from_mathema(e, "", source_name))?,
        Format::MathML => match output_options.mathml_profile {
            Some(profile) => parsed
                .to_mathml_with_options_and_diagnostics(&profile.options())
                .map_err(|e| CliError::from_mathema(e, "", source_name))?,
            None => parsed
                .to_mathml_with_diagnostics()
                .map_err(|e| CliError::from_mathema(e, "", source_name))?,
        },
        Format::Omml => match output_options.omml_options {
            Some(options) => parsed
                .to_omml_with_options(&options)
                .map_err(|e| CliError::from_mathema(e, "", source_name))?,
            None => parsed
                .to_omml_with_diagnostics()
                .map_err(|e| CliError::from_mathema(e, "", source_name))?,
        },
        Format::Mtef => parsed
            .to_mtef_with_diagnostics()
            .map_err(|e| CliError::from_mathema(e, "", source_name))?,
        Format::UnicodeMath => parsed
            .to_unicode_math_with_diagnostics()
            .map_err(|e| CliError::from_mathema(e, "", source_name))?,
        #[cfg(feature = "render")]
        Format::Svg => parsed
            .to_svg_with_svg_options_and_diagnostics(&output_options.svg_options())
            .map_err(|e| CliError::from_mathema(e, "", source_name))?,
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => {
            return Err(CliError::Unsupported(
                "raster formats produce binary output; use the render subcommand".into(),
            ));
        },
        _ => {
            return Err(CliError::Unsupported(format!(
                "{to:?} is not a text conversion target"
            )));
        },
    };
    diagnostics.extend(writer_diagnostics);
    Ok((output, diagnostics))
}

#[cfg(feature = "raster")]
fn render_raster(
    conv: &mathema::ConvertResult,
    format: Format,
    render: &mathema::RenderOptions,
    png_compression: mathema::PngCompression,
    source: &str,
    include_info: bool,
) -> Result<Vec<u8>, CliError> {
    let options = mathema::RasterOptions::default()
        .with_render(render.clone())
        .with_png_compression(png_compression);
    let (bytes, diagnostics) = if format == Format::Jpeg {
        conv.to_jpeg_with_options_and_diagnostics(&options.with_format(mathema::ImageFormat::Jpeg))
    } else {
        conv.to_png_with_options_and_diagnostics(&options.with_format(mathema::ImageFormat::Png))
    }
    .map_err(CliError::from_render)?;
    print_diagnostics(source, &diagnostics, include_info);
    Ok(bytes)
}

/// Write a rendering to its planned output, or to stdout.
#[cfg(feature = "render")]
fn write_output(bytes: &[u8], output: Option<output::Plan>) -> Result<(), CliError> {
    match output {
        Some(mut plan) => {
            plan.stage(0, bytes)?;
            plan.commit()?;
        },
        None => {
            io::stdout()
                .write_all(bytes)
                .map_err(|e| CliError::Io(e.to_string()))?;
        },
    }
    Ok(())
}

#[cfg(feature = "render")]
fn run_render_batch(
    inputs: Vec<Input>,
    render_format: Format,
    output: Option<PathBuf>,
    config: &mathema::Config,
    svg_opts: &mathema::SvgOptions,
    svg_mode: SvgMode,
    input_options: InputOptions,
) -> Result<(), CliError> {
    let ext = format_extension(render_format);
    // Every destination must be a regular file or absent, so no image can
    // reach a terminal; outputs are moved into place only once all rendered.
    let mut plan = batch_output_plan(&inputs, output.as_deref(), ext)?;
    if let Some(dir) = output.as_deref() {
        plan.create_dir(dir)?;
    }

    let total = inputs.len() as u64;
    let pb = ProgressBar::new(total);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{spinner:.green} [{bar:40.cyan/blue}] {pos}/{len} {msg}")
            .expect("valid template")
            .progress_chars("#>-"),
    );

    let mut failures: Vec<(String, CliError)> = Vec::new();
    let mut success_count: u64 = 0;

    for (index, input) in inputs.iter().enumerate() {
        let path = match input {
            Input::File(p) => p,
            _ => unreachable!("batch mode only has File inputs"),
        };
        pb.set_message(path.display().to_string());
        let source_name = path.display().to_string();
        let conv = if input_options.mtef_binary {
            match read_binary_input(input, config) {
                Ok(bytes) => {
                    parse_binary_input(&bytes, config, &source_name, input_options.include_info)
                },
                Err(error) => Err(error),
            }
        } else {
            match read_file(path, config) {
                Ok(content) => match resolve_format(input_options.from, Some(path), &content) {
                    Ok(fmt) => parse_input(
                        input_for_format(&content, fmt),
                        fmt,
                        config,
                        &source_name,
                        input_options.include_info,
                    ),
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            }
        };
        let conv = match conv {
            Ok(c) => c,
            Err(e) => {
                failures.push((source_name, e));
                pb.inc(1);
                continue;
            },
        };

        let rendered = match render_format {
            Format::Svg => {
                let svg = if svg_mode == SvgMode::Text {
                    if input_options.include_info {
                        conv.to_svg_text_with_svg_options_and_diagnostics(svg_opts)
                            .map_err(CliError::from_render)
                            .map(|(svg, diagnostics)| {
                                print_diagnostics(&source_name, &diagnostics, true);
                                svg
                            })
                    } else {
                        conv.to_svg_text_with_svg_options(svg_opts)
                            .map_err(CliError::from_render)
                    }
                } else if input_options.include_info {
                    conv.to_svg_with_svg_options_and_diagnostics(svg_opts)
                        .map_err(CliError::from_render)
                        .map(|(svg, diagnostics)| {
                            print_diagnostics(&source_name, &diagnostics, true);
                            svg
                        })
                } else {
                    conv.to_svg_with_svg_options(svg_opts)
                        .map_err(CliError::from_render)
                };
                svg.map(String::into_bytes)
            },
            #[cfg(feature = "raster")]
            _ => render_raster(
                &conv,
                render_format,
                &svg_opts.render,
                input_options.png_compression,
                &source_name,
                input_options.include_info,
            ),
            #[cfg(not(feature = "raster"))]
            _ => Err(CliError::Unsupported(format!(
                "{render_format:?} requires the 'raster' feature"
            ))),
        };

        let write_result = rendered.and_then(|bytes| plan.stage(index, &bytes));
        match write_result {
            Ok(()) => success_count += 1,
            Err(e) => failures.push((source_name, e)),
        }
        pb.inc(1);
    }

    pb.finish_and_clear();
    finish_batch(plan, inputs.len(), success_count, failures, "Rendered")
}

/// Commit a batch whose every input converted, or report the failures and
/// write nothing.
fn finish_batch(
    plan: output::Plan,
    total: usize,
    success_count: u64,
    failures: Vec<(String, CliError)>,
    verb: &str,
) -> Result<(), CliError> {
    if failures.is_empty() {
        plan.commit()?;
        eprintln!("{verb} {total} files successfully.");
        return Ok(());
    }
    drop(plan);
    eprintln!(
        "Processed {total} files: {success_count} succeeded, {} failed; no output was written.",
        failures.len()
    );
    for (name, err) in &failures {
        eprintln!("  {name}: {err}");
    }
    Err(failures.into_iter().next().unwrap().1)
}

// --- Helpers ---

/// Prepare input for a reader without discarding a LaTeX control-space token.
///
/// `str::trim` is still appropriate for XML and linear binary/text formats,
/// where surrounding whitespace is framing. In LaTeX, however, a trailing
/// backslash followed by a space is an explicit `\ ` spacing command, so the
/// original source must reach the reader unchanged.
fn input_for_format(content: &str, format: Format) -> &str {
    match format {
        Format::LaTeX => content,
        _ => content.trim(),
    }
}

/// Resolve input format: use explicit --from, or auto-detect, or fail.
fn resolve_format(
    explicit: Option<Format>,
    path: Option<&Path>,
    content: &str,
) -> Result<Format, CliError> {
    if let Some(fmt) = explicit {
        return Ok(fmt);
    }
    detect::detect_format(path, content).ok_or_else(|| CliError::DetectionFailed {
        path: path
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<stdin>".into()),
    })
}

/// Build a `mathema::Config` from CLI flags.
fn make_config(lenient: bool) -> mathema::Config {
    let mut config = mathema::Config::default();
    config.strictness = if lenient {
        mathema::Strictness::Lenient
    } else {
        mathema::Strictness::Strict
    };
    config
}

/// Read content from a file path, enforcing the configured byte limit while
/// the file is being read.
fn read_file(path: &Path, config: &mathema::Config) -> Result<String, CliError> {
    let file = std::fs::File::open(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            CliError::FileNotFound(path.display().to_string())
        } else {
            CliError::Io(format!("{}: {e}", path.display()))
        }
    })?;
    let bytes = read_limited(file, config)?;
    String::from_utf8(bytes).map_err(|_| {
        CliError::Io(format!(
            "{}: stream did not contain valid UTF-8",
            path.display()
        ))
    })
}

/// Read a text input and retain its path for format detection and diagnostics.
fn read_text_input(
    input: &Input,
    config: &mathema::Config,
) -> Result<(String, Option<PathBuf>), CliError> {
    match input {
        Input::Stdin => Ok((read_stdin(config)?, None)),
        Input::Inline(s) => Ok((s.clone(), None)),
        Input::File(path) => Ok((read_file(path, config)?, Some(path.clone()))),
    }
}

/// Read raw binary MTEF input from a file or stdin.
fn read_binary_input(input: &Input, config: &mathema::Config) -> Result<Vec<u8>, CliError> {
    match input {
        Input::Stdin => read_stdin_bytes(config),
        Input::File(path) => read_file_bytes(path, config),
        Input::Inline(_) => Err(CliError::Unsupported(
            "--mtef-binary accepts a file path or stdin, not an inline expression".into(),
        )),
    }
}

fn read_file_bytes(path: &Path, config: &mathema::Config) -> Result<Vec<u8>, CliError> {
    let file = std::fs::File::open(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            CliError::FileNotFound(path.display().to_string())
        } else {
            CliError::Io(format!("{}: {e}", path.display()))
        }
    })?;
    read_limited(file, config)
}

fn read_limited<R: io::Read>(reader: R, config: &mathema::Config) -> Result<Vec<u8>, CliError> {
    let mut bytes = Vec::new();
    if let Some(limit) = config.max_input_bytes
        && limit < usize::MAX
    {
        let mut limited = reader.take((limit as u64).saturating_add(1));
        limited
            .read_to_end(&mut bytes)
            .map_err(|e| CliError::Io(e.to_string()))?;
        if bytes.len() > limit {
            return Err(input_too_large(bytes.len(), limit));
        }
        return Ok(bytes);
    }
    let mut reader = reader;
    reader
        .read_to_end(&mut bytes)
        .map_err(|e| CliError::Io(e.to_string()))?;
    Ok(bytes)
}

/// Read text content from stdin, enforcing the configured byte limit while it
/// is being read.
fn read_stdin(config: &mathema::Config) -> Result<String, CliError> {
    let bytes = read_limited(io::stdin(), config)?;
    String::from_utf8(bytes)
        .map_err(|_| CliError::Io("stdin: stream did not contain valid UTF-8".into()))
}

/// Read arbitrary bytes from stdin without attempting UTF-8 decoding.
fn read_stdin_bytes(config: &mathema::Config) -> Result<Vec<u8>, CliError> {
    read_limited(io::stdin(), config)
}

fn input_too_large(size: usize, limit: usize) -> CliError {
    CliError::Conversion(format!(
        "input size {size} bytes exceeds configured limit of {limit} bytes"
    ))
}

fn input_source_name(input: &Input) -> String {
    match input {
        Input::Stdin => "<stdin>".into(),
        Input::Inline(_) => "<inline>".into(),
        Input::File(path) => path.display().to_string(),
    }
}

fn validate_mtef_binary(
    enabled: bool,
    from: Option<Format>,
    inputs: &[Input],
) -> Result<(), CliError> {
    if !enabled {
        return Ok(());
    }
    if let Some(from) = from
        && from != Format::Mtef
    {
        return Err(CliError::Unsupported(
            "--mtef-binary cannot be combined with a non-MTEF --from format".into(),
        ));
    }
    if inputs.iter().any(|input| matches!(input, Input::Inline(_))) {
        return Err(CliError::Unsupported(
            "--mtef-binary accepts a file path or stdin, not an inline expression".into(),
        ));
    }
    Ok(())
}

fn validate_omml_dialect(dialect: Option<OmmlDialect>, target: Format) -> Result<(), CliError> {
    if dialect.is_some() && target != Format::Omml {
        return Err(CliError::Unsupported(
            "--omml-dialect requires --to omml".into(),
        ));
    }
    Ok(())
}

fn validate_mathml_profile(
    profile: Option<MathmlProfileArg>,
    target: Format,
) -> Result<(), CliError> {
    if profile.is_some() && target != Format::MathML {
        return Err(CliError::Unsupported(
            "--mathml-profile requires --to mathml".into(),
        ));
    }
    Ok(())
}

#[cfg(feature = "render")]
fn validate_svg_mode(mode: SvgMode, target: Format) -> Result<(), CliError> {
    if mode == SvgMode::Text && target != Format::Svg {
        return Err(CliError::Unsupported("--svg-mode requires --to svg".into()));
    }
    Ok(())
}

/// The plan for a single input's output, or `None` for stdout.
///
/// `-o <dir>` (an existing directory, or a path ending in a separator) writes
/// `<dir>/<stem>.<ext>`, named after the input file, or `formula.<ext>` for an
/// expression or stdin. The output is checked as [`output::Plan`] describes;
/// it may be an existing FIFO or device, which is written in place.
fn single_output_plan(
    input: &Input,
    output: Option<&Path>,
    ext: &str,
) -> Result<Option<output::Plan>, CliError> {
    let Some(output) = output else {
        return Ok(None);
    };
    let source = match input {
        Input::File(path) => Some(path.as_path()),
        Input::Stdin | Input::Inline(_) => None,
    };
    let target = if output.is_dir() || ends_with_separator(output) {
        output.join(output_file_name(source, ext))
    } else {
        output.to_owned()
    };
    let sources = output::Sources {
        files: source.into_iter().collect(),
        stdin: matches!(input, Input::Stdin)
            .then(output::stdin_identity)
            .flatten(),
    };
    let mut plan = output::Plan::new(&sources, &[], std::slice::from_ref(&target), true)?;
    if ends_with_separator(output) {
        plan.create_dir(output)?;
    }
    Ok(Some(plan))
}

fn ends_with_separator(path: &Path) -> bool {
    path.as_os_str()
        .to_string_lossy()
        .ends_with(std::path::is_separator)
}

/// Whether an explicit output path is a terminal device (`/dev/stdout`,
/// `/dev/tty`). A regular file or a path that does not exist is not. Only a
/// character device is opened to ask: opening a FIFO here would take the
/// reader that is waiting for the image.
#[cfg(feature = "render")]
fn output_is_terminal(path: &Path) -> bool {
    #[cfg(unix)]
    let is_device = {
        use std::os::unix::fs::FileTypeExt as _;
        std::fs::metadata(path).is_ok_and(|meta| meta.file_type().is_char_device())
    };
    #[cfg(not(unix))]
    let is_device = std::fs::metadata(path).is_ok_and(|meta| !meta.is_file() && !meta.is_dir());
    is_device
        && std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .is_ok_and(|file| io::IsTerminal::is_terminal(&file))
}

/// Refuse to write image bytes to a terminal unless `--force` is given.
#[cfg(feature = "render")]
fn check_binary_stdout(
    format: Format,
    stdout_is_terminal: bool,
    force: bool,
) -> Result<(), CliError> {
    if stdout_is_terminal && !force {
        return Err(CliError::Unsupported(format!(
            "refusing to write {} data to a terminal: pass -o <file>, redirect stdout, or pass --force",
            format_extension(format).to_ascii_uppercase()
        )));
    }
    Ok(())
}

/// Plan the output file of every batch input before anything is written.
///
/// With `-o <dir>` each output is `<dir>/<stem>.<ext>`; without it the output
/// sits next to its input with the new extension. A plan in which an output
/// is one of the inputs (`a.tex` converted to LaTeX in place, or `a.tex` and
/// `a.mml` converted to MathML) or two inputs share an output (`a/x.tex` and
/// `b/x.tex` with `-o out`) is refused as a whole; see [`output`].
fn batch_output_plan(
    inputs: &[Input],
    output: Option<&Path>,
    ext: &str,
) -> Result<output::Plan, CliError> {
    let sources: Vec<&Path> = inputs
        .iter()
        .map(|input| match input {
            Input::File(path) => path.as_path(),
            _ => unreachable!("batch mode only has File inputs"),
        })
        .collect();
    let targets: Vec<PathBuf> = sources
        .iter()
        .map(|source| match output {
            Some(dir) => dir.join(output_file_name(Some(source), ext)),
            None => source.with_extension(ext),
        })
        .collect();

    output::Plan::new(
        &output::Sources {
            files: sources.clone(),
            stdin: None,
        },
        &sources,
        &targets,
        false,
    )
}

/// The file name an input's output gets inside an output directory.
fn output_file_name(source: Option<&Path>, ext: &str) -> String {
    let stem = source
        .and_then(Path::file_stem)
        .map_or_else(|| "formula".into(), |stem| stem.to_string_lossy());
    format!("{stem}.{ext}")
}

/// Determine output extension for a given format.
fn format_extension(fmt: Format) -> &'static str {
    match fmt {
        Format::LaTeX => "tex",
        Format::MathML => "mml",
        Format::Omml => "omml",
        Format::Mtef => "mtef",
        Format::UnicodeMath => "um",
        #[cfg(feature = "render")]
        Format::Svg => "svg",
        #[cfg(feature = "raster")]
        Format::Png => "png",
        #[cfg(feature = "raster")]
        Format::Jpeg => "jpeg",
        // `Format` is `#[non_exhaustive]`; default extension for any new format.
        _ => "txt",
    }
}

/// A single input item — either an inline expression or a file path.
enum Input {
    Stdin,
    Inline(String),
    File(PathBuf),
}

#[cfg(feature = "render")]
#[derive(Clone, Copy)]
struct InputOptions {
    /// How a batch of PNG images is compressed.
    #[cfg(feature = "raster")]
    png_compression: mathema::PngCompression,
    from: Option<Format>,
    include_info: bool,
    mtef_binary: bool,
}

#[derive(Clone, Copy)]
struct ConvertOptions {
    from: Option<Format>,
    to: Format,
    include_info: bool,
    mtef_binary: bool,
    omml_options: Option<mathema::OmmlOptions>,
    mathml_profile: Option<MathmlProfileArg>,
    #[cfg(feature = "render")]
    svg_mode: SvgMode,
    #[cfg(feature = "render")]
    source_metadata: Option<bool>,
}

#[derive(Clone, Copy)]
struct ConversionOutputOptions {
    omml_options: Option<mathema::OmmlOptions>,
    mathml_profile: Option<MathmlProfileArg>,
    #[cfg(feature = "render")]
    svg_mode: SvgMode,
    #[cfg(feature = "render")]
    source_metadata: Option<bool>,
}

#[cfg(feature = "render")]
impl ConversionOutputOptions {
    fn svg_options(self) -> mathema::SvgOptions {
        mathema::SvgOptions::default()
            .with_mode(self.svg_mode)
            .with_source_metadata(self.source_metadata)
    }
}

impl ConvertOptions {
    fn output_options(self) -> ConversionOutputOptions {
        ConversionOutputOptions {
            omml_options: self.omml_options,
            mathml_profile: self.mathml_profile,
            #[cfg(feature = "render")]
            svg_mode: self.svg_mode,
            #[cfg(feature = "render")]
            source_metadata: self.source_metadata,
        }
    }
}

/// The `-o` path, with `-` meaning stdout as if `-o` were omitted. A batch
/// writes one file per input, so it cannot write to stdout.
fn output_path(output: Option<PathBuf>, is_batch: bool) -> Result<Option<PathBuf>, CliError> {
    match output {
        Some(path) if path.as_os_str() == "-" => {
            if is_batch {
                Err(CliError::Unsupported(
                    "-o - writes to stdout, which takes a single input; give a directory for a batch"
                        .into(),
                ))
            } else {
                Ok(None)
            }
        },
        output => Ok(output),
    }
}

/// Resolve the `input` positional args into a list of `Input` items.
///
/// A lone `-` is stdin, as are no arguments at all; `--inline -` reads it as
/// an expression.
/// A single argument is a file when one of that name exists. Otherwise it is
/// an expression, unless it looks like a path (see [`looks_like_path`]): a
/// mistyped file name is reported rather than converted as text. `--inline`
/// always reads the argument as an expression.
fn resolve_inputs(input: Vec<String>, inline: bool) -> Result<Vec<Input>, CliError> {
    if inline {
        let mut input = input.into_iter();
        return match (input.next(), input.next()) {
            (Some(expression), None) => Ok(vec![Input::Inline(expression)]),
            (None, _) => Err(CliError::Unsupported(
                "--inline needs an expression argument".into(),
            )),
            (Some(_), Some(_)) => Err(CliError::Unsupported(
                "--inline takes a single expression; quote it if it contains spaces".into(),
            )),
        };
    }
    if input.is_empty() || input == ["-"] {
        return Ok(vec![Input::Stdin]);
    }
    if input.iter().any(|arg| arg == "-") {
        return Err(CliError::Unsupported(
            "`-` (stdin) cannot be combined with other inputs".into(),
        ));
    }
    if input.len() == 1 {
        let s = &input[0];
        let path = Path::new(s);
        if path.exists() {
            return Ok(vec![Input::File(path.to_owned())]);
        }
        if looks_like_path(s) {
            return Err(CliError::NoSuchInput(s.clone()));
        }
        // Not a file — treat as inline expression
        return Ok(vec![Input::Inline(s.clone())]);
    }
    // Multiple args: all must be files
    let mut items = Vec::with_capacity(input.len());
    for s in &input {
        let path = PathBuf::from(s);
        if !path.exists() {
            return Err(CliError::FileNotFound(s.clone()));
        }
        items.push(Input::File(path));
    }
    Ok(items)
}

/// Whether an argument that names no existing file was meant as a path: it
/// starts with `./`, `../` or `~/`, has an input or output file extension, is
/// an absolute path of at least two components (`/data/eq`), or has no white
/// space and sits in a directory that exists. Expressions such as `x^2`,
/// `1/2`, `/x` and `\frac{a}{b}` do not.
fn looks_like_path(arg: &str) -> bool {
    if arg.trim().is_empty() {
        return false;
    }
    let path = Path::new(arg);
    let relative_prefix = ["./", "../", "~/"]
        .iter()
        .any(|prefix| arg.starts_with(prefix))
        || (cfg!(windows) && [".\\", "..\\"].iter().any(|prefix| arg.starts_with(prefix)));
    let file_extension = detect::detect_from_extension(path).is_some()
        || path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ["xml", "bin", "txt", "ltx", "svg", "png", "jpg", "jpeg"]
                    .iter()
                    .any(|known| ext.eq_ignore_ascii_case(known))
            });
    let absolute = path.is_absolute() && path.components().count() > 2;
    let in_existing_dir = !arg.chars().any(char::is_whitespace)
        && path.parent().is_some_and(|parent| {
            !parent.as_os_str().is_empty() && parent.parent().is_some() && parent.is_dir()
        });
    relative_prefix || file_extension || absolute || in_existing_dir
}

#[cfg(test)]
mod tests {
    use super::{input_for_format, looks_like_path};
    use mathema::Format;

    #[test]
    fn expressions_do_not_look_like_paths() {
        for expression in [
            "x^2",
            "1/2",
            r"\frac{a}{b}",
            "a/b",
            "x + y",
            "/x",
            "sin.x",
            "",
        ] {
            assert!(!looks_like_path(expression), "{expression}");
        }
    }

    #[test]
    fn file_names_look_like_paths() {
        for path in [
            "missing.tex",
            "eq.MML",
            "dir/missing.omml",
            "./x",
            "../x",
            "~/x",
            "/missing.bin",
            "./no such file.tex",
            "no such file.tex",
            "/no/such/file",
        ] {
            assert!(looks_like_path(path), "{path}");
        }
        let dir = std::env::temp_dir().join("x");
        assert!(looks_like_path(dir.to_str().unwrap()));
    }

    #[cfg(feature = "render")]
    #[test]
    fn image_bytes_are_refused_on_a_terminal_unless_forced() {
        let format = Format::Svg;
        assert!(super::check_binary_stdout(format, true, false).is_err());
        assert!(super::check_binary_stdout(format, true, true).is_ok());
        assert!(super::check_binary_stdout(format, false, false).is_ok());
    }

    #[test]
    fn only_latex_keeps_reader_input_whitespace() {
        let input = "  x\\ \n";
        assert_eq!(input_for_format(input, Format::LaTeX), input);
        assert_eq!(input_for_format(input, Format::MathML), "x\\");
    }
}
