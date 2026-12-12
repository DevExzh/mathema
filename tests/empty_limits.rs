//! Empty limits of large operators.
//!
//! TeX sets a limit that is present, even an empty one: its test is
//! `math_type(subscr) = empty`, and neither `_{}` nor `_{\kern0pt}` is
//! empty. `\sum_{}x` puts an empty box under the sum, with the limit's
//! spacing, so it is 7pt deeper than `\sum x` in display style. A limit
//! without ink or spacing (`_{\kern0pt}`, `_{\mkern0mu}`, `_{\phantom{}}`,
//! `_{\textcolor{red}{}}`, …) makes the same box as `_{}`. KaTeX agrees.
//! Mathema reads such a limit as the empty group, keeps it, writes it `{}`
//! and lays it out as TeX does.

use mathema::ast::normalize::{normalize_compact_expr, normalize_expr};
use mathema::reader::{Reader, latex::LatexReader, omml::OmmlReader};
use mathema::writer::{Writer, latex::LatexWriter};
use mathema::{Config, Format, convert};

/// Display style, operator, placement, limits, pdfTeX and XeTeX boxes.
type TexRow = (
    bool,
    &'static str,
    &'static str,
    &'static str,
    [f64; 3],
    [f64; 3],
);

/// Display style, operator, placement, and KaTeX's struts without and with
/// `_{}`.
type KatexRow = (
    bool,
    &'static str,
    &'static str,
    Option<([f64; 2], [f64; 2])>,
);

/// pdfTeX and XeTeX (`unicode-math`, Latin Modern Math) boxes of
/// `op mod lim x` at 10pt: display style or not, the operator, the placement
/// (`\limits`, `\nolimits`, `\displaylimits` or none), the limits, and
/// `[width, height, depth]` in pt from pdfTeX, then from XeTeX. In both,
/// each limit of `EMPTY_LIMITS` makes the box of `_{}` for every operator,
/// placement and style, and `_{}` makes another box than no limit.
#[rustfmt::skip]
const TEX: &[TexRow] = &[
    (true, r"\int", r"", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\int", r"", "_{}", [13.437, 13.611, 9.111], [11.967, 13.610, 10.010]),
    (true, r"\int", r"", "^{}", [17.882, 13.611, 8.611], [17.877, 13.610, 8.610]),
    (true, r"\int", r"", "_{}^{}", [17.882, 13.611, 9.111], [17.877, 13.610, 10.010]),
    (true, r"\int", r"\limits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\int", r"\limits", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\int", r"\limits", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\int", r"\limits", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\int", r"\nolimits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\int", r"\nolimits", "_{}", [13.437, 13.611, 9.111], [11.967, 13.610, 10.010]),
    (true, r"\int", r"\nolimits", "^{}", [17.882, 13.611, 8.611], [17.877, 13.610, 8.610]),
    (true, r"\int", r"\nolimits", "_{}^{}", [17.882, 13.611, 9.111], [17.877, 13.610, 10.010]),
    (true, r"\int", r"\displaylimits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\int", r"\displaylimits", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\int", r"\displaylimits", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\int", r"\displaylimits", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\intop", r"", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\intop", r"", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\intop", r"", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\intop", r"", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\intop", r"\limits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\intop", r"\limits", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\intop", r"\limits", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\intop", r"\limits", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\intop", r"\nolimits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\intop", r"\nolimits", "_{}", [13.437, 13.611, 9.111], [11.967, 13.610, 10.010]),
    (true, r"\intop", r"\nolimits", "^{}", [17.882, 13.611, 8.611], [17.877, 13.610, 8.610]),
    (true, r"\intop", r"\nolimits", "_{}^{}", [17.882, 13.611, 9.111], [17.877, 13.610, 10.010]),
    (true, r"\intop", r"\displaylimits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\intop", r"\displaylimits", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\intop", r"\displaylimits", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\intop", r"\displaylimits", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\oint", r"", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\oint", r"", "_{}", [13.437, 13.611, 9.111], [11.967, 13.610, 10.010]),
    (true, r"\oint", r"", "^{}", [17.882, 13.611, 8.611], [17.877, 13.610, 8.610]),
    (true, r"\oint", r"", "_{}^{}", [17.882, 13.611, 9.111], [17.877, 13.610, 10.010]),
    (true, r"\oint", r"\limits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\oint", r"\limits", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\oint", r"\limits", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\oint", r"\limits", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\oint", r"\nolimits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\oint", r"\nolimits", "_{}", [13.437, 13.611, 9.111], [11.967, 13.610, 10.010]),
    (true, r"\oint", r"\nolimits", "^{}", [17.882, 13.611, 8.611], [17.877, 13.610, 8.610]),
    (true, r"\oint", r"\nolimits", "_{}^{}", [17.882, 13.611, 9.111], [17.877, 13.610, 10.010]),
    (true, r"\oint", r"\displaylimits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\oint", r"\displaylimits", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\oint", r"\displaylimits", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\oint", r"\displaylimits", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\ointop", r"", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\ointop", r"", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\ointop", r"", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\ointop", r"", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\ointop", r"\limits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\ointop", r"\limits", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\ointop", r"\limits", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\ointop", r"\limits", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\ointop", r"\nolimits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\ointop", r"\nolimits", "_{}", [13.437, 13.611, 9.111], [11.967, 13.610, 10.010]),
    (true, r"\ointop", r"\nolimits", "^{}", [17.882, 13.611, 8.611], [17.877, 13.610, 8.610]),
    (true, r"\ointop", r"\nolimits", "_{}^{}", [17.882, 13.611, 9.111], [17.877, 13.610, 10.010]),
    (true, r"\ointop", r"\displaylimits", "", [17.382, 13.611, 8.611], [17.377, 13.610, 8.610]),
    (true, r"\ointop", r"\displaylimits", "_{}", [17.382, 13.611, 15.611], [17.377, 13.610, 15.809]),
    (true, r"\ointop", r"\displaylimits", "^{}", [17.382, 16.611, 8.611], [17.377, 16.810, 8.610]),
    (true, r"\ointop", r"\displaylimits", "_{}^{}", [17.382, 16.611, 15.611], [17.377, 16.810, 15.809]),
    (true, r"\iint", r"", "", [24.049, 13.611, 8.611], [21.577, 13.610, 8.610]),
    (true, r"\iint", r"", "_{}", [20.104, 13.611, 9.111], [16.167, 13.610, 10.010]),
    (true, r"\iint", r"", "^{}", [24.549, 13.611, 8.611], [22.077, 13.610, 8.610]),
    (true, r"\iint", r"", "_{}^{}", [24.549, 13.611, 9.111], [22.077, 13.610, 10.010]),
    (true, r"\iint", r"\limits", "", [24.049, 13.611, 8.611], [21.577, 13.610, 8.610]),
    (true, r"\iint", r"\limits", "_{}", [24.049, 13.611, 15.611], [21.577, 13.610, 15.809]),
    (true, r"\iint", r"\limits", "^{}", [24.049, 16.611, 8.611], [21.577, 16.810, 8.610]),
    (true, r"\iint", r"\limits", "_{}^{}", [24.049, 16.611, 15.611], [21.577, 16.810, 15.809]),
    (true, r"\iint", r"\nolimits", "", [24.049, 13.611, 8.611], [21.577, 13.610, 8.610]),
    (true, r"\iint", r"\nolimits", "_{}", [20.104, 13.611, 9.111], [16.167, 13.610, 10.010]),
    (true, r"\iint", r"\nolimits", "^{}", [24.549, 13.611, 8.611], [22.077, 13.610, 8.610]),
    (true, r"\iint", r"\nolimits", "_{}^{}", [24.549, 13.611, 9.111], [22.077, 13.610, 10.010]),
    (true, r"\iint", r"\displaylimits", "", [24.049, 13.611, 8.611], [21.577, 13.610, 8.610]),
    (true, r"\iint", r"\displaylimits", "_{}", [24.049, 13.611, 15.611], [21.577, 13.610, 15.809]),
    (true, r"\iint", r"\displaylimits", "^{}", [24.049, 16.611, 8.611], [21.577, 16.810, 8.610]),
    (true, r"\iint", r"\displaylimits", "_{}^{}", [24.049, 16.611, 15.611], [21.577, 16.810, 15.809]),
    (true, r"\sum", r"", "", [21.826, 10.500, 5.500], [21.827, 9.500, 4.500]),
    (true, r"\sum", r"", "_{}", [21.826, 10.500, 12.500], [21.827, 9.500, 11.699]),
    (true, r"\sum", r"", "^{}", [21.826, 13.500, 5.500], [21.827, 12.700, 4.500]),
    (true, r"\sum", r"", "_{}^{}", [21.826, 13.500, 12.500], [21.827, 12.700, 11.699]),
    (true, r"\sum", r"\limits", "", [21.826, 10.500, 5.500], [21.827, 9.500, 4.500]),
    (true, r"\sum", r"\limits", "_{}", [21.826, 10.500, 12.500], [21.827, 9.500, 11.699]),
    (true, r"\sum", r"\limits", "^{}", [21.826, 13.500, 5.500], [21.827, 12.700, 4.500]),
    (true, r"\sum", r"\limits", "_{}^{}", [21.826, 13.500, 12.500], [21.827, 12.700, 11.699]),
    (true, r"\sum", r"\nolimits", "", [21.826, 10.500, 5.500], [21.827, 9.500, 4.500]),
    (true, r"\sum", r"\nolimits", "_{}", [22.326, 10.500, 6.000], [22.327, 9.500, 5.900]),
    (true, r"\sum", r"\nolimits", "^{}", [22.326, 10.500, 5.500], [22.327, 9.500, 4.500]),
    (true, r"\sum", r"\nolimits", "_{}^{}", [22.326, 10.500, 6.000], [22.327, 9.500, 5.900]),
    (true, r"\sum", r"\displaylimits", "", [21.826, 10.500, 5.500], [21.827, 9.500, 4.500]),
    (true, r"\sum", r"\displaylimits", "_{}", [21.826, 10.500, 12.500], [21.827, 9.500, 11.699]),
    (true, r"\sum", r"\displaylimits", "^{}", [21.826, 13.500, 5.500], [21.827, 12.700, 4.500]),
    (true, r"\sum", r"\displaylimits", "_{}^{}", [21.826, 13.500, 12.500], [21.827, 12.700, 11.699]),
    (true, r"\prod", r"", "", [20.160, 10.500, 5.500], [20.167, 9.500, 4.500]),
    (true, r"\prod", r"", "_{}", [20.160, 10.500, 12.500], [20.167, 9.500, 11.699]),
    (true, r"\prod", r"", "^{}", [20.160, 13.500, 5.500], [20.167, 12.700, 4.500]),
    (true, r"\prod", r"", "_{}^{}", [20.160, 13.500, 12.500], [20.167, 12.700, 11.699]),
    (true, r"\prod", r"\limits", "", [20.160, 10.500, 5.500], [20.167, 9.500, 4.500]),
    (true, r"\prod", r"\limits", "_{}", [20.160, 10.500, 12.500], [20.167, 9.500, 11.699]),
    (true, r"\prod", r"\limits", "^{}", [20.160, 13.500, 5.500], [20.167, 12.700, 4.500]),
    (true, r"\prod", r"\limits", "_{}^{}", [20.160, 13.500, 12.500], [20.167, 12.700, 11.699]),
    (true, r"\prod", r"\nolimits", "", [20.160, 10.500, 5.500], [20.167, 9.500, 4.500]),
    (true, r"\prod", r"\nolimits", "_{}", [20.660, 10.500, 6.000], [20.667, 9.500, 5.900]),
    (true, r"\prod", r"\nolimits", "^{}", [20.660, 10.500, 5.500], [20.667, 9.500, 4.500]),
    (true, r"\prod", r"\nolimits", "_{}^{}", [20.660, 10.500, 6.000], [20.667, 9.500, 5.900]),
    (true, r"\prod", r"\displaylimits", "", [20.160, 10.500, 5.500], [20.167, 9.500, 4.500]),
    (true, r"\prod", r"\displaylimits", "_{}", [20.160, 10.500, 12.500], [20.167, 9.500, 11.699]),
    (true, r"\prod", r"\displaylimits", "^{}", [20.160, 13.500, 5.500], [20.167, 12.700, 4.500]),
    (true, r"\prod", r"\displaylimits", "_{}^{}", [20.160, 13.500, 12.500], [20.167, 12.700, 11.699]),
    (true, r"\lim", r"", "", [21.271, 6.944, 0.000], [21.277, 6.940, 0.110]),
    (true, r"\lim", r"", "_{}", [21.271, 6.944, 7.000], [21.277, 6.940, 7.199]),
    (true, r"\lim", r"", "^{}", [21.271, 9.944, 0.000], [21.277, 10.140, 0.110]),
    (true, r"\lim", r"", "_{}^{}", [21.271, 9.944, 7.000], [21.277, 10.140, 7.199]),
    (true, r"\lim", r"\limits", "", [21.271, 6.944, 0.000], [21.277, 6.940, 0.110]),
    (true, r"\lim", r"\limits", "_{}", [21.271, 6.944, 7.000], [21.277, 6.940, 7.199]),
    (true, r"\lim", r"\limits", "^{}", [21.271, 9.944, 0.000], [21.277, 10.140, 0.110]),
    (true, r"\lim", r"\limits", "_{}^{}", [21.271, 9.944, 7.000], [21.277, 10.140, 7.199]),
    (true, r"\lim", r"\nolimits", "", [21.271, 6.944, 0.000], [21.277, 6.940, 0.110]),
    (true, r"\lim", r"\nolimits", "_{}", [21.771, 6.944, 1.500], [21.777, 6.940, 2.470]),
    (true, r"\lim", r"\nolimits", "^{}", [21.771, 6.944, 0.000], [21.777, 6.940, 0.110]),
    (true, r"\lim", r"\nolimits", "_{}^{}", [21.771, 6.944, 2.472], [21.777, 6.940, 2.470]),
    (true, r"\lim", r"\displaylimits", "", [21.271, 6.944, 0.000], [21.277, 6.940, 0.110]),
    (true, r"\lim", r"\displaylimits", "_{}", [21.271, 6.944, 7.000], [21.277, 6.940, 7.199]),
    (true, r"\lim", r"\displaylimits", "^{}", [21.271, 9.944, 0.000], [21.277, 10.140, 0.110]),
    (true, r"\lim", r"\displaylimits", "_{}^{}", [21.271, 9.944, 7.000], [21.277, 10.140, 7.199]),
    (true, r"\mathop{X}", r"", "", [16.451, 5.917, 0.917], [15.667, 5.915, 0.915]),
    (true, r"\mathop{X}", r"", "_{}", [16.451, 5.917, 7.917], [15.667, 5.915, 8.114]),
    (true, r"\mathop{X}", r"", "^{}", [16.451, 8.917, 0.917], [15.667, 9.115, 0.915]),
    (true, r"\mathop{X}", r"", "_{}^{}", [16.451, 8.917, 7.917], [15.667, 9.115, 8.114]),
    (true, r"\mathop{X}", r"\limits", "", [16.451, 5.917, 0.917], [15.667, 5.915, 0.915]),
    (true, r"\mathop{X}", r"\limits", "_{}", [16.451, 5.917, 7.917], [15.667, 5.915, 8.114]),
    (true, r"\mathop{X}", r"\limits", "^{}", [16.451, 8.917, 0.917], [15.667, 9.115, 0.915]),
    (true, r"\mathop{X}", r"\limits", "_{}^{}", [16.451, 8.917, 7.917], [15.667, 9.115, 8.114]),
    (true, r"\mathop{X}", r"\nolimits", "", [16.451, 5.917, 0.917], [15.667, 5.915, 0.915]),
    (true, r"\mathop{X}", r"\nolimits", "_{}", [16.167, 5.917, 1.500], [15.657, 5.915, 2.470]),
    (true, r"\mathop{X}", r"\nolimits", "^{}", [16.951, 5.917, 0.917], [16.167, 5.915, 0.915]),
    (true, r"\mathop{X}", r"\nolimits", "_{}^{}", [16.951, 5.917, 2.472], [16.167, 5.915, 2.470]),
    (true, r"\mathop{X}", r"\displaylimits", "", [16.451, 5.917, 0.917], [15.667, 5.915, 0.915]),
    (true, r"\mathop{X}", r"\displaylimits", "_{}", [16.451, 5.917, 7.917], [15.667, 5.915, 8.114]),
    (true, r"\mathop{X}", r"\displaylimits", "^{}", [16.451, 8.917, 0.917], [15.667, 9.115, 0.915]),
    (true, r"\mathop{X}", r"\displaylimits", "_{}^{}", [16.451, 8.917, 7.917], [15.667, 9.115, 8.114]),
    (true, r"\mathop{XY}", r"", "", [24.479, 6.833, 0.000], [24.077, 6.830, 0.110]),
    (true, r"\mathop{XY}", r"", "_{}", [24.479, 6.833, 7.000], [24.077, 6.830, 7.199]),
    (true, r"\mathop{XY}", r"", "^{}", [24.479, 9.833, 0.000], [24.077, 10.030, 0.110]),
    (true, r"\mathop{XY}", r"", "_{}^{}", [24.479, 9.833, 7.000], [24.077, 10.030, 7.199]),
    (true, r"\mathop{XY}", r"\limits", "", [24.479, 6.833, 0.000], [24.077, 6.830, 0.110]),
    (true, r"\mathop{XY}", r"\limits", "_{}", [24.479, 6.833, 7.000], [24.077, 6.830, 7.199]),
    (true, r"\mathop{XY}", r"\limits", "^{}", [24.479, 9.833, 0.000], [24.077, 10.030, 0.110]),
    (true, r"\mathop{XY}", r"\limits", "_{}^{}", [24.479, 9.833, 7.000], [24.077, 10.030, 7.199]),
    (true, r"\mathop{XY}", r"\nolimits", "", [24.479, 6.833, 0.000], [24.077, 6.830, 0.110]),
    (true, r"\mathop{XY}", r"\nolimits", "_{}", [24.979, 6.833, 1.500], [24.577, 6.830, 2.470]),
    (true, r"\mathop{XY}", r"\nolimits", "^{}", [24.979, 6.833, 0.000], [24.577, 6.830, 0.110]),
    (true, r"\mathop{XY}", r"\nolimits", "_{}^{}", [24.979, 6.833, 2.472], [24.577, 6.830, 2.470]),
    (true, r"\mathop{XY}", r"\displaylimits", "", [24.479, 6.833, 0.000], [24.077, 6.830, 0.110]),
    (true, r"\mathop{XY}", r"\displaylimits", "_{}", [24.479, 6.833, 7.000], [24.077, 6.830, 7.199]),
    (true, r"\mathop{XY}", r"\displaylimits", "^{}", [24.479, 9.833, 0.000], [24.077, 10.030, 0.110]),
    (true, r"\mathop{XY}", r"\displaylimits", "_{}^{}", [24.479, 9.833, 7.000], [24.077, 10.030, 7.199]),
    (false, r"\int", r"", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\int", r"", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\int", r"", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\int", r"", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\int", r"\limits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\int", r"\limits", "_{}", [14.049, 8.056, 10.056], [14.037, 8.055, 10.254]),
    (false, r"\int", r"\limits", "^{}", [14.049, 11.056, 3.056], [14.037, 11.255, 3.055]),
    (false, r"\int", r"\limits", "_{}^{}", [14.049, 11.056, 10.056], [14.037, 11.255, 10.254]),
    (false, r"\int", r"\nolimits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\int", r"\nolimits", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\int", r"\nolimits", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\int", r"\nolimits", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\int", r"\displaylimits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\int", r"\displaylimits", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\int", r"\displaylimits", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\int", r"\displaylimits", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\intop", r"", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\intop", r"", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\intop", r"", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\intop", r"", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\intop", r"\limits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\intop", r"\limits", "_{}", [14.049, 8.056, 10.056], [14.037, 8.055, 10.254]),
    (false, r"\intop", r"\limits", "^{}", [14.049, 11.056, 3.056], [14.037, 11.255, 3.055]),
    (false, r"\intop", r"\limits", "_{}^{}", [14.049, 11.056, 10.056], [14.037, 11.255, 10.254]),
    (false, r"\intop", r"\nolimits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\intop", r"\nolimits", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\intop", r"\nolimits", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\intop", r"\nolimits", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\intop", r"\displaylimits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\intop", r"\displaylimits", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\intop", r"\displaylimits", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\intop", r"\displaylimits", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\oint", r"", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\oint", r"", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\oint", r"", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\oint", r"", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\oint", r"\limits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\oint", r"\limits", "_{}", [14.049, 8.056, 10.056], [14.037, 8.055, 10.254]),
    (false, r"\oint", r"\limits", "^{}", [14.049, 11.056, 3.056], [14.037, 11.255, 3.055]),
    (false, r"\oint", r"\limits", "_{}^{}", [14.049, 11.056, 10.056], [14.037, 11.255, 10.254]),
    (false, r"\oint", r"\nolimits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\oint", r"\nolimits", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\oint", r"\nolimits", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\oint", r"\nolimits", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\oint", r"\displaylimits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\oint", r"\displaylimits", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\oint", r"\displaylimits", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\oint", r"\displaylimits", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\ointop", r"", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\ointop", r"", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\ointop", r"", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\ointop", r"", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\ointop", r"\limits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\ointop", r"\limits", "_{}", [14.049, 8.056, 10.056], [14.037, 8.055, 10.254]),
    (false, r"\ointop", r"\limits", "^{}", [14.049, 11.056, 3.056], [14.037, 11.255, 3.055]),
    (false, r"\ointop", r"\limits", "_{}^{}", [14.049, 11.056, 10.056], [14.037, 11.255, 10.254]),
    (false, r"\ointop", r"\nolimits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\ointop", r"\nolimits", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\ointop", r"\nolimits", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\ointop", r"\nolimits", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\ointop", r"\displaylimits", "", [14.049, 8.056, 3.056], [14.037, 8.055, 3.055]),
    (false, r"\ointop", r"\displaylimits", "_{}", [12.604, 8.056, 3.556], [11.217, 8.055, 4.455]),
    (false, r"\ointop", r"\displaylimits", "^{}", [14.549, 8.056, 3.056], [14.537, 8.055, 3.055]),
    (false, r"\ointop", r"\displaylimits", "_{}^{}", [14.549, 8.056, 3.556], [14.537, 8.055, 4.455]),
    (false, r"\iint", r"", "", [19.049, 8.056, 3.056], [17.737, 8.055, 3.055]),
    (false, r"\iint", r"", "_{}", [17.604, 8.056, 3.556], [14.917, 8.055, 4.455]),
    (false, r"\iint", r"", "^{}", [19.549, 8.056, 3.056], [18.237, 8.055, 3.055]),
    (false, r"\iint", r"", "_{}^{}", [19.549, 8.056, 3.556], [18.237, 8.055, 4.455]),
    (false, r"\iint", r"\limits", "", [19.049, 8.056, 3.056], [17.737, 8.055, 3.055]),
    (false, r"\iint", r"\limits", "_{}", [19.049, 8.056, 10.056], [17.737, 8.055, 10.254]),
    (false, r"\iint", r"\limits", "^{}", [19.049, 11.056, 3.056], [17.737, 11.255, 3.055]),
    (false, r"\iint", r"\limits", "_{}^{}", [19.049, 11.056, 10.056], [17.737, 11.255, 10.254]),
    (false, r"\iint", r"\nolimits", "", [19.049, 8.056, 3.056], [17.737, 8.055, 3.055]),
    (false, r"\iint", r"\nolimits", "_{}", [17.604, 8.056, 3.556], [14.917, 8.055, 4.455]),
    (false, r"\iint", r"\nolimits", "^{}", [19.549, 8.056, 3.056], [18.237, 8.055, 3.055]),
    (false, r"\iint", r"\nolimits", "_{}^{}", [19.549, 8.056, 3.556], [18.237, 8.055, 4.455]),
    (false, r"\iint", r"\displaylimits", "", [19.049, 8.056, 3.056], [17.737, 8.055, 3.055]),
    (false, r"\iint", r"\displaylimits", "_{}", [19.549, 8.056, 3.556], [14.917, 8.055, 4.455]),
    (false, r"\iint", r"\displaylimits", "^{}", [19.549, 8.056, 3.056], [18.237, 8.055, 3.055]),
    (false, r"\iint", r"\displaylimits", "_{}^{}", [19.549, 8.056, 3.556], [18.237, 8.055, 4.455]),
    (false, r"\sum", r"", "", [17.937, 7.500, 2.500], [17.947, 7.500, 2.500]),
    (false, r"\sum", r"", "_{}", [18.437, 7.500, 3.000], [18.447, 7.500, 3.900]),
    (false, r"\sum", r"", "^{}", [18.437, 7.500, 2.500], [18.447, 7.500, 2.500]),
    (false, r"\sum", r"", "_{}^{}", [18.437, 7.500, 3.000], [18.447, 7.500, 3.900]),
    (false, r"\sum", r"\limits", "", [17.937, 7.500, 2.500], [17.947, 7.500, 2.500]),
    (false, r"\sum", r"\limits", "_{}", [17.937, 7.500, 9.500], [17.947, 7.500, 9.699]),
    (false, r"\sum", r"\limits", "^{}", [17.937, 10.500, 2.500], [17.947, 10.700, 2.500]),
    (false, r"\sum", r"\limits", "_{}^{}", [17.937, 10.500, 9.500], [17.947, 10.700, 9.699]),
    (false, r"\sum", r"\nolimits", "", [17.937, 7.500, 2.500], [17.947, 7.500, 2.500]),
    (false, r"\sum", r"\nolimits", "_{}", [18.437, 7.500, 3.000], [18.447, 7.500, 3.900]),
    (false, r"\sum", r"\nolimits", "^{}", [18.437, 7.500, 2.500], [18.447, 7.500, 2.500]),
    (false, r"\sum", r"\nolimits", "_{}^{}", [18.437, 7.500, 3.000], [18.447, 7.500, 3.900]),
    (false, r"\sum", r"\displaylimits", "", [17.937, 7.500, 2.500], [17.947, 7.500, 2.500]),
    (false, r"\sum", r"\displaylimits", "_{}", [18.437, 7.500, 3.000], [18.447, 7.500, 3.900]),
    (false, r"\sum", r"\displaylimits", "^{}", [18.437, 7.500, 2.500], [18.447, 7.500, 2.500]),
    (false, r"\sum", r"\displaylimits", "_{}^{}", [18.437, 7.500, 3.000], [18.447, 7.500, 3.900]),
    (false, r"\prod", r"", "", [16.826, 7.500, 2.500], [16.827, 7.500, 2.500]),
    (false, r"\prod", r"", "_{}", [17.326, 7.500, 3.000], [17.327, 7.500, 3.900]),
    (false, r"\prod", r"", "^{}", [17.326, 7.500, 2.500], [17.327, 7.500, 2.500]),
    (false, r"\prod", r"", "_{}^{}", [17.326, 7.500, 3.000], [17.327, 7.500, 3.900]),
    (false, r"\prod", r"\limits", "", [16.826, 7.500, 2.500], [16.827, 7.500, 2.500]),
    (false, r"\prod", r"\limits", "_{}", [16.826, 7.500, 9.500], [16.827, 7.500, 9.699]),
    (false, r"\prod", r"\limits", "^{}", [16.826, 10.500, 2.500], [16.827, 10.700, 2.500]),
    (false, r"\prod", r"\limits", "_{}^{}", [16.826, 10.500, 9.500], [16.827, 10.700, 9.699]),
    (false, r"\prod", r"\nolimits", "", [16.826, 7.500, 2.500], [16.827, 7.500, 2.500]),
    (false, r"\prod", r"\nolimits", "_{}", [17.326, 7.500, 3.000], [17.327, 7.500, 3.900]),
    (false, r"\prod", r"\nolimits", "^{}", [17.326, 7.500, 2.500], [17.327, 7.500, 2.500]),
    (false, r"\prod", r"\nolimits", "_{}^{}", [17.326, 7.500, 3.000], [17.327, 7.500, 3.900]),
    (false, r"\prod", r"\displaylimits", "", [16.826, 7.500, 2.500], [16.827, 7.500, 2.500]),
    (false, r"\prod", r"\displaylimits", "_{}", [17.326, 7.500, 3.000], [17.327, 7.500, 3.900]),
    (false, r"\prod", r"\displaylimits", "^{}", [17.326, 7.500, 2.500], [17.327, 7.500, 2.500]),
    (false, r"\prod", r"\displaylimits", "_{}^{}", [17.326, 7.500, 3.000], [17.327, 7.500, 3.900]),
    (false, r"\lim", r"", "", [21.271, 6.944, 0.000], [21.277, 6.940, 0.110]),
    (false, r"\lim", r"", "_{}", [21.771, 6.944, 1.500], [21.777, 6.940, 2.470]),
    (false, r"\lim", r"", "^{}", [21.771, 6.944, 0.000], [21.777, 6.940, 0.110]),
    (false, r"\lim", r"", "_{}^{}", [21.771, 6.944, 2.472], [21.777, 6.940, 2.470]),
    (false, r"\lim", r"\limits", "", [21.271, 6.944, 0.000], [21.277, 6.940, 0.110]),
    (false, r"\lim", r"\limits", "_{}", [21.271, 6.944, 7.000], [21.277, 6.940, 7.199]),
    (false, r"\lim", r"\limits", "^{}", [21.271, 9.944, 0.000], [21.277, 10.140, 0.110]),
    (false, r"\lim", r"\limits", "_{}^{}", [21.271, 9.944, 7.000], [21.277, 10.140, 7.199]),
    (false, r"\lim", r"\nolimits", "", [21.271, 6.944, 0.000], [21.277, 6.940, 0.110]),
    (false, r"\lim", r"\nolimits", "_{}", [21.771, 6.944, 1.500], [21.777, 6.940, 2.470]),
    (false, r"\lim", r"\nolimits", "^{}", [21.771, 6.944, 0.000], [21.777, 6.940, 0.110]),
    (false, r"\lim", r"\nolimits", "_{}^{}", [21.771, 6.944, 2.472], [21.777, 6.940, 2.470]),
    (false, r"\lim", r"\displaylimits", "", [21.271, 6.944, 0.000], [21.277, 6.940, 0.110]),
    (false, r"\lim", r"\displaylimits", "_{}", [21.771, 6.944, 1.500], [21.777, 6.940, 2.470]),
    (false, r"\lim", r"\displaylimits", "^{}", [21.771, 6.944, 0.000], [21.777, 6.940, 0.110]),
    (false, r"\lim", r"\displaylimits", "_{}^{}", [21.771, 6.944, 2.472], [21.777, 6.940, 2.470]),
    (false, r"\mathop{X}", r"", "", [16.451, 5.917, 0.917], [15.667, 5.915, 0.915]),
    (false, r"\mathop{X}", r"", "_{}", [16.167, 5.917, 1.500], [15.657, 5.915, 2.470]),
    (false, r"\mathop{X}", r"", "^{}", [16.951, 5.917, 0.917], [16.167, 5.915, 0.915]),
    (false, r"\mathop{X}", r"", "_{}^{}", [16.951, 5.917, 2.472], [16.167, 5.915, 2.470]),
    (false, r"\mathop{X}", r"\limits", "", [16.451, 5.917, 0.917], [15.667, 5.915, 0.915]),
    (false, r"\mathop{X}", r"\limits", "_{}", [16.451, 5.917, 7.917], [15.667, 5.915, 8.114]),
    (false, r"\mathop{X}", r"\limits", "^{}", [16.451, 8.917, 0.917], [15.667, 9.115, 0.915]),
    (false, r"\mathop{X}", r"\limits", "_{}^{}", [16.451, 8.917, 7.917], [15.667, 9.115, 8.114]),
    (false, r"\mathop{X}", r"\nolimits", "", [16.451, 5.917, 0.917], [15.667, 5.915, 0.915]),
    (false, r"\mathop{X}", r"\nolimits", "_{}", [16.167, 5.917, 1.500], [15.657, 5.915, 2.470]),
    (false, r"\mathop{X}", r"\nolimits", "^{}", [16.951, 5.917, 0.917], [16.167, 5.915, 0.915]),
    (false, r"\mathop{X}", r"\nolimits", "_{}^{}", [16.951, 5.917, 2.472], [16.167, 5.915, 2.470]),
    (false, r"\mathop{X}", r"\displaylimits", "", [16.451, 5.917, 0.917], [15.667, 5.915, 0.915]),
    (false, r"\mathop{X}", r"\displaylimits", "_{}", [16.167, 5.917, 1.500], [15.657, 5.915, 2.470]),
    (false, r"\mathop{X}", r"\displaylimits", "^{}", [16.951, 5.917, 0.917], [16.167, 5.915, 0.915]),
    (false, r"\mathop{X}", r"\displaylimits", "_{}^{}", [16.951, 5.917, 2.472], [16.167, 5.915, 2.470]),
    (false, r"\mathop{XY}", r"", "", [24.479, 6.833, 0.000], [24.077, 6.830, 0.110]),
    (false, r"\mathop{XY}", r"", "_{}", [24.979, 6.833, 1.500], [24.577, 6.830, 2.470]),
    (false, r"\mathop{XY}", r"", "^{}", [24.979, 6.833, 0.000], [24.577, 6.830, 0.110]),
    (false, r"\mathop{XY}", r"", "_{}^{}", [24.979, 6.833, 2.472], [24.577, 6.830, 2.470]),
    (false, r"\mathop{XY}", r"\limits", "", [24.479, 6.833, 0.000], [24.077, 6.830, 0.110]),
    (false, r"\mathop{XY}", r"\limits", "_{}", [24.479, 6.833, 7.000], [24.077, 6.830, 7.199]),
    (false, r"\mathop{XY}", r"\limits", "^{}", [24.479, 9.833, 0.000], [24.077, 10.030, 0.110]),
    (false, r"\mathop{XY}", r"\limits", "_{}^{}", [24.479, 9.833, 7.000], [24.077, 10.030, 7.199]),
    (false, r"\mathop{XY}", r"\nolimits", "", [24.479, 6.833, 0.000], [24.077, 6.830, 0.110]),
    (false, r"\mathop{XY}", r"\nolimits", "_{}", [24.979, 6.833, 1.500], [24.577, 6.830, 2.470]),
    (false, r"\mathop{XY}", r"\nolimits", "^{}", [24.979, 6.833, 0.000], [24.577, 6.830, 0.110]),
    (false, r"\mathop{XY}", r"\nolimits", "_{}^{}", [24.979, 6.833, 2.472], [24.577, 6.830, 2.470]),
    (false, r"\mathop{XY}", r"\displaylimits", "", [24.479, 6.833, 0.000], [24.077, 6.830, 0.110]),
    (false, r"\mathop{XY}", r"\displaylimits", "_{}", [24.979, 6.833, 1.500], [24.577, 6.830, 2.470]),
    (false, r"\mathop{XY}", r"\displaylimits", "^{}", [24.979, 6.833, 0.000], [24.577, 6.830, 0.110]),
    (false, r"\mathop{XY}", r"\displaylimits", "_{}^{}", [24.979, 6.833, 2.472], [24.577, 6.830, 2.470]),
];

/// KaTeX 0.16.47: the strut `[height, depth]` in em of `op mod x`, then of
/// `op mod_{} x`, in display style or not. `None` where KaTeX lacks the
/// command (`\ointop`, `\displaylimits`). In each, `_{\kern0pt}`,
/// `_{\mkern0mu}`, `_{\phantom{}}` and `_{\textcolor{red}{}}` make the strut
/// of `_{}`.
#[rustfmt::skip]
const KATEX: &[KatexRow] = &[
    (true, r"\int", r"", Some(([1.3600, 0.8622], [1.3600, 0.9119]))),
    (true, r"\int", r"\limits", Some(([1.3600, 0.8622], [1.3612, 1.5611]))),
    (true, r"\int", r"\nolimits", Some(([1.3600, 0.8622], [1.3600, 0.9119]))),
    (true, r"\int", r"\displaylimits", None),
    (true, r"\intop", r"", Some(([1.3600, 0.8622], [1.3612, 1.5611]))),
    (true, r"\intop", r"\limits", Some(([1.3600, 0.8622], [1.3612, 1.5611]))),
    (true, r"\intop", r"\nolimits", Some(([1.3600, 0.8622], [1.3600, 0.9119]))),
    (true, r"\intop", r"\displaylimits", None),
    (true, r"\oint", r"", Some(([1.3600, 0.8622], [1.3600, 0.9119]))),
    (true, r"\oint", r"\limits", Some(([1.3600, 0.8622], [1.3612, 1.5611]))),
    (true, r"\oint", r"\nolimits", Some(([1.3600, 0.8622], [1.3600, 0.9119]))),
    (true, r"\oint", r"\displaylimits", None),
    (true, r"\ointop", r"", None),
    (true, r"\ointop", r"\limits", None),
    (true, r"\ointop", r"\nolimits", None),
    (true, r"\ointop", r"\displaylimits", None),
    (true, r"\iint", r"", Some(([1.3600, 0.8620], [1.3600, 0.9117]))),
    (true, r"\iint", r"\limits", Some(([1.3600, 0.8620], [1.3610, 1.5610]))),
    (true, r"\iint", r"\nolimits", Some(([1.3600, 0.8620], [1.3600, 0.9117]))),
    (true, r"\iint", r"\displaylimits", None),
    (true, r"\sum", r"", Some(([1.0500, 0.5500], [1.0500, 1.2500]))),
    (true, r"\sum", r"\limits", Some(([1.0500, 0.5500], [1.0500, 1.2500]))),
    (true, r"\sum", r"\nolimits", Some(([1.0500, 0.5500], [1.0500, 0.5997]))),
    (true, r"\sum", r"\displaylimits", None),
    (true, r"\prod", r"", Some(([1.0500, 0.5500], [1.0500, 1.2500]))),
    (true, r"\prod", r"\limits", Some(([1.0500, 0.5500], [1.0500, 1.2500]))),
    (true, r"\prod", r"\nolimits", Some(([1.0500, 0.5500], [1.0500, 0.5997]))),
    (true, r"\prod", r"\displaylimits", None),
    (true, r"\lim", r"", Some(([0.6944, 0.0000], [0.6944, 0.7000]))),
    (true, r"\lim", r"\limits", Some(([0.6944, 0.0000], [0.6944, 0.7000]))),
    (true, r"\lim", r"\nolimits", Some(([0.6944, 0.0000], [0.6944, 0.1500]))),
    (true, r"\lim", r"\displaylimits", None),
    (true, r"\mathop{X}", r"", Some(([0.6833, 0.0000], [0.6833, 0.1500]))),
    (true, r"\mathop{X}", r"\limits", Some(([0.6833, 0.0000], [0.5916, 0.7917]))),
    (true, r"\mathop{X}", r"\nolimits", Some(([0.6833, 0.0000], [0.6833, 0.1500]))),
    (true, r"\mathop{X}", r"\displaylimits", None),
    (false, r"\int", r"", Some(([0.8050, 0.3061], [0.8050, 0.3558]))),
    (false, r"\int", r"\limits", Some(([0.8050, 0.3061], [0.8055, 1.0056]))),
    (false, r"\int", r"\nolimits", Some(([0.8050, 0.3061], [0.8050, 0.3558]))),
    (false, r"\int", r"\displaylimits", None),
    (false, r"\intop", r"", Some(([0.8050, 0.3061], [0.8050, 0.3558]))),
    (false, r"\intop", r"\limits", Some(([0.8050, 0.3061], [0.8055, 1.0056]))),
    (false, r"\intop", r"\nolimits", Some(([0.8050, 0.3061], [0.8050, 0.3558]))),
    (false, r"\intop", r"\displaylimits", None),
    (false, r"\oint", r"", Some(([0.8050, 0.3061], [0.8050, 0.3558]))),
    (false, r"\oint", r"\limits", Some(([0.8050, 0.3061], [0.8055, 1.0056]))),
    (false, r"\oint", r"\nolimits", Some(([0.8050, 0.3061], [0.8050, 0.3558]))),
    (false, r"\oint", r"\displaylimits", None),
    (false, r"\ointop", r"", None),
    (false, r"\ointop", r"\limits", None),
    (false, r"\ointop", r"\nolimits", None),
    (false, r"\ointop", r"\displaylimits", None),
    (false, r"\iint", r"", Some(([0.8050, 0.3060], [0.8050, 0.3557]))),
    (false, r"\iint", r"\limits", Some(([0.8050, 0.3060], [0.8055, 1.0055]))),
    (false, r"\iint", r"\nolimits", Some(([0.8050, 0.3060], [0.8050, 0.3557]))),
    (false, r"\iint", r"\displaylimits", None),
    (false, r"\sum", r"", Some(([0.7500, 0.2500], [0.7500, 0.2997]))),
    (false, r"\sum", r"\limits", Some(([0.7500, 0.2500], [0.7500, 0.9500]))),
    (false, r"\sum", r"\nolimits", Some(([0.7500, 0.2500], [0.7500, 0.2997]))),
    (false, r"\sum", r"\displaylimits", None),
    (false, r"\prod", r"", Some(([0.7500, 0.2500], [0.7500, 0.2997]))),
    (false, r"\prod", r"\limits", Some(([0.7500, 0.2500], [0.7500, 0.9500]))),
    (false, r"\prod", r"\nolimits", Some(([0.7500, 0.2500], [0.7500, 0.2997]))),
    (false, r"\prod", r"\displaylimits", None),
    (false, r"\lim", r"", Some(([0.6944, 0.0000], [0.6944, 0.1500]))),
    (false, r"\lim", r"\limits", Some(([0.6944, 0.0000], [0.6944, 0.7000]))),
    (false, r"\lim", r"\nolimits", Some(([0.6944, 0.0000], [0.6944, 0.1500]))),
    (false, r"\lim", r"\displaylimits", None),
    (false, r"\mathop{X}", r"", Some(([0.6833, 0.0000], [0.6833, 0.1500]))),
    (false, r"\mathop{X}", r"\limits", Some(([0.6833, 0.0000], [0.5916, 0.7917]))),
    (false, r"\mathop{X}", r"\nolimits", Some(([0.6833, 0.0000], [0.6833, 0.1500]))),
    (false, r"\mathop{X}", r"\displaylimits", None),
];

#[test]
fn tex_and_katex_set_an_empty_limit() {
    for chunk in TEX.chunks(4) {
        let [none, sub, sup, both] = chunk else {
            panic!("four limits per operator")
        };
        assert_eq!([none.3, sub.3, sup.3, both.3], ["", "_{}", "^{}", "_{}^{}"]);
        for row in [sub, sup, both] {
            assert_ne!((row.4, row.5), (none.4, none.5), "{row:?}");
        }
    }
    let supported = KATEX.iter().filter_map(|row| row.3).collect::<Vec<_>>();
    assert_eq!(supported.len(), 48);
    for (none, empty) in supported {
        assert_ne!(none, empty);
    }
}

#[test]
fn a_limit_that_draws_nothing_is_read_and_written_as_the_empty_group() {
    for (source, expected) in [
        (r"\intop_{}x", r"\intop_{}x"),
        (r"\intop_{\kern0pt}x", r"\intop_{}x"),
        (r"\intop_{\textcolor{red}{}}^{}x", r"\intop_{}^{}x"),
        (
            r"\int\displaylimits_{\mkern0mu}^{\kern0pt}x",
            r"\intop_{}^{}x",
        ),
        (r"\ointop_{}x", r"\mathop{\oint}_{}x"),
        (r"\iint\displaylimits_{}x", r"\mathop{\iint}_{}x"),
        (r"\int_{}x", r"\int_{} x"),
        (r"\int\nolimits^{}x", r"\int\nolimits^{} x"),
        (r"\sum_{}x", r"\sum_{} x"),
        (r"\sum^{\phantom{}}x", r"\sum^{} x"),
        (r"\prod_{\text{}}^{}x", r"\prod_{}^{} x"),
        (r"\lim_{}x", r"\lim_{}x"),
        (r"\lim_{\color{red}}x", r"\lim_{}x"),
        (r"\mathop{X}_{}x", r"\mathop{X}_{}x"),
        (r"\mathop{X}\limits^{}x", r"\mathop{X}\limits^{}x"),
        (r"\mathop{X}\nolimits_{}x", r"\mathop{X}\nolimits_{}x"),
        (r"\operatorname*{f}_{}x", r"\operatorname*{f}_{}x"),
        (r"\max\nolimits_{}x", r"\max\nolimits_{}x"),
        (r"\sum_{\\}x", r"\sum_{} x"),
        // A horizontal brace is a `\mathop` whose labels are its limits.
        (r"\underbrace{ab}_{}x", r"\underbrace{ab}_{}x"),
        (r"\underbrace{ab}_{\kern0pt}x", r"\underbrace{ab}_{}x"),
        (r"\overbrace{ab}^{}_{}x", r"\underset{}{\overbrace{ab}^{}}x"),
        (
            r"\underbrace{ab}\nolimits_{\phantom{}}x",
            r"\mathop{\underbrace{ab}}\nolimits_{}x",
        ),
        (
            r"\mathop{\underbrace{ab}}\nolimits_{}x",
            r"\mathop{\underbrace{ab}}\nolimits_{}x",
        ),
        // A limit that draws something is kept as it is.
        (r"\sum_{\,}x", r"\sum_{\,} x"),
        (r"\intop_{\kern0pt}^{b}x", r"\intop_{}^bx"),
        // A coloured operator is a group, an ordinary atom, which takes
        // scripts and no limits.
        (r"{\color{red}\sum}_{\kern0pt}x", r"\textcolor{red}{\sum}x"),
    ] {
        let once = convert(source, Format::LaTeX, Format::LaTeX).unwrap();
        assert_eq!(once, expected, "{source}");
        let twice = convert(&once, Format::LaTeX, Format::LaTeX).unwrap();
        assert_eq!(twice, once, "{source}");
    }
}

/// Check the first spelling and its strict reparse through both ASTs.
fn check_latex<R: Reader>(source: &str, expected: &str) {
    fn write<R: Reader>(input: &str, expected: &str) {
        let config = Config::default();
        let mut heap = R::parse(input, &config).unwrap().expr;
        normalize_expr(&mut heap).unwrap();
        let mut compact = R::parse_compact(input, &config).unwrap().expr;
        normalize_compact_expr(&mut compact).unwrap();
        assert_eq!(
            LatexWriter::write(&heap, &config).unwrap(),
            expected,
            "heap {input:?}"
        );
        assert_eq!(
            LatexWriter::write_compact(&compact, &config).unwrap(),
            expected,
            "compact {input:?}"
        );
    }
    write::<R>(source, expected);
    write::<LatexReader>(expected, expected);
}

#[test]
fn invisible_operators_in_latex_limits_round_trip() {
    for (source, expected) in [
        // Minimized fuzz inputs.
        ("\\lg_\u{2062}\\in", r"\lg_{}\in"),
        ("\\int_\u{2061}bm'", r"\int_{} b{m}^{\prime}"),
        ("\\sum_{\u{2061}\u{2062}}^\u{2064}x", r"\sum_{}^{} x"),
        (
            "\\mathop{X}\\nolimits^{\u{2063}}x",
            r"\mathop{X}\nolimits^{}x",
        ),
        (
            "\\underbrace{ab}_{\\phantom{\u{2061}}}x",
            r"\underbrace{ab}_{}x",
        ),
        (
            "\\underbrace{ab}^{\u{2061}}_{}x",
            r"\overset{}{\underbrace{ab}_{}}x",
        ),
        ("\\underbrace{x}^\u{2061}", r"\overset{}{\underbrace{x}}"),
        ("\\overbrace{x}_\u{2062}", r"\underset{}{\overbrace{x}}"),
        // Keep the empty atom in ordinary scripts, prescripts and mixed limits.
        ("x_\u{2062}y", r"x_{{}}y"),
        ("\\prescript{}{\u{2062}}{x}", r"{{}_{{}}x}"),
        ("\\lg_{\u{2062}a}x", r"\lg_{{}a}x"),
        // A zero-width control is written as itself and kept.
        ("\\int_\u{200B}b", "\\int_{\u{200B}} b"),
        ("\\lim_{\u{2063}\u{200D}}", "\\lim_{{}\u{200D}}"),
    ] {
        check_latex::<LatexReader>(source, expected);
        for input in [source, expected] {
            let converted = convert(input, Format::LaTeX, Format::LaTeX).unwrap();
            assert_eq!(converted, expected, "convert for {input:?}");
        }
    }
}

/// Invisible operators with line breaks and style switches in limits:
/// source, the same without the line breaks and style switches, and its
/// first LaTeX spelling.
const INVISIBLE_WITH_CONTROLS: &[(&str, &str, &str)] = &[
    ("\\sum_{\u{2062}\\\\}x", "\\sum_{\u{2062}}x", r"\sum_{} x"),
    ("\\sum_{\\\\\u{2062}}x", "\\sum_{\u{2062}}x", r"\sum_{} x"),
    ("\\lim_{\u{2061}\\\\}", "\\lim_{\u{2061}}", r"\lim_{}"),
    (
        "\\overbrace{x}^{\u{2061}\\\\}",
        "\\overbrace{x}^{\u{2061}}",
        r"\overbrace{x}^{}",
    ),
    (
        "\\underbrace{ab}_{\u{2063}\\\\}",
        "\\underbrace{ab}_{\u{2063}}",
        r"\underbrace{ab}_{}",
    ),
    (
        "\\sum_{\\displaystyle\u{2062}}^{\u{2064}\\scriptstyle}x",
        "\\sum_{\u{2062}}^{\u{2064}}x",
        r"\sum_{}^{} x",
    ),
    (
        "\\int\\nolimits_{\u{2062}\\\\}x",
        "\\int\\nolimits_{\u{2062}}x",
        r"\int\nolimits_{} x",
    ),
    (
        "\\sum_{\\textcolor{red}{\u{2062}\\\\}\\phantom{\\\\\u{2061}}}x",
        "\\sum_{\\textcolor{red}{\u{2062}}\\phantom{\u{2061}}}x",
        r"\sum_{} x",
    ),
];

/// Line breaks and style switches draw nothing in a limit. One of only
/// those is the empty group; beside invisible operators they are dropped
/// too, which keeps the operators for MathML and draws what `_{}`, the
/// LaTeX spelling, draws.
#[test]
fn invisible_limits_lose_line_breaks_and_style_switches() {
    use mathema::writer::mathml::MathmlWriter;

    let config = Config::default();
    let mathml = |input: &str| {
        let mut heap = LatexReader::parse(input, &config).unwrap().expr;
        normalize_expr(&mut heap).unwrap();
        let mut compact = LatexReader::parse_compact(input, &config).unwrap().expr;
        normalize_compact_expr(&mut compact).unwrap();
        let heap = MathmlWriter::write(&heap, &config).unwrap();
        let compact = MathmlWriter::write_compact(&compact, &config).unwrap();
        assert_eq!(heap, compact, "{input:?}");
        heap
    };
    for &(source, clean, expected) in INVISIBLE_WITH_CONTROLS {
        check_latex::<LatexReader>(source, expected);
        assert_eq!(
            convert(source, Format::LaTeX, Format::LaTeX).unwrap(),
            expected
        );
        let read = mathml(source);
        assert_eq!(read, mathml(clean), "{source:?}");
        assert!(!read.contains("linebreak"), "{read}");
        assert!(!read.contains("displaystyle"), "{read}");
        assert!(read.contains(['\u{2061}', '\u{2062}', '\u{2063}', '\u{2064}']));
    }
}

#[test]
fn bare_operators_keep_corner_scripts() {
    for (source, expected) in [
        (
            "\\sideset{_{}}{^\u{2062}}\\sum",
            r"{}\mathop{\mathop{\sum}\nolimits^{}}",
        ),
        (
            r"\sideset{_{}}{^{}}\sum",
            r"{}\mathop{\mathop{\sum}\nolimits^{}}",
        ),
        (
            "\\sideset{}{^\u{2062}}\\intop_a",
            r"{}\mathop{\underset{a}{\mathop{\int}\nolimits^{}}}",
        ),
    ] {
        check_latex::<LatexReader>(source, expected);
        assert_eq!(
            convert(source, Format::LaTeX, Format::LaTeX).unwrap(),
            expected
        );
    }

    let omml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:sSub><m:e><m:r><m:t>∑</m:t></m:r></m:e><m:sub><m:r><m:t>&#x2062;</m:t></m:r></m:sub></m:sSub></m:oMath>"#;
    let expected = r"\mathop{\sum}\nolimits_{}";
    check_latex::<OmmlReader>(omml, expected);
    assert_eq!(
        convert(omml, Format::Omml, Format::LaTeX).unwrap(),
        expected
    );
    assert!(
        convert(omml, Format::Omml, Format::MathML)
            .unwrap()
            .contains('\u{2062}')
    );
}

#[test]
fn a_brace_decoration_can_take_a_label_but_a_movable_limit_cannot() {
    for (source, expected) in [
        (
            "\\overset{\u{2062}}{\\overbrace{x}^a_⏟}",
            r"\overset{}{\underbrace{\overbrace{x}^a}}",
        ),
        (
            "\\underset{\u{2062}}{\\overbrace{x}^a_⏟}",
            r"\underbrace{\overbrace{x}^a}_{}",
        ),
        (
            "\\overset{\u{2061}}{\\underbrace{x}_{}^⏞}",
            r"\overbrace{\underbrace{x}_{}}^{}",
        ),
        (
            r"\underset{}{\underbracket{x}_a^⏞}",
            r"\underset{}{\overbrace{\underbracket{x}_a}}",
        ),
        (r"\overset{}{\intop^⏞}", r"\overset{}{\intop^{⏞}}"),
        (r"\underset{}{\intop_⏟}", r"\underset{}{\intop_{⏟}}"),
        (r"\overset{b}{\mathop{x}^⏞}", r"\overset{b}{\mathop{x}^{⏞}}"),
        (
            r"\underset{}{\mathop{\lim}_⏟}",
            r"\underset{}{\mathop{\lim}_{⏟}}",
        ),
        (
            "\\sideset{_a}{}\\sum_\u{2062}^⏞",
            r"{}\mathop{\underset{}{\overbrace{{}_{a}\sum}}}",
        ),
        (
            r"\sideset{_a}{^b}\underbrace{x}_{}^‾",
            r"{{{}_{a}\overline{\underbrace{x}_{}}}}^b",
        ),
    ] {
        check_latex::<LatexReader>(source, expected);
        assert_eq!(
            convert(source, Format::LaTeX, Format::LaTeX).unwrap(),
            expected
        );
    }
}

#[test]
fn ordinary_stacks_keep_the_class_of_an_empty_symbol() {
    use mathema::reader::mathml::MathmlReader;

    for (tag, expected) in [
        ("mover", r"\overset{\mathclose{}}{x}"),
        ("munder", r"\underset{\mathclose{}}{x}"),
    ] {
        let xml = format!("<math><{tag}><mi>x</mi><mo/></{tag}></math>");
        check_latex::<MathmlReader>(&xml, expected);
    }
}

#[test]
fn a_limit_with_inter_atom_glue_is_not_blank() {
    for (source, expected) in [
        (r"\int_{{}\mathop{}}", r"\int_{{}\mathop{}}"),
        (
            r"\lim\nolimits_{{}\mathop{}}",
            r"\lim\nolimits_{{}\mathop{}}",
        ),
        ("\\int_{{}\\mathop{\u{2062}}}", r"\int_{{}\mathop{{}}}"),
        (
            r"\int_{\displaystyle{}\mathrel{}}",
            r"\int_{\displaystyle {}\mathrel{}}",
        ),
        (
            r"\int_{\displaystyle\mathrel{}\mathrm{\mathrel{}}}",
            r"\int_{\displaystyle \mathrel{} \mathrm{\mathrel{}}}",
        ),
        (r"\int_{{}\kern0pt\mathop{}}", r"\int_{{}\mathop{}}"),
        (
            r"\int_{\phantom{{}\mathop{}}}",
            r"\int_{\phantom{{}\mathop{}}}",
        ),
        (r"\int_{\mathop{}\mathop{}}", r"\int_{\mathop{}\mathop{}}"),
        (r"\int_{{}\phantom{\mathop{}}}", r"\int_{}"),
        (r"\int_{\mathop{}}", r"\int_{}"),
    ] {
        check_latex::<LatexReader>(source, expected);
        assert_eq!(
            convert(source, Format::LaTeX, Format::LaTeX).unwrap(),
            expected
        );
    }
}

#[test]
fn mtef_keeps_an_empty_horizontal_brace_label_without_a_loss_warning() {
    use mathema::reader::mtef::MtefReader;
    use mathema::writer::mtef::MtefWriter;
    use mathema::{MtefVersion, MtefWriteOptions};

    let config = Config::default();
    for source in [
        r"\underbrace{ab}_{}x",
        r"\overbrace{ab}^{}x",
        r"\underbrace{ab}x",
        r"\overbrace{ab}x",
    ] {
        let parsed = mathema::from_latex(source).unwrap();
        let (hex, diagnostics) = parsed.to_mtef_with_diagnostics().unwrap();
        assert!(diagnostics.is_empty(), "{source} {diagnostics:?}");
        assert_eq!(MtefWriter::write(&parsed.expr(), &config).unwrap(), hex);
        check_latex::<MtefReader>(&hex, source);
        for version in [MtefVersion::V3, MtefVersion::V5] {
            let (bytes, diagnostics) = parsed
                .to_mtef_bytes_with_diagnostics(&MtefWriteOptions::new(version))
                .unwrap();
            assert!(
                diagnostics.is_empty(),
                "{source} {version:?} {diagnostics:?}"
            );
            let heap = MtefReader::parse_bytes(&bytes, &config).unwrap().expr;
            let compact = MtefReader::parse_bytes_compact(&bytes, &config)
                .unwrap()
                .expr;
            assert_eq!(LatexWriter::write(&heap, &config).unwrap(), source);
            assert_eq!(
                LatexWriter::write_compact(&compact, &config).unwrap(),
                source
            );
        }
    }
}

/// MTEF 3 has no limit bits, and its reader drops an empty limit line,
/// so the writer reports the loss, under a big operator as under `tmLIM`.
#[test]
fn mtef_3_reports_an_empty_limit_it_drops() {
    use mathema::reader::mtef::MtefReader;
    use mathema::{MtefVersion, MtefWriteOptions};

    let config = Config::default();
    let v3 = MtefWriteOptions::new(MtefVersion::V3);
    for (source, expected, lost) in [
        (r"\sum_{}x", r"\sum\limits x", true),
        (r"\sum^{}x", r"\sum\limits x", true),
        (r"\prod_{a}^{}x", r"\prod\limits_a x", true),
        (r"\int\nolimits^{}x", r"\int\nolimits x", true),
        (r"\intop_{}x", r"\int\limits x", true),
        (r"\oint_{}^{b}x", r"\oint\nolimits^b x", true),
        (r"\textstyle\lim_{}x", r"\lim x", true),
        (r"\sum_{a}x", r"\sum\limits_a x", false),
        (r"\sum x", r"\sum\limits x", false),
    ] {
        let parsed = mathema::from_latex(source).unwrap();
        let (bytes, diagnostics) = parsed.to_mtef_bytes_with_diagnostics(&v3).unwrap();
        let reports = diagnostics
            .iter()
            .any(|d| d.message == "MTEF does not keep empty limits; they were dropped");
        assert_eq!(reports, lost, "{source} {diagnostics:?}");
        let read = MtefReader::parse_bytes(&bytes, &config).unwrap().expr;
        assert_eq!(
            LatexWriter::write(&read, &config).unwrap(),
            expected,
            "{source}"
        );
    }
}

#[test]
fn mathml_keeps_authored_invisible_operators_in_limits() {
    // MathML gives a plain stack the movable flag too. Its base x is
    // no operator, so the mark is a brace which takes the outer label.
    let nested =
        "<math><munder><munder><mi>x</mi><mo>⏟</mo></munder><mo>&#x2061;</mo></munder></math>";
    check_latex::<mathema::reader::mathml::MathmlReader>(nested, r"\underbrace{x}_{}");
    assert_eq!(
        convert(nested, Format::MathML, Format::LaTeX).unwrap(),
        r"\underbrace{x}_{}"
    );
    assert!(
        convert(nested, Format::MathML, Format::MathML)
            .unwrap()
            .contains('\u{2061}')
    );

    for (source, symbol, expected) in [
        ("\\int_\u{2061}b", '\u{2061}', r"\int\nolimits_{} b"),
        ("\\lg_\u{2062}x", '\u{2062}', r"\lg_{}x"),
    ] {
        let mathml = convert(source, Format::LaTeX, Format::MathML).unwrap();
        assert!(
            mathml.contains(&format!("<mo>{symbol}</mo></msub>")),
            "{mathml}"
        );
        let latex = convert(&mathml, Format::MathML, Format::LaTeX).unwrap();
        assert_eq!(latex, expected, "{source:?}");
        let again = convert(&latex, Format::LaTeX, Format::MathML).unwrap();
        assert!(!again.contains('\u{2061}'), "{again}");
        assert_eq!(
            convert(&again, Format::MathML, Format::LaTeX).unwrap(),
            latex
        );
    }
}

/// MathML limits under ∑ holding only a line break, with and without an
/// invisible operator: `<munder>`, `<msub>` and `<munderover>`.
fn mathml_blank_limits() -> Vec<String> {
    let mut out = Vec::new();
    for invisible in ["", "<mo>&#x2062;</mo>"] {
        let limit = format!(r#"<mrow>{invisible}<mspace linebreak="newline"/></mrow>"#);
        for (tag, limits) in [
            ("munder", limit.clone()),
            ("msub", limit.clone()),
            ("munderover", format!("{limit}{limit}")),
            ("munderover", format!("{limit}<mi>n</mi>")),
        ] {
            out.push(format!(
                r#"<math display="block"><{tag}><mo>∑</mo>{limits}</{tag}><mi>x</mi></math>"#
            ));
        }
    }
    out
}

/// Line breaks and style switches in a limit that draws nothing are
/// dropped on every reader's tree, as the LaTeX reader drops them; the
/// authored invisible operators stay. A line break in a limit that draws
/// something, or outside a limit, is kept.
#[test]
fn blank_mathml_limits_lose_their_line_breaks() {
    use mathema::reader::mathml::MathmlReader;
    use mathema::writer::mathml::MathmlWriter;

    let config = Config::default();
    for source in mathml_blank_limits() {
        let once = convert(&source, Format::MathML, Format::MathML).unwrap();
        assert!(!once.contains("linebreak"), "{source}: {once}");
        assert_eq!(
            once.contains('\u{2062}'),
            source.contains("&#x2062;"),
            "{once}"
        );
        let twice = convert(&once, Format::MathML, Format::MathML).unwrap();
        assert_eq!(twice, once, "{source}");
        let mut heap = MathmlReader::parse(&source, &config).unwrap().expr;
        normalize_expr(&mut heap).unwrap();
        let mut compact = MathmlReader::parse_compact(&source, &config).unwrap().expr;
        normalize_compact_expr(&mut compact).unwrap();
        let heap = MathmlWriter::write(&heap, &config).unwrap();
        assert_eq!(
            heap,
            MathmlWriter::write_compact(&compact, &config).unwrap()
        );
        assert!(!heap.contains("linebreak"), "{source}: {heap}");
        let latex = convert(&source, Format::MathML, Format::LaTeX).unwrap();
        assert!(!latex.contains(r"\\"), "{source}: {latex}");
    }
    for source in [
        r#"<math><munder><mo>∑</mo><mrow><mi>a</mi><mspace linebreak="newline"/><mi>b</mi></mrow></munder></math>"#,
        r#"<math><msub><mi>x</mi><mrow><mspace linebreak="newline"/></mrow></msub></math>"#,
        r#"<math><mi>a</mi><mspace linebreak="newline"/><mo>&#x2062;</mo><mi>b</mi></math>"#,
    ] {
        let once = convert(source, Format::MathML, Format::MathML).unwrap();
        assert!(once.contains("linebreak"), "{source}: {once}");
    }
}

/// MathML, OMML, UnicodeMath and MTEF carry a present empty limit:
/// `<munder>` with an empty `<mrow>`, an `m:sub` that `m:subHide` does not
/// hide (or `m:limLow` with an empty `m:lim`), `_〖〗`, and the limit bits of
/// an MTEF 5 template. An empty script beside an operator is an empty
/// `m:sub` in OMML; MTEF has none (MathType draws an empty line as nothing),
/// so that one is dropped there. Beside another base an empty script is no
/// script: OMML keeps one that writes something (`x_{\phantom{}}`) and drops
/// one that writes nothing (`x_{\text{}}`), which it reads back as none.
#[test]
fn each_format_carries_an_empty_limit() {
    use Format::{MathML, Mtef, Omml, UnicodeMath};
    for (source, format, expected, stable) in [
        (r"\sum_{}x", MathML, r"\sum_{} x", true),
        (r"\sum_{}x", Omml, r"\sum_{} x", true),
        (r"\sum_{}x", UnicodeMath, r"\sum\limits_{} x", true),
        (r"\sum_{}x", Mtef, r"\sum\limits_{} x", true),
        (r"\prod_{}^{}x", MathML, r"\prod_{}^{} x", true),
        (r"\prod_{}^{}x", Omml, r"\prod_{}^{} x", true),
        (r"\prod_{}^{}x", UnicodeMath, r"\prod\limits_{}^{} x", true),
        (r"\prod_{}^{}x", Mtef, r"\prod\limits_{}^{} x", true),
        (r"\intop_{}x", MathML, r"\intop_{}x", true),
        (r"\intop_{}x", Mtef, r"\int\limits_{} x", false),
        (r"\int\nolimits^{}x", MathML, r"\int\nolimits^{} x", true),
        (r"\int\nolimits^{}x", Omml, r"\int\nolimits^{} x", true),
        (
            r"\int\nolimits^{}x",
            UnicodeMath,
            r"\int\nolimits^{} x",
            true,
        ),
        (r"\int\nolimits^{}x", Mtef, r"\int\nolimits^{} x", true),
        (r"\lim_{}x", MathML, r"\lim_{}x", true),
        (r"\lim_{}x", Omml, r"\lim\limits_{}x", true),
        (r"\lim_{}x", UnicodeMath, r"\lim_{}x", true),
        (r"\lim_{}x", Mtef, r"\lim_{}x", true),
        (r"\mathop{X}_{}x", MathML, r"\mathop{X}_{}x", true),
        (r"\mathop{X}_{}x", Omml, r"\mathop{X}\limits_{}x", true),
        (r"\mathop{X}_{}x", Mtef, r"\mathop{X}\limits_{}x", true),
        (
            r"\operatorname*{f}_{}x",
            Mtef,
            r"\operatorname*{f}_{}x",
            true,
        ),
        (r"\max\nolimits_{}x", MathML, r"\max\nolimits_{}x", true),
        (
            r"\max\nolimits_{}x",
            UnicodeMath,
            r"\max\nolimits_{}x",
            true,
        ),
        (r"\max\nolimits_{}x", Omml, r"\max\nolimits_{}x", true),
        (
            r"\mathop{XY}\nolimits_{}^{}x",
            Omml,
            r"\mathop{XY}\nolimits_{}^{}x",
            true,
        ),
        (r"\underbrace{ab}_{}x", Omml, r"\underbrace{ab}_{}x", true),
        (
            r"\mathop{\underbrace{ab}}\nolimits_{}x",
            Omml,
            r"\mathop{\underbrace{ab}}\nolimits_{}x",
            true,
        ),
        (r"x_{\phantom{}}", Omml, r"x_{\phantom{}}", true),
        (r"{\sum}_{\phantom{}}", Omml, r"{\sum}_{\phantom{}}", true),
        (r"{\sum}_{{}}", Omml, r"{\sum}_{{}}", true),
        (r"x_{\text{}}y", Omml, r"xy", true),
        (r"\max\nolimits_{}x", Mtef, r"\max x", true),
    ] {
        let written = convert(source, Format::LaTeX, format).unwrap();
        let read = convert(&written, format, Format::LaTeX).unwrap();
        assert_eq!(read, expected, "{source} through {format:?}: {written}");
        // MTEF writes `\intop` with any limit (`\intop_{b}x` too) in two
        // passes.
        if stable {
            let again = convert(&written, format, format).unwrap();
            assert_eq!(again, written, "{source} through {format:?}");
        }
    }
}

#[cfg(feature = "render")]
mod layout {
    use super::*;
    use mathema::ast::style::MathStyle;
    use mathema::render::layout::layout_expr;

    /// Limits that draw nothing, which pdfTeX sets as `_{}` (and as `^{}` with a
    /// caret) under and beside `\intop`, `\int`, `\sum`, `\lim`,
    /// `\mathop{XY}\nolimits` and `\prod\limits`, in display and text style.
    const EMPTY_LIMITS: &[&str] = &[
        "_{}",
        "_{{}}",
        "_{ }",
        r"_{\kern0pt}",
        r"_{\kern-0pt}",
        r"_{\mkern0mu}",
        r"_{\hspace{0pt}}",
        r"_{{\kern0pt}{}}",
        r"_{\phantom{}}",
        r"_{\vphantom{}}",
        r"_{\textcolor{red}{}}",
        r"_{\color{red}}",
        r"_{\mathrm{}}",
        r"_{\text{}}",
        r"_{\mathord{}}",
        r"_{\relax}",
    ];

    /// Limits that draw nothing in mathema but invisible operators (which
    /// TeX's fonts lack), and line breaks and style switches beside them.
    const INVISIBLE_LIMITS: &[&str] = &[
        "_{\u{2062}}",
        "_{\u{2061}\u{2064}}",
        "_{\u{2062}\\\\}",
        "_{\\\\\u{2063}}",
        "_{\\displaystyle\u{2061}}",
        "_{\u{2064}\\scriptscriptstyle\\\\}",
        "_{\\textcolor{red}{\u{2062}\\\\}}",
        "_{\\phantom{\\\\\u{2061}}}",
        "_{{\u{2062}\\\\}{}}",
        "_{\\\\}",
        "_{\\displaystyle}",
    ];

    fn source(display: bool, op: &str, placement: &str, limits: &str) -> String {
        let style = if display {
            r"\displaystyle "
        } else {
            r"\textstyle "
        };
        format!("{style}{op}{placement}{limits} x")
    }

    /// `[width, height, depth]` in pt at 10pt.
    fn layout(source: &str) -> [f64; 3] {
        let parsed = mathema::from_latex(source).unwrap();
        let options = mathema::RenderOptions::default();
        let b = layout_expr(&parsed.expr(), MathStyle::Text, &options).unwrap();
        [b.width * 10.0, b.height * 10.0, b.depth * 10.0].map(f64::from)
    }

    #[test]
    fn empty_atoms_keep_their_spacing_after_conversion() {
        // pdfTeX at 10pt measures 7.42131pt with the glue, 6.05557pt without.
        let empty = layout(r"\displaystyle\int_{}");
        for source in [
            r"\int_{{}\mathop{}}",
            "\\int_{{}\\mathop{\u{2062}}}",
            r"\int_{\displaystyle{}\mathrel{}}",
        ] {
            let written = convert(source, Format::LaTeX, Format::LaTeX).unwrap();
            let before = layout(&format!(r"\displaystyle {source}"));
            assert!(before[0] > empty[0] + 1.0, "{source} {before:?}");
            assert_eq!(
                layout(&format!(r"\displaystyle {written}")),
                before,
                "{source}"
            );
        }
    }

    #[test]
    fn invisible_limits_draw_alike_before_and_after_a_latex_pass() {
        let style = |display: bool| {
            if display {
                r"\displaystyle "
            } else {
                r"\textstyle "
            }
        };
        for &(source, _, expected) in INVISIBLE_WITH_CONTROLS {
            let written = convert(source, Format::LaTeX, Format::LaTeX).unwrap();
            assert_eq!(written, expected);
            for display in [true, false] {
                assert_eq!(
                    layout(&format!("{}{source}", style(display))),
                    layout(&format!("{}{written}", style(display))),
                    "{source:?} display {display}"
                );
            }
        }
    }

    #[test]
    fn blank_mathml_limits_draw_alike_before_and_after_a_latex_pass() {
        let dims = |parsed: mathema::ConvertResult, style| {
            let options = mathema::RenderOptions::default();
            let b = layout_expr(&parsed.expr(), style, &options).unwrap();
            [b.width, b.height, b.depth]
        };
        let empty = dims(
            mathema::from_latex(r"\sum_{} x").unwrap(),
            MathStyle::Display,
        );
        for source in mathml_blank_limits() {
            let latex = convert(&source, Format::MathML, Format::LaTeX).unwrap();
            for style in [MathStyle::Display, MathStyle::Text] {
                let read = dims(mathema::from_mathml(&source).unwrap(), style);
                let written = dims(mathema::from_latex(&latex).unwrap(), style);
                assert_eq!(read, written, "{source} {latex} {style:?}");
            }
            if source.contains("<munder>") {
                let read = dims(mathema::from_mathml(&source).unwrap(), MathStyle::Display);
                assert_eq!(read, empty, "{source}");
            }
        }
    }

    /// TeX sets a one-glyph `\mathop` on the math axis, which mathema does
    /// not (this is no limit's doing), and mathema's italic correction of
    /// `\mathop{XY}` before a superscript beside it is 0.1pt over pdfTeX's.
    fn known_difference(op: &str, limits: &str, beside: bool) -> bool {
        op == r"\mathop{X}" || (op == r"\mathop{XY}" && beside && limits.contains('^'))
    }

    #[test]
    fn layout_matches_tex() {
        let mut checked = 0;
        for &(display, op, placement, limits, pdftex, xetex) in TEX {
            let got = layout(&source(display, op, placement, limits));
            // Whether a limit sits beside the operator rather than over it.
            let beside = placement == r"\nolimits" || (!display && placement != r"\limits");
            if known_difference(op, limits, beside) {
                continue;
            }
            checked += 1;
            for (k, value) in got.into_iter().enumerate() {
                let off = (value - pdftex[k]).abs().min((value - xetex[k]).abs());
                assert!(
                    off < 0.02,
                    "{}: {got:?}, pdfTeX {pdftex:?}, XeTeX {xetex:?}",
                    source(display, op, placement, limits)
                );
            }
        }
        assert_eq!(checked, 280);
    }

    #[test]
    fn every_limit_that_draws_nothing_lays_out_as_the_empty_group() {
        let mut ops: Vec<(bool, &str, &str)> = TEX.iter().map(|r| (r.0, r.1, r.2)).collect();
        ops.dedup();
        assert_eq!(ops.len(), 80);
        for (display, op, placement) in ops {
            let none = layout(&source(display, op, placement, ""));
            for marker in ["_", "^"] {
                let empty = layout(&source(display, op, placement, &format!("{marker}{{}}")));
                assert_ne!(empty, none, "{op}{placement}{marker}{{}}");
                for limit in EMPTY_LIMITS.iter().chain(INVISIBLE_LIMITS) {
                    let limit = limit.replacen('_', marker, 1);
                    let got = layout(&source(display, op, placement, &limit));
                    assert_eq!(got, empty, "{}", source(display, op, placement, &limit));
                }
            }
        }
    }
}
