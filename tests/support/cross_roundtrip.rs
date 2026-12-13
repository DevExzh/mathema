//! Round trips through every writable format, many times over: the check of
//! `fuzz_cross_roundtrip` and of `tests/cross_roundtrip.rs`.
//!
//! LaTeX is converted to a format and back, or to a format and then from it to
//! itself, up to [`TRIPS`] times with [`mathema::convert_with`], the path of
//! [`mathema::convert`] (which refuses a tree too deep before it normalizes).
//! The outputs must reach a fixed point by the trip [`Route::settles_by`] sets,
//! must not cycle, and must not grow on every trip. The input's first
//! conversion may only fail where it is refused: unread, beyond a limit, or
//! not representable in the format. A later one may only fail where what was
//! written from a large first read is over a size limit that what was read is
//! not (the input bytes, the nodes): that refuses the input too, unless the
//! outputs grew on every trip until then, which is a fault.

use mathema::{Config, Error, Format, Strictness, convert_with, from_latex_with};

#[path = "limits.rs"]
mod limits;

/// How many trips a route makes at most.
pub const TRIPS: usize = 5;

/// A route of trips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// LaTeX → `format` → LaTeX, the LaTeX compared.
    Via(Format),
    /// `format` → `format`, from the input's conversion to `format`.
    Within(Format),
}

/// Every route.
pub const ROUTES: [Route; 7] = [
    Route::Via(Format::MathML),
    Route::Via(Format::Omml),
    Route::Via(Format::Mtef),
    Route::Via(Format::UnicodeMath),
    Route::Within(Format::MathML),
    Route::Within(Format::Omml),
    Route::Within(Format::Mtef),
];

impl Route {
    /// The trip by which the output of this route is a fixed point: the
    /// first trip whose output is that of the trip before.
    ///
    /// Measured on main 6aebee23 over the 39,301 inputs of the
    /// `fuzz_latex_roundtrip` corpus (up to 1 KiB, strict and lenient): every
    /// route settles, none later than set here, inputs with U+2061 FUNCTION
    /// APPLICATION no later than the others.
    ///
    /// [`Route::Via`] settles at trip 2 when the LaTeX written first is read
    /// back as it was written. It settles at trip 3 when that first LaTeX is
    /// itself lossy in the format, and is then read as a different tree:
    /// - MathML (half of the corpus): an undefined command, `\C`, is written
    ///   `\mathord{\text{\textbackslash{}C}}`, which MathML keeps as text only
    ///   (`\text{\textbackslash{}C}`).
    /// - OMML: a function name LaTeX does not know as one, `\erf`, is written
    ///   `\mathrm{erf}`, which OMML reads back as three upright letters.
    /// - MTEF: `'^\int` gives `{}^{\prime\int}` and then
    ///   `{}^{\prime\int\nolimits}`; numbers apart only by a tab,
    ///   `01111.1<tab>0101.1`, are joined and split again elsewhere.
    /// - UnicodeMath: `\char2` gives `\text{}` and then `{}`.
    ///
    /// [`Route::Within`] settles at trip 1 when the first conversion is
    /// stable, and at trip 2 when reading it back drops something it wrote:
    /// MathML `\lime\lime` or `T\color{}AX`, OMML `\d\d` or `\qquad~`, MTEF
    /// `\gray` or `G\atop`.
    pub fn settles_by(self) -> usize {
        match self {
            Self::Via(_) => 3,
            Self::Within(_) => 2,
        }
    }
}

/// The outputs of a route, and the error that ended the trips early, if one
/// did.
#[derive(Debug)]
pub struct Trace {
    /// What trip `i` gave at index `i`; at index 0, what the trips start from:
    /// the input for [`Route::Via`], its first conversion for
    /// [`Route::Within`]. The trips stop at the first output that is the one
    /// before: every output after it would be the same.
    pub outputs: Vec<String>,
    /// The trip whose conversion failed, and its error.
    pub failure: Option<(usize, String)>,
}

/// Only the first conversion may refuse the original LaTeX. A writer
/// failing on readable input is a fault unless it hit a documented limit
/// or the target format cannot represent the construct.
pub fn refused(input: &str, format: Format, config: &Config, error: &Error) -> bool {
    match error {
        Error::LatexParse { .. } | Error::InputTooLarge { .. } => {
            from_latex_with(input, config).is_err()
        },
        Error::LimitExceeded { .. } | Error::OutputLimit { .. } => true,
        // Unsupported also carries internal errors, including invalid MathML
        // UTF-8. Only MTEF has known representation refusals on these routes.
        Error::Unsupported(message) if format == Format::Mtef => {
            mtef_cannot_represent(message, config.strictness)
        },
        _ => false,
    }
}

/// MTEF 5 has one-byte matrix dimensions and 16-bit character codes.
/// Lenient writing substitutes unencodable characters, including controls.
fn mtef_cannot_represent(message: &str, strictness: Strictness) -> bool {
    if message.starts_with("an MTEF matrix has at most 255 rows and 255 columns; this array has ") {
        return true;
    }
    if strictness != Strictness::Strict {
        return false;
    }
    (message.starts_with("the control character U+")
        && message.ends_with(" cannot be written in MTEF"))
        || (message.starts_with("character U+")
            && message.contains(" cannot be written in MTEF, whose character values have 16 bits"))
}

/// Make the trips of `route` from LaTeX `input`; `None` when the input is
/// [`refused`], or a later conversion of a large input is over a size limit
/// (`limits::over_size_limit`) without the outputs growing on every trip
/// until then. Any other error of the first conversion is a failure of trip
/// 0. A size limit after growth on every trip past [`Route::settles_by`]
/// ends the trips, without a failure: [`fault`] reports the growth.
pub fn trips(input: &str, route: Route, config: &Config) -> Option<Trace> {
    let (format, first) = match route {
        Route::Via(format) => (format, input.to_owned()),
        Route::Within(format) => match convert_with(input, Format::LaTeX, format, config) {
            Ok(first) => (format, first),
            Err(error) if refused(input, format, config, &error) => return None,
            Err(error) => {
                return Some(Trace {
                    outputs: vec![input.to_owned()],
                    failure: Some((0, error.to_string())),
                });
            },
        },
    };
    let mut outputs = Vec::with_capacity(TRIPS + 1);
    outputs.push(first);
    let mut failure = None;
    for trip in 1..=TRIPS {
        let last = &outputs[trip - 1];
        let next = match route {
            Route::Via(_) => match convert_with(last, Format::LaTeX, format, config) {
                Ok(text) => convert_with(&text, format, Format::LaTeX, config),
                Err(error) if trip == 1 && refused(input, format, config, &error) => return None,
                Err(error) => Err(error),
            },
            Route::Within(_) => convert_with(last, format, format, config),
        };
        match next {
            Ok(next) => {
                let settled = next == *last;
                outputs.push(next);
                if settled {
                    break;
                }
            },
            // A route may change its output until the trip it settles by:
            // a size limit is growth only after that.
            Err(error)
                if limits::is_size_error(&error)
                    && outputs.len() > route.settles_by()
                    && grows(&outputs) =>
            {
                break;
            },
            Err(error) if limits::over_size_limit(&error, first_nodes(input, config), config) => {
                return None;
            },
            Err(error) => {
                failure = Some((trip, error.to_string()));
                break;
            },
        }
    }
    Some(Trace { outputs, failure })
}

/// How many nodes reading LaTeX `input` gives, or none when it is refused.
fn first_nodes(input: &str, config: &Config) -> usize {
    from_latex_with(input, config).map_or(0, |read| read.compact_expr().arena.node_count())
}

/// Whether the outputs of the trips grow: from the first trip on, each is
/// longer than the one before, over two trips at least.
pub fn grows(outputs: &[String]) -> bool {
    outputs.len() > 2
        && outputs[1..]
            .windows(2)
            .all(|pair| pair[1].len() > pair[0].len())
}

/// The first trip whose output is that of the trip before, or `None` when no
/// output repeats the one before it.
pub fn settled_at(outputs: &[String]) -> Option<usize> {
    outputs
        .windows(2)
        .position(|pair| pair[0] == pair[1])
        .map(|i| i + 1)
}

/// What is wrong with the trips of `route`, if anything.
pub fn fault(route: Route, trace: &Trace) -> Option<String> {
    let outputs = &trace.outputs;
    if trace.failure.is_some() {
        return Some("an output is not converted again".to_owned());
    }
    let settled = settled_at(outputs);
    // Growth: longer on every trip from the first to the last.
    if settled.is_none() && grows(outputs) {
        return Some("the output grows on every trip".to_owned());
    }
    // A cycle: an output that comes back after another.
    for (i, output) in outputs.iter().enumerate() {
        if let Some(j) = outputs[i + 1..].iter().position(|o| o == output)
            && j > 0
        {
            return Some(format!("the outputs cycle with period {}", j + 1));
        }
    }
    let by = route.settles_by();
    if settled.is_none_or(|at| at > by) {
        return Some(format!("the output does not settle by trip {by}"));
    }
    None
}

/// Check the trips of `route` from LaTeX `input`: `Err` says what is wrong.
pub fn check(input: &str, route: Route, config: &Config) -> Result<(), String> {
    let Some(trace) = trips(input, route, config) else {
        return Ok(());
    };
    let Some(fault) = fault(route, &trace) else {
        return Ok(());
    };
    let mut text = format!("{fault}\nroute {route:?}\ninput: {input:?}");
    for (i, output) in trace.outputs.iter().enumerate() {
        text.push_str(&format!("\ntrip {i}: ({} bytes) {output:?}", output.len()));
    }
    if let Some((trip, error)) = &trace.failure {
        text.push_str(&format!("\ntrip {trip} failed: {error}"));
    }
    Err(text)
}

/// The configuration for `input`: `strict`, or lenient where `strict` refuses
/// it.
pub fn config_for(input: &str, strict: Config) -> Config {
    if from_latex_with(input, &strict).is_ok() {
        strict
    } else {
        strict.with_strictness(Strictness::Lenient)
    }
}

/// Check every route from LaTeX `input`, read with `strict` or else
/// leniently ([`config_for`]).
pub fn check_all(input: &str, strict: Config) -> Result<(), String> {
    let config = config_for(input, strict);
    ROUTES
        .iter()
        .try_for_each(|&route| check(input, route, &config))
}
