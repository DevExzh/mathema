//! Content MathML lowering keeps the semantic grouping that presentation
//! MathML cannot show by itself.

use mathema::error::{Config, Strictness};
use mathema::{Format, convert_with, from_latex, from_mathml_with};

fn latex(body: &str) -> String {
    let source = format!("<math>{body}</math>");
    convert_with(
        &source,
        Format::MathML,
        Format::LaTeX,
        &Config::default().with_strictness(Strictness::Lenient),
    )
    .unwrap()
}

#[test]
fn content_subtraction_keeps_right_associativity_boundary() {
    let output =
        latex("<apply><minus/><ci>a</ci><apply><minus/><ci>b</ci><ci>c</ci></apply></apply>");
    assert!(output.contains("a- \\left( b-c \\right)"), "{output}");
}

#[test]
fn content_negative_power_base_is_visibly_grouped() {
    let output = latex("<apply><power/><cn>-2</cn><cn>2</cn></apply>");
    assert!(output.contains("\\left( -2 \\right)"), "{output}");
    assert!(output.contains("^{2}"), "{output}");
}

#[test]
fn content_sum_used_as_factor_is_fenced() {
    let output = latex(
        "<apply><times/><apply><sum/><bvar><ci>i</ci></bvar>\
         <lowlimit><cn>1</cn></lowlimit><uplimit><ci>n</ci></uplimit><ci>i</ci></apply>\
         <ci>x</ci></apply>",
    );
    assert!(output.contains("\\left( \\sum"), "{output}");
    assert!(output.contains("\\right)"), "{output}");
}

#[test]
fn content_logic_sets_and_relations_keep_nested_boundaries() {
    let logic = latex("<apply><and/><apply><or/><ci>a</ci><ci>b</ci></apply><ci>c</ci></apply>");
    assert!(
        logic.contains("\\left( a\\vee b \\right)\\wedge c"),
        "{logic}"
    );

    let set_difference =
        latex("<apply><setdiff/><ci>A</ci><apply><setdiff/><ci>B</ci><ci>C</ci></apply></apply>");
    assert!(
        set_difference.contains("A\\setminus \\left( B\\setminus C \\right)"),
        "{set_difference}"
    );

    let relation = latex("<apply><eq/><apply><eq/><ci>a</ci><ci>b</ci></apply><ci>c</ci></apply>");
    assert!(relation.contains("\\left( a=b \\right)= c"), "{relation}");
}

#[test]
fn content_derivative_uses_bvar_degree_and_mixed_order() {
    let second =
        latex("<apply><diff/><bvar><ci>x</ci><degree><cn>2</cn></degree></bvar><ci>f</ci></apply>");
    assert!(second.contains("\\frac{d^{2}}"), "{second}");
    assert!(second.contains("x}^{2}"), "{second}");

    let mixed = latex(
        "<apply><partialdiff/><bvar><ci>x</ci></bvar><bvar><ci>y</ci></bvar>\
         <ci>f</ci></apply>",
    );
    assert!(mixed.contains("\\frac{{\\partial}^{2}"), "{mixed}");
    assert!(mixed.contains("\\partial x\\partial y"), "{mixed}");
}

#[test]
fn content_derivative_preserves_large_order_and_reports_missing_bvar() {
    let overflow = latex(
        "<apply><partialdiff/><bvar><ci>x</ci><degree><cn>4294967295</cn></degree></bvar>\
         <bvar><ci>y</ci><degree><cn>1</cn></degree></bvar><ci>f</ci></apply>",
    );
    assert!(overflow.contains("4294967295+ 1"), "{overflow}");

    let missing_bvar = from_mathml_with(
        "<math><apply><diff/><degree><cn>2</cn></degree><ci>f</ci></apply></math>",
        &Config::default().with_strictness(Strictness::Lenient),
    )
    .unwrap();
    assert!(
        missing_bvar
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("degree")
                && diagnostic.message.contains("bound variable"))
    );
}

#[test]
fn content_diff_without_bvar_keeps_the_standard_prime_form() {
    let parsed = from_mathml_with(
        "<math><apply><diff/><ci>f</ci></apply></math>",
        &Config::default(),
    )
    .unwrap();
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    let output = parsed.to_latex().unwrap();
    assert!(
        output.contains("f") && output.contains(r"\prime"),
        "{output}"
    );
}

#[test]
fn content_partialdiff_function_form_keeps_indices_and_function() {
    let parsed = from_mathml_with(
        "<math><apply><partialdiff/><list><cn>1</cn><cn>1</cn><cn>3</cn></list>\
         <ci type=\"function\">f</ci></apply></math>",
        &Config::default(),
    )
    .unwrap();
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    let output = parsed.to_latex().unwrap();
    assert!(
        output.contains("D") && output.contains("1") && output.contains("3"),
        "{output}"
    );
    assert!(output.contains("f"), "function body was dropped: {output}");
}

#[test]
fn content_partialdiff_function_form_groups_a_compound_body() {
    let parsed = from_mathml_with(
        "<math><apply><partialdiff/><list><cn>1</cn></list>\
         <apply><plus/><ci>f</ci><ci>g</ci></apply></apply></math>",
        &Config::default(),
    )
    .unwrap();
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    let output = parsed.to_latex().unwrap();
    assert!(
        output.contains("D_{1}") && output.contains("f") && output.contains("g"),
        "{output}"
    );
    assert!(
        output.contains(r"\left(") && output.contains(r"\right)"),
        "{output}"
    );
}

#[test]
fn content_partialdiff_without_indices_reports_loss() {
    let parsed = from_mathml_with(
        "<math><apply><partialdiff/><ci>f</ci></apply></math>",
        &Config::default(),
    )
    .unwrap();
    assert!(
        parsed
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("function index list")),
        "missing partialdiff indices must be diagnosed: {:?}",
        parsed.diagnostics()
    );
}

#[test]
fn content_integral_retains_interval_and_domain_qualifiers() {
    let interval =
        latex("<apply><int/><interval><cn>0</cn><cn>1</cn></interval><ci>f</ci></apply>");
    // A closed interval is the integral's range (MathML 3 §4.3.5.1).
    assert!(interval.contains("_{0}^{1}"), "{interval}");

    let domain = latex(
        "<apply><int/><domainofapplication><ci>D</ci></domainofapplication>\
         <bvar><ci>x</ci></bvar><ci>f</ci></apply>",
    );
    assert!(domain.contains("x\\in D"), "{domain}");

    let half_open = latex(
        "<apply><int/><interval closure=\"open-closed\"><cn>0</cn><cn>1</cn></interval>\
         <ci>f</ci></apply>",
    );
    assert!(half_open.contains("\\left( 0,1 \\right]"), "{half_open}");

    let unsupported = from_mathml_with(
        "<math><apply><int/><interval closure=\"invalid\"><cn>0</cn><cn>1</cn></interval>\
         <ci>f</ci></apply></math>",
        &Config::default().with_strictness(Strictness::Lenient),
    )
    .unwrap();
    assert!(
        unsupported
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("interval closure"))
    );
}

#[test]
fn content_based_integer_keeps_a_visible_radix() {
    let output = latex(r#"<cn type="integer" base="16">FF</cn>"#);
    assert!(output.contains("FF") && output.contains("16"), "{output}");
    assert!(output.contains("_{16}"), "{output}");
    let roundtrip = from_latex(&output).unwrap().to_mathml().unwrap();
    assert!(
        roundtrip.contains("<mtext>FF</mtext>") && roundtrip.contains("<mn>16</mn>"),
        "{roundtrip}"
    );

    let parsed = from_mathml_with(
        r#"<math><cn type="integer" base="16">FF</cn></math>"#,
        &Config::default(),
    )
    .unwrap();
    assert_eq!(parsed.to_latex().unwrap(), output);
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    let repeated = latex(r#"<cn base="16">FF</cn>"#);
    assert!(
        repeated.contains("FF") && repeated.contains("16"),
        "{repeated}"
    );
    let decimal = from_mathml_with(
        r#"<math><cn type="real" base="10">2</cn></math>"#,
        &Config::default(),
    )
    .unwrap();
    assert!(
        decimal.diagnostics().is_empty(),
        "{:?}",
        decimal.diagnostics()
    );
    let malformed = from_mathml_with(
        r#"<math><cn type="integer" base="16">F<sep/><sep/>F</cn></math>"#,
        &Config::default(),
    )
    .unwrap();
    assert!(
        malformed
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("separated part")),
        "{:?}",
        malformed.diagnostics()
    );
}

#[test]
fn content_polar_complex_keeps_modulus_and_argument_boundary() {
    let source = r#"<cn type="complex-polar">2<sep/>3</cn>"#;
    let output = latex(source);
    assert!(output.contains("\\angle"), "{output}");
    assert!(output.contains('2') && output.contains('3'), "{output}");
    let builder = from_mathml_with(&format!("<math>{source}</math>"), &Config::default())
        .unwrap()
        .to_latex()
        .unwrap();
    assert!(builder.contains("\\angle"), "{builder}");
}

#[test]
fn content_unsupported_semantics_are_diagnosed_on_builder_and_one_shot_paths() {
    let config = Config::default().with_strictness(Strictness::Lenient);
    let cases = [
        (
            r#"<math><cn type="real" base="2">2</cn></math>"#,
            "numeric-base",
        ),
        (
            r#"<math><apply><bind><plus/><bvar><ci>x</ci></bvar><ci>x</ci></bind></apply></math>"#,
            "bind",
        ),
        (r#"<math><apply><share/><ci>x</ci></apply></math>"#, "share"),
        (
            r#"<math><apply><codomain/><ci>f</ci><ci>D</ci></apply></math>"#,
            "codomain",
        ),
    ];
    for (source, marker) in cases {
        let builder = from_mathml_with(source, &config).unwrap();
        assert!(
            builder
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.message.contains(marker)),
            "builder diagnostics for {marker}: {:?}",
            builder.diagnostics()
        );
        let (_, diagnostics) = mathema::convert_with_config_and_diagnostics(
            source,
            Format::MathML,
            Format::LaTeX,
            &config,
        )
        .unwrap();
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(marker)),
            "one-shot diagnostics for {marker}: {diagnostics:?}"
        );
    }
}

fn lenient(body: &str) -> mathema::ConvertResult {
    from_mathml_with(
        &format!("<math>{body}</math>"),
        &Config::default().with_strictness(Strictness::Lenient),
    )
    .unwrap()
}

fn messages(result: &mathema::ConvertResult) -> Vec<String> {
    result
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
        .collect()
}

#[test]
fn content_unknown_operator_is_a_named_function_with_a_located_warning() {
    let source = "<math><apply><foobar/><ci>x</ci></apply></math>";
    let result = from_mathml_with(
        source,
        &Config::default().with_strictness(Strictness::Lenient),
    )
    .unwrap();
    let latex = result.to_latex().unwrap();
    assert!(latex.contains("\\operatorname{foobar}"), "{latex}");
    assert!(latex.contains('x'), "{latex}");
    let mathml = result.to_mathml().unwrap();
    assert!(mathml.contains("foobar"), "{mathml}");
    let diagnostic = result
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.message.contains("foobar"))
        .expect("the unknown operator is reported");
    let span = diagnostic.span.expect("the warning points at the element");
    assert_eq!(&source[span.start..span.end], "<foobar/>");
}

/// Element names that are not Content MathML operators, in operator and in
/// operand position: each stays visible by name and is reported.
#[test]
fn content_every_unrecognised_operator_token_is_reported() {
    for name in [
        "foobar",
        "my-op",
        "op.v2",
        "nthroot",
        "sqrt",
        "integral",
        "summation",
        "qvar",
        "arctan2",
        "Laplacian",
    ] {
        // A wrapper with content in an operand position keeps the content
        // and is reported, but has no operator name to show.
        let wrapper = lenient(&format!(
            "<apply><plus/><{name}><ci>x</ci></{name}><ci>y</ci></apply>"
        ));
        let output = wrapper.to_latex().unwrap();
        assert!(output.contains('x') && output.contains('y'), "{output}");
        assert!(
            messages(&wrapper)
                .iter()
                .any(|message| message.contains(&format!("<{name}>"))),
            "{:?}",
            messages(&wrapper)
        );
        for body in [
            format!("<apply><{name}/><ci>x</ci><ci>y</ci></apply>"),
            format!("<apply><{name}><ci>x</ci></{name}><ci>y</ci></apply>"),
            format!("<apply><plus/><{name}/><ci>x</ci><ci>y</ci></apply>"),
            format!("<set><{name}/><ci>x</ci><ci>y</ci></set>"),
            format!("<apply><sum/><bvar><ci>x</ci></bvar><{name}/><ci>y</ci></apply>"),
        ] {
            let result = lenient(&body);
            let latex = result.to_latex().unwrap();
            let shown = name.replace('-', "{-}");
            assert!(
                latex.contains(&format!("\\operatorname{{{name}}}"))
                    || latex.contains(&format!("\\operatorname{{{shown}}}")),
                "{body}: {latex}"
            );
            assert!(
                latex.contains('x') && latex.contains('y'),
                "{body}: {latex}"
            );
            assert!(
                messages(&result)
                    .iter()
                    .any(|message| message.contains(&format!("<{name}>"))),
                "{body}: {:?}",
                messages(&result)
            );
        }
    }
}

/// Every operator of MathML 3 chapter 4 keeps both operands and shows
/// itself; the ones without a special form use their name.
#[test]
fn content_every_operator_token_keeps_its_operands_and_identity() {
    for token in [
        "plus",
        "minus",
        "times",
        "divide",
        "power",
        "root",
        "rem",
        "quotient",
        "max",
        "min",
        "gcd",
        "lcm",
        "factorial",
        "abs",
        "floor",
        "ceiling",
        "conjugate",
        "real",
        "imaginary",
        "arg",
        "exp",
        "ln",
        "log",
        "sin",
        "cos",
        "tan",
        "sec",
        "csc",
        "cot",
        "sinh",
        "cosh",
        "tanh",
        "sech",
        "csch",
        "coth",
        "arcsin",
        "arccos",
        "arctan",
        "arccot",
        "arcsec",
        "arccsc",
        "arcsinh",
        "arccosh",
        "arctanh",
        "arccoth",
        "arcsech",
        "arccsch",
        "eq",
        "neq",
        "lt",
        "gt",
        "leq",
        "geq",
        "equivalent",
        "approx",
        "factorof",
        "tendsto",
        "and",
        "or",
        "xor",
        "not",
        "implies",
        "forall",
        "exists",
        "in",
        "notin",
        "subset",
        "prsubset",
        "notsubset",
        "notprsubset",
        "union",
        "intersect",
        "setdiff",
        "cartesianproduct",
        "compose",
        "int",
        "sum",
        "product",
        "limit",
        "diff",
        "partialdiff",
        "grad",
        "divergence",
        "curl",
        "laplacian",
        "determinant",
        "transpose",
        "inverse",
        "ident",
        "vectorproduct",
        "scalarproduct",
        "outerproduct",
        "selector",
        "domain",
        "codomain",
        "image",
        "mean",
        "sdev",
        "variance",
        "median",
        "mode",
        "moment",
        "card",
    ] {
        let body = format!("<apply><{token}/><ci>p</ci><ci>q</ci></apply>");
        let result = lenient(&body);
        let latex = result.to_latex().unwrap();
        assert!(
            latex.contains('p') && latex.contains('q'),
            "{token}: {latex}"
        );
        // `times` is the invisible times U+2062, written as an empty atom.
        if token == "times" {
            continue;
        }
        // Something besides the two operands and grouping is written.
        let rest = latex
            .replace("\\mathord{}", "")
            .replace("\\left(", "")
            .replace("\\right)", "")
            .replace(['p', 'q', ',', ' ', '{', '}'], "");
        assert!(!rest.is_empty(), "{token} vanished: {latex}");
    }
}

#[test]
fn content_multi_bvar_sum_keeps_every_index() {
    let output =
        latex("<apply><sum/><bvar><ci>i</ci></bvar><bvar><ci>j</ci></bvar><ci>a</ci></apply>");
    assert!(output.contains("\\sum_{i,j}"), "{output}");

    let bounded = latex(
        "<apply><sum/><bvar><ci>i</ci></bvar><bvar><ci>j</ci></bvar>\
         <lowlimit><cn>1</cn></lowlimit><uplimit><ci>n</ci></uplimit><ci>a</ci></apply>",
    );
    assert!(bounded.contains("{i,j}= 1"), "{bounded}");
    assert!(bounded.contains("^n"), "{bounded}");
}

#[test]
fn content_condition_and_domain_join_the_limits() {
    let both = lenient(
        "<apply><sum/><bvar><ci>i</ci></bvar><lowlimit><cn>0</cn></lowlimit>\
         <uplimit><ci>n</ci></uplimit><condition><apply><neq/><ci>i</ci><cn>3</cn></apply>\
         </condition><ci>a</ci></apply>",
    );
    let output = both.to_latex().unwrap();
    assert!(output.contains("i= 0"), "{output}");
    assert!(output.contains("i\\neq 3"), "{output}");
    assert!(both.diagnostics().is_empty(), "{:?}", messages(&both));

    let domain = latex(
        "<apply><product/><bvar><ci>x</ci></bvar><domainofapplication><ci>D</ci>\
         </domainofapplication><ci>x</ci></apply>",
    );
    assert!(domain.contains("\\prod_{x\\in D}"), "{domain}");

    let integral = latex(
        "<apply><int/><bvar><ci>x</ci></bvar><condition><apply><gt/><ci>x</ci><cn>0</cn>\
         </apply></condition><ci>f</ci></apply>",
    );
    assert!(integral.contains("x> 0"), "{integral}");
    assert!(integral.contains("dx"), "{integral}");

    let limit = latex(
        "<apply><limit/><bvar><ci>x</ci></bvar><lowlimit><cn>0</cn></lowlimit>\
         <condition><apply><gt/><ci>x</ci><cn>0</cn></apply></condition><ci>f</ci></apply>",
    );
    assert!(limit.contains("x\\rightarrow 0"), "{limit}");
    assert!(limit.contains("x> 0"), "{limit}");
}

#[test]
fn content_qualified_nary_operators_become_big_operators() {
    let union = latex(
        "<apply><union/><bvar><ci>i</ci></bvar><lowlimit><cn>0</cn></lowlimit>\
         <uplimit><ci>n</ci></uplimit><ci>A</ci></apply>",
    );
    assert!(union.contains("\\bigcup_{i= 0}^n"), "{union}");

    let max = lenient(
        "<apply><max/><bvar><ci>x</ci></bvar><condition><apply><in/><ci>x</ci><ci>S</ci>\
         </apply></condition><ci>x</ci></apply>",
    );
    let output = max.to_latex().unwrap();
    assert!(output.contains("\\max_{x,{x\\in S}}"), "{output}");
    assert!(max.diagnostics().is_empty(), "{:?}", messages(&max));
}

#[test]
fn content_interval_is_an_operand_unless_the_operator_ranges() {
    let operand = latex(
        "<apply><times/><ci>W</ci><interval closure=\"open\"><cn>2</cn><ci>k</ci></interval></apply>",
    );
    assert!(operand.contains("\\left( 2,k \\right)"), "{operand}");
    assert!(!operand.contains("prod"), "{operand}");

    let sum = latex(
        "<apply><sum/><bvar><ci>i</ci></bvar><interval><cn>1</cn><ci>n</ci></interval>\
         <ci>i</ci></apply>",
    );
    assert!(sum.contains("\\sum_{i= 1}^n"), "{sum}");
}

#[test]
fn content_set_builder_lambda_and_bind_keep_their_qualifiers() {
    let set = latex(
        "<set><bvar><ci>x</ci></bvar><condition><apply><lt/><ci>x</ci><cn>5</cn></apply>\
         </condition></set>",
    );
    assert!(set.contains("x\\mid {x< 5}"), "{set}");

    let lambda = latex(
        "<lambda><bvar><ci>x</ci></bvar><domainofapplication><reals/></domainofapplication>\
         <apply><sin/><ci>x</ci></apply></lambda>",
    );
    assert!(lambda.contains("\\lambda {x\\in"), "{lambda}");
    assert!(lambda.contains("\\sin"), "{lambda}");

    let bind = lenient(
        "<bind><forall/><bvar><ci>x</ci></bvar><apply><geq/><ci>x</ci><cn>0</cn></apply></bind>",
    );
    let output = bind.to_latex().unwrap();
    assert!(output.contains("\\forall x"), "{output}");
    assert!(output.contains("x\\geq 0"), "{output}");
    assert!(bind.diagnostics().is_empty(), "{:?}", messages(&bind));

    let quantified = latex(
        "<apply><exists/><bvar><ci>x</ci></bvar><domainofapplication><reals/>\
         </domainofapplication><apply><eq/><ci>x</ci><cn>0</cn></apply></apply>",
    );
    assert!(quantified.contains("\\exists {x\\in"), "{quantified}");
}

#[test]
fn content_unused_qualifiers_and_extra_operands_are_reported() {
    let divide = lenient("<apply><divide/><degree><cn>3</cn></degree><ci>a</ci><ci>b</ci></apply>");
    assert!(
        messages(&divide)
            .iter()
            .any(|message| message.contains("<degree> is not used by <divide>")),
        "{:?}",
        messages(&divide)
    );

    let arity = lenient("<apply><divide/><ci>a</ci><ci>b</ci><ci>c</ci></apply>");
    let output = arity.to_latex().unwrap();
    assert!(output.contains('c'), "{output}");
    assert!(
        messages(&arity)
            .iter()
            .any(|message| message.contains("<divide> expects 2 operands")),
        "{:?}",
        messages(&arity)
    );

    let sum = lenient("<apply><sum/><bvar><ci>i</ci></bvar><ci>a</ci><ci>b</ci></apply>");
    let output = sum.to_latex().unwrap();
    assert!(output.contains('a') && output.contains('b'), "{output}");
    assert!(
        messages(&sum)
            .iter()
            .any(|message| message.contains("<sum> expects 1 operand")),
        "{:?}",
        messages(&sum)
    );

    let unary_relation = lenient("<apply><eq/><ci>a</ci></apply>");
    let output = unary_relation.to_latex().unwrap();
    assert!(output.contains("\\operatorname{eq}"), "{output}");
    assert!(!unary_relation.diagnostics().is_empty());

    let repeated = lenient(
        "<apply><sum/><bvar><ci>i</ci></bvar><lowlimit><cn>0</cn></lowlimit>\
         <lowlimit><cn>1</cn></lowlimit><ci>i</ci></apply>",
    );
    let output = repeated.to_latex().unwrap();
    assert!(output.contains('0') && output.contains('1'), "{output}");
    assert!(
        messages(&repeated)
            .iter()
            .any(|message| message.contains("<lowlimit> is repeated")),
        "{:?}",
        messages(&repeated)
    );
}

#[test]
fn content_strict_csymbols_map_to_their_operators() {
    let plus = lenient("<apply><csymbol cd=\"arith1\">plus</csymbol><ci>a</ci><ci>b</ci></apply>");
    assert!(plus.to_latex().unwrap().contains("a+ b"));
    assert!(plus.diagnostics().is_empty(), "{:?}", messages(&plus));

    let member = latex(
        "<apply><csymbol cd=\"set1\">in</csymbol><ci>z</ci>\
         <csymbol cd=\"setname1\">C</csymbol></apply>",
    );
    assert!(member.contains("z\\in"), "{member}");

    let forall = latex(
        "<bind><csymbol cd=\"quant1\">forall</csymbol><bvar><ci>x</ci></bvar>\
         <apply><csymbol cd=\"relation1\">eq</csymbol><ci>x</ci><ci>x</ci></apply></bind>",
    );
    assert!(forall.contains("\\forall x"), "{forall}");

    let unknown = lenient("<apply><csymbol cd=\"foo\">bar</csymbol><ci>a</ci></apply>");
    assert!(unknown.to_latex().unwrap().contains("bar"));
    assert!(!unknown.diagnostics().is_empty());
}

#[test]
fn content_tendsto_direction_and_moment_are_shown() {
    let above = latex(
        "<apply><limit/><bvar><ci>x</ci></bvar><condition><apply><tendsto type=\"above\"/>\
         <ci>x</ci><cn>0</cn></apply></condition><ci>f</ci></apply>",
    );
    assert!(above.contains("0^+"), "{above}");

    let moment = latex(
        "<apply><moment/><degree><cn>3</cn></degree><momentabout><ci>p</ci></momentabout>\
         <ci>X</ci></apply>",
    );
    assert!(moment.contains("X^{3}"), "{moment}");
    assert!(moment.contains("_p"), "{moment}");
}

#[test]
fn content_piecewise_and_matrix_strays_are_reported() {
    let piecewise = lenient(
        "<piecewise><piece><cn>1</cn><ci>c</ci><ci>extra</ci></piece><ci>stray</ci>\
         <otherwise><cn>0</cn></otherwise></piecewise>",
    );
    let output = piecewise.to_latex().unwrap();
    assert!(
        output.contains("extra") && output.contains("stray"),
        "{output}"
    );
    let messages = messages(&piecewise);
    assert!(
        messages
            .iter()
            .any(|message| message.contains("<piece> expects 2")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("<piecewise> holds <ci>")),
        "{messages:?}"
    );

    let matrix = lenient("<matrix><matrixrow><cn>1</cn></matrixrow><ci>z</ci></matrix>");
    assert!(
        matrix
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("<matrix> holds <ci>"))
    );
}

#[test]
fn content_text_head_and_redefined_operators_are_kept_or_reported() {
    let text_head = latex("<apply>f<ci>x</ci></apply>");
    assert!(
        text_head.contains('f') && text_head.contains('x'),
        "{text_head}"
    );

    let redefined = lenient(
        "<apply><plus definitionURL=\"http://example.org/tropical\"/><ci>a</ci><ci>b</ci></apply>",
    );
    assert!(
        messages(&redefined)
            .iter()
            .any(|message| message.contains("definitionURL")),
        "{:?}",
        messages(&redefined)
    );
}

#[test]
fn content_qualifier_details_survive() {
    // An integral's lower limit is the bound alone; its variable is in `dx`.
    let integral = latex(
        "<apply><int/><bvar><ci>x</ci><degree><cn>2</cn></degree></bvar>\
         <lowlimit><ci>a</ci></lowlimit><ci>f</ci></apply>",
    );
    assert!(!integral.contains("x= a"), "{integral}");
    assert!(integral.contains("^{2}"), "{integral}");

    let two = lenient("<apply><sum/><bvar><ci>i</ci><ci>j</ci></bvar><ci>a</ci></apply>");
    let output = two.to_latex().unwrap();
    assert!(output.contains('i') && output.contains('j'), "{output}");
    assert!(
        messages(&two)
            .iter()
            .any(|message| message.contains("more than one variable"))
    );

    let unary_divide = lenient("<apply><divide/><ci>a</ci></apply>");
    assert!(
        unary_divide
            .to_latex()
            .unwrap()
            .contains("\\operatorname{divide}")
    );

    let forall = latex(
        "<apply><forall/><bvar><ci>x</ci></bvar><condition><apply><gt/><ci>x</ci><cn>0</cn>\
         </apply></condition><ci>P</ci></apply>",
    );
    assert!(forall.contains("x> 0"), "{forall}");

    let interval = latex("<vector>a<ci>b</ci></vector>");
    assert!(
        interval.contains('a') && interval.contains('b'),
        "{interval}"
    );

    let text = latex("<set>a<ci>b</ci></set>");
    assert!(text.contains('a') && text.contains('b'), "{text}");

    let list = latex("<list><interval><cn>0</cn><cn>1</cn></interval></list>");
    assert!(list.contains("0,1") && !list.contains("\\mid"), "{list}");

    // A name that is not an XML name is not shown as an operator.
    let malformed = lenient("<apply><plus/><1x/><ci>y</ci></apply>");
    assert!(!malformed.to_latex().unwrap().contains("operatorname"));
    assert!(
        messages(&malformed)
            .iter()
            .any(|message| message.contains("malformed MathML element name"))
    );
}

/// Read the visible text of one output slot (including nested scripts).
fn xml_text(xml: &str, element: &str) -> String {
    let doc = roxmltree::Document::parse(xml).unwrap();
    doc.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == element)
        .unwrap_or_else(|| panic!("missing {element} in {xml}"))
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect()
}

#[test]
fn interval_valued_bodies_keep_their_position() {
    let var = "<bvar><ci>x</ci></bvar>";
    let interval = "<interval><cn>0</cn><ci>x</ci></interval>";
    for body in [
        format!("<lambda>{var}{interval}</lambda>"),
        format!("<bind><csymbol cd=\"fns1\">lambda</csymbol>{var}{interval}</bind>"),
    ] {
        let parsed = lenient(&body);
        assert_eq!(xml_text(&parsed.to_mathml().unwrap(), "math"), "λx.[0,x]");
    }
    let union = lenient(&format!(
        "<apply><union/>{var}<domainofapplication><ci>S</ci></domainofapplication>{interval}</apply>"
    ));
    let omml = union.to_omml().unwrap();
    assert_eq!(xml_text(&omml, "sub"), "x∈S");
    assert_eq!(xml_text(&omml, "e"), "0,x");
    assert!(omml.contains(r#"<m:begChr m:val="[""#), "{omml}");

    let set = lenient(&format!(
        "<set>{var}<condition><ci>P</ci></condition>{interval}</set>"
    ));
    assert!(xml_text(&set.to_mathml().unwrap(), "math").starts_with("{[0,x]∣"));
}

#[test]
fn binder_domains_restrict_the_variable() {
    let body = "<apply><eq/><ci>x</ci><cn>0</cn></apply>";
    for (open, close, symbol, separator) in [
        ("<apply><forall/>", "</apply>", "∀", ":"),
        ("<apply><exists/>", "</apply>", "∃", ":"),
        ("<lambda>", "</lambda>", "λ", "."),
    ] {
        for (range, expected) in [
            ("<interval><cn>0</cn><cn>1</cn></interval>", "x∈[0,1]"),
            (
                "<lowlimit><cn>0</cn></lowlimit><uplimit><cn>1</cn></uplimit>",
                "0≤x≤1",
            ),
            ("<lowlimit><cn>0</cn></lowlimit>", "0≤x"),
            ("<uplimit><cn>1</cn></uplimit>", "x≤1"),
        ] {
            let parsed = lenient(&format!(
                "{open}<bvar><ci>x</ci></bvar>{range}{body}{close}"
            ));
            assert_eq!(
                xml_text(&parsed.to_mathml().unwrap(), "math"),
                format!("{symbol}{expected}{separator}x=0")
            );
        }
    }
}

#[test]
fn condition_preserves_binding_scope() {
    let condition = "<condition><apply><eq/><ci>i</ci><ci>j</ci></apply></condition>";
    for (extra, expected) in [("", "i,i=j"), ("<bvar><ci>j</ci></bvar>", "i,j,i=j")] {
        let sum = lenient(&format!(
            "<apply><sum/><bvar><ci>i</ci></bvar>{extra}{condition}<cn>1</cn></apply>"
        ));
        let omml = sum.to_omml().unwrap();
        assert_eq!(xml_text(&omml, "sub"), expected);
        assert_eq!(xml_text(&omml, "e"), "1");
    }
    for tag in ["set", "list"] {
        let set = lenient(&format!("<{tag}><bvar><ci>i</ci></bvar><cn>1</cn></{tag}>"));
        assert!(xml_text(&set.to_mathml().unwrap(), "math").contains("1∣i"));
    }
}

#[test]
fn wrapped_unknown_operators_keep_their_name() {
    for wrapper in ["semantics", "fn"] {
        let parsed = lenient(&format!(
            "<apply><{wrapper}><unknownfun/></{wrapper}><ci>x</ci></apply>"
        ));
        let omml = parsed.to_omml().unwrap();
        assert_eq!(xml_text(&omml, "fName"), "unknownfun");
        assert_eq!(xml_text(&omml, "e"), "x");
        assert!(messages(&parsed).iter().any(|m| m.contains("<unknownfun>")));
    }
}

#[test]
fn strict_minus_preserves_identity_and_arity() {
    let unary = r#"<csymbol cd="arith1">unary_minus</csymbol>"#;
    let binary = r#"<csymbol cd="arith1">minus</csymbol>"#;
    let arg = "<ci>x</ci>";
    assert_ne!(latex(unary), latex(binary));
    assert_ne!(
        latex(&format!("<apply><ci>f</ci>{unary}</apply>")),
        latex(&format!("<apply><ci>f</ci>{binary}</apply>"))
    );
    let neg = lenient(&format!("<apply>{unary}{arg}</apply>"));
    assert_eq!(xml_text(&neg.to_mathml().unwrap(), "math"), "−x");
    assert!(neg.diagnostics().is_empty());
    for (head, args, name, count) in [
        (unary, "<ci>x</ci><ci>y</ci>", "unary_minus", 1),
        (binary, arg, "minus", 2),
    ] {
        let parsed = lenient(&format!("<apply>{head}{args}</apply>"));
        assert_eq!(xml_text(&parsed.to_omml().unwrap(), "fName"), name);
        assert!(
            messages(&parsed)
                .iter()
                .any(|m| m.contains(name) && m.contains(&format!("expects {count}")))
        );
    }
}

#[test]
fn partialdiff_keeps_total_and_local_degrees() {
    let parsed = lenient(
        "<apply><partialdiff/><bvar><ci>x</ci><degree><ci>m</ci></degree></bvar>\
        <degree><ci>k</ci></degree><ci>f</ci></apply>",
    );
    let omml = parsed.to_omml().unwrap();
    assert_eq!(xml_text(&omml, "num"), "∂k");
    assert_eq!(xml_text(&omml, "den"), "∂xm");
}

#[test]
fn partialdiff_requires_a_content_list_for_indices() {
    let parsed =
        lenient("<apply><partialdiff/><interval><cn>1</cn><cn>2</cn></interval><ci>f</ci></apply>");
    assert!(
        messages(&parsed)
            .iter()
            .any(|m| m.contains("function index list"))
    );
    let extra = lenient(
        "<apply><partialdiff/><degree><ci>k</ci></degree><list><cn>1</cn></list><ci>f</ci></apply>",
    );
    assert!(
        messages(&extra)
            .iter()
            .any(|m| m.contains("degree") && m.contains("partialdiff"))
    );
}

#[test]
fn indexed_compound_body_is_fenced() {
    let parsed = lenient(
        "<apply><plus/><bvar><ci>i</ci></bvar><apply><plus/><ci>i</ci><cn>1</cn></apply></apply>",
    );
    let tex = parsed.to_latex().unwrap();
    assert!(tex.contains(r"\left(") && tex.contains(r"\right)"), "{tex}");
    assert_eq!(xml_text(&parsed.to_mathml().unwrap(), "math"), "∑i(i+1)");
    assert!(parsed.to_omml().unwrap().contains("<m:e><m:d>"));
}

#[test]
fn applied_composition_has_visible_fences() {
    let parsed = lenient("<apply><apply><compose/><ci>f</ci><ci>g</ci></apply><ci>x</ci></apply>");
    assert_eq!(xml_text(&parsed.to_mathml().unwrap(), "math"), "(f∘g)⁡(x)");
    let omml = parsed.to_omml().unwrap();
    assert!(
        omml.contains("<m:fName><m:d>") && omml.contains("</m:fName><m:e><m:d>"),
        "{omml}"
    );
}

fn parse_on_limited_stack(source: String) -> mathema::error::Result<mathema::ConvertResult> {
    #[cfg(debug_assertions)]
    const STACK_BYTES: usize = 2 * 1024 * 1024;
    #[cfg(not(debug_assertions))]
    const STACK_BYTES: usize = 256 * 1024;

    std::thread::Builder::new()
        .stack_size(STACK_BYTES)
        .spawn(move || from_mathml_with(&source, &Config::default()))
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn presentation_and_content_parse_at_the_depth_limit() {
    // A fragment can use all 128 levels for containers. Declare a namespace at
    // the leaf to exercise XML scope tracking throughout the descent.
    for (open, leaf, close, marker) in [
        (
            r#"<mstyle mathsize="12pt"><mi>y</mi>"#,
            r#"<mi xmlns="http://www.w3.org/1998/Math/MathML">x</mi>"#,
            "</mstyle>",
            ">y</mi>",
        ),
        // Fractions and rows, whose child loops the presentation reader
        // nests once per level.
        (
            "<mfrac><mi>y</mi>",
            r#"<mi xmlns="http://www.w3.org/1998/Math/MathML">x</mi>"#,
            "</mfrac>",
            "<mfrac>",
        ),
        (
            "<mrow><mi>y</mi>",
            r#"<mi xmlns="http://www.w3.org/1998/Math/MathML">x</mi>"#,
            "</mrow>",
            ">y</mi>",
        ),
        (
            "<apply><conjugate/>",
            r#"<ci xmlns="http://www.w3.org/1998/Math/MathML">x</ci>"#,
            "</apply>",
            "<mover",
        ),
        // Enclosures, whose notations are read once per level.
        (
            r#"<menclose notation="box">"#,
            r#"<mi xmlns="http://www.w3.org/1998/Math/MathML">x</mi>"#,
            "</menclose>",
            "<menclose",
        ),
    ] {
        for count in [128, 129] {
            let source = format!("{}{leaf}{}", open.repeat(count), close.repeat(count));
            let parsed = parse_on_limited_stack(source);
            if count == 128 {
                let xml = parsed.unwrap().to_mathml().unwrap();
                assert_eq!(xml.matches(marker).count(), count, "{open}");
            } else {
                assert!(
                    parsed
                        .unwrap_err()
                        .to_string()
                        .contains("maximum nesting depth (128)")
                );
            }
        }
    }
}

#[test]
fn strict_bind_and_lambda_have_the_same_depth_limit() {
    // The math root consumes the first level, leaving 127 for bindings.
    for count in [64, 127, 128] {
        for (tag, head) in [
            ("lambda", ""),
            ("bind", r#"<csymbol cd="fns1">lambda</csymbol>"#),
        ] {
            let open = format!("<{tag}>{head}<bvar><ci>x</ci></bvar>").repeat(count);
            let close = format!("</{tag}>").repeat(count);
            let parsed = parse_on_limited_stack(format!("<math>{open}<ci>x</ci>{close}</math>"));
            if count == 128 {
                assert!(
                    parsed
                        .unwrap_err()
                        .to_string()
                        .contains("maximum nesting depth (128)")
                );
            } else {
                let latex = parsed.unwrap().to_latex().unwrap();
                assert_eq!(latex.matches(r"\lambda").count(), count, "{tag}");
            }
        }
    }
}

#[test]
fn repeated_domains_form_an_intersection() {
    let parsed = lenient(
        "<apply><sum/><bvar><ci>i</ci></bvar><domainofapplication><ci>A</ci></domainofapplication>\
        <domainofapplication><ci>B</ci></domainofapplication><ci>i</ci></apply>",
    );
    assert_eq!(xml_text(&parsed.to_omml().unwrap(), "sub"), "i∈A∩B");
    assert!(parsed.diagnostics().is_empty());
}

#[test]
fn identifier_text_and_markup_keep_source_order() {
    for token in ["ci", "csymbol"] {
        let parsed = lenient(&format!("<{token}>A<mi>B</mi>C</{token}>"));
        assert_eq!(xml_text(&parsed.to_mathml().unwrap(), "math"), "ABC");
    }
}

#[test]
fn indexed_operators_keep_their_character_and_slots() {
    for (name, glyph) in [
        ("plus", "∑"),
        ("times", "∏"),
        ("union", "⋃"),
        ("intersect", "⋂"),
        ("and", "⋀"),
        ("or", "⋁"),
    ] {
        let parsed = lenient(&format!(
            "<apply><{name}/><bvar><ci>i</ci></bvar><domainofapplication><ci>S</ci></domainofapplication><ci>A</ci></apply>"
        ));
        let mathml = parsed.to_mathml().unwrap();
        assert_eq!(xml_text(&mathml, "mo"), glyph);
        let omml = parsed.to_omml().unwrap();
        assert!(
            omml.contains(&format!(r#"<m:chr m:val="{glyph}"/>"#)),
            "{omml}"
        );
        assert_eq!(xml_text(&omml, "sub"), "i∈S");
        assert_eq!(xml_text(&omml, "e"), "A");
    }
}

#[test]
fn strict_product_inequality_and_existential_keep_their_symbols() {
    for (cd, name, operator) in [("arith1", "times", "⁢"), ("relation1", "neq", "≠")] {
        let parsed = lenient(&format!(
            r#"<apply><csymbol cd="{cd}">{name}</csymbol><ci>a</ci><ci>b</ci></apply>"#
        ));
        assert_eq!(
            xml_text(&parsed.to_mathml().unwrap(), "math"),
            format!("a{operator}b")
        );
    }
    let parsed = lenient(
        r#"<bind><csymbol cd="quant1">exists</csymbol><bvar><ci>x</ci></bvar><ci>P</ci></bind>"#,
    );
    assert_eq!(xml_text(&parsed.to_omml().unwrap(), "oMath"), "∃x:P");
}

#[test]
fn approach_sign_is_attached_to_the_destination() {
    for (side, sign) in [("above", "+"), ("below", "−")] {
        let parsed = lenient(&format!(
            r#"<apply><tendsto type="{side}"/><ci>x</ci><apply><minus/><ci>a</ci><ci>b</ci></apply></apply>"#
        ));
        assert_eq!(
            xml_text(&parsed.to_mathml().unwrap(), "msup"),
            format!("(a−b){sign}")
        );
        assert_eq!(xml_text(&parsed.to_omml().unwrap(), "sup"), sign);
    }
}

#[test]
fn piecewise_value_and_predicate_occupy_their_own_cells() {
    let parsed = lenient(
        "<piecewise><piece><ci>V</ci><ci>P</ci></piece><otherwise><ci>W</ci></otherwise></piecewise>",
    );
    let mathml = parsed.to_mathml().unwrap();
    assert_eq!(xml_text(&mathml, "mtd"), "V");
    let omml = parsed.to_omml().unwrap();
    assert_eq!(xml_text(&omml, "mr"), "Vif P");
}

#[test]
fn restrictions_combine_with_the_bound_variable() {
    let sum = lenient(
        "<apply><sum/><bvar><ci>i</ci></bvar><lowlimit><cn>0</cn></lowlimit>\
        <uplimit><cn>1</cn></uplimit><domainofapplication><ci>S</ci></domainofapplication>\
        <condition><ci>P</ci></condition><condition><ci>Q</ci></condition><ci>i</ci></apply>",
    );
    let omml = sum.to_omml().unwrap();
    assert_eq!(xml_text(&omml, "sub"), "i=0,i∈S,P∧Q");
    assert_eq!(xml_text(&omml, "sup"), "1");
    let domains = "<domainofapplication><ci>D</ci></domainofapplication>".repeat(150);
    let sum = lenient(&format!(
        "<apply><sum/><bvar><ci>i</ci></bvar>{domains}<ci>i</ci></apply>"
    ));
    assert_eq!(
        xml_text(&sum.to_omml().unwrap(), "sub")
            .matches('∩')
            .count(),
        149
    );
}

#[test]
fn wrapped_dictionary_heads_enforce_their_signature() {
    let parsed = lenient(
        r#"<apply><fn><semantics><csymbol cd="arith1">unary_minus</csymbol>
        <annotation encoding="text/plain">negation</annotation></semantics></fn><ci>a</ci><ci>b</ci></apply>"#,
    );
    assert_eq!(xml_text(&parsed.to_omml().unwrap(), "fName"), "unary_minus");
    assert!(
        messages(&parsed)
            .iter()
            .any(|m| m.contains("unary_minus expects 1"))
    );
    let lambda = lenient("<bind><lambda/><bvar><ci>x</ci></bvar><ci>x</ci></bind>");
    assert_eq!(xml_text(&lambda.to_mathml().unwrap(), "math"), "λx.x");
}

#[test]
fn interpretive_metadata_names_the_approximation() {
    for (body, detail) in [
        (
            r#"<list order="numeric"><bvar><ci>x</ci></bvar><ci>x</ci></list>"#,
            "numeric",
        ),
        (
            r#"<set type="multiset"><ci>x</ci><ci>x</ci></set>"#,
            "multiset",
        ),
        (
            r#"<set><bvar><ci type="integer">x</ci></bvar><ci>x</ci></set>"#,
            "integer",
        ),
        (
            r#"<apply><tendsto type="all"/><ci>x</ci><cn>0</cn></apply>"#,
            "all",
        ),
        (
            r#"<apply xmlns:u="urn:foreign"><u:plus/><ci>a</ci><ci>b</ci></apply>"#,
            "urn:foreign",
        ),
        ("<set><pi><ci>stray</ci></pi></set>", "<pi>"),
    ] {
        let parsed = lenient(body);
        assert!(
            messages(&parsed).iter().any(|m| m.contains(detail)),
            "{body}"
        );
    }
    let prefix = (0..100).map(|i| format!("<q{i}/>")).collect::<String>();
    let parsed = lenient(&format!(
        "<set>{prefix}<unknownfun><ci>x</ci></unknownfun></set>"
    ));
    assert!(parsed.to_mathml().unwrap().contains("unknownfun"));
}

#[test]
fn operator_namespace_follows_declaration_scope() {
    let parsed = lenient(
        r#"<mrow xmlns:m="http://www.w3.org/1998/Math/MathML">
             <apply><m:plus xmlns:m="urn:local"/><ci>a</ci><ci>b</ci></apply>
             <apply><m:times/><ci>a</ci><ci>b</ci></apply>
             <mrow xmlns="urn:outer">
               <apply><plus/><ci>a</ci><ci>b</ci></apply>
               <apply xmlns=""><minus/><ci>a</ci><ci>b</ci></apply>
             </mrow>
             <apply><undeclared:minus/><ci>a</ci><ci>b</ci></apply>
             <apply><plus/><ci>a</ci><ci>b</ci></apply>
           </mrow>"#,
    );
    let warnings = messages(&parsed);
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    for (operator, detail) in [
        ("<m:plus>", "urn:local"),
        ("<mrow>", "urn:outer"),
        ("<undeclared:minus>", "undeclared prefix"),
    ] {
        assert!(
            warnings
                .iter()
                .any(|w| w.contains(operator) && w.contains(detail)),
            "{warnings:?}"
        );
    }
}

#[test]
fn strict_binary_and_unary_applications_enforce_dictionary_arity() {
    let operands = ["<ci>a</ci>", "<ci>b</ci>", "<ci>c</ci>"];
    for (cd, names, arity) in [
        (
            "set1",
            "in notin subset prsubset notsubset notprsubset setdiff",
            2,
        ),
        ("logic1", "implies equivalent", 2),
        ("integer1", "factorof quotient remainder", 2),
        ("linalg1", "vectorproduct scalarproduct outerproduct", 2),
        ("fns1", "left_compose", 2),
        ("arith1", "abs unary_minus", 1),
        ("transc1", "sin arcsinh exp ln", 1),
        ("complex1", "real imaginary conjugate argument", 1),
        ("rounding1", "ceiling floor", 1),
        ("veccalc1", "grad divergence curl Laplacian", 1),
        ("minmax1", "max min", 1),
        ("linalg1", "determinant transpose", 1),
        ("integer1", "factorial", 1),
        ("logic1", "not", 1),
        ("set1", "size", 1),
        ("fns1", "domain range image inverse identity", 1),
    ] {
        for name in names.split_whitespace() {
            for count in 0..=3 {
                let args = operands[..count].concat();
                let parsed = lenient(&format!(
                    "<apply><csymbol cd='{cd}'>{name}</csymbol>{args}</apply>"
                ));
                let warnings = messages(&parsed);
                if count == arity {
                    assert!(
                        !warnings.iter().any(|s| s.contains("expects")),
                        "{cd}.{name}: {warnings:?}"
                    );
                } else {
                    let message = format!(
                        "{name} expects {arity} operand{}, got {count}",
                        if arity == 1 { "" } else { "s" }
                    );
                    assert!(
                        warnings.iter().any(|s| s.contains(&message)),
                        "{cd}.{name}: {warnings:?}"
                    );
                    let mml = parsed.to_mathml().unwrap();
                    assert!(xml_text(&mml, "math").starts_with(name), "{mml}");
                    for arg in ["a", "b", "c"].iter().take(count) {
                        assert!(mml.contains(&format!("<mi>{arg}</mi>")), "{mml}");
                    }
                }
            }
        }
    }
}

#[test]
fn dictionary_names_select_the_correct_operator_and_base() {
    for (cd, name, args, expected) in [
        ("set1", "notsubset", "<ci>a</ci><ci>b</ci>", "a⊈b"),
        ("logic1", "implies", "<ci>a</ci><ci>b</ci>", "a⇒b"),
        ("fns1", "range", "<ci>f</ci>", "codomain⁡f"),
    ] {
        let result = lenient(&format!(
            "<apply><csymbol cd='{cd}'>{name}</csymbol>{args}</apply>"
        ));
        assert_eq!(xml_text(&result.to_mathml().unwrap(), "math"), expected);
    }
    let args = "<ci>a</ci><ci>b</ci>";
    for (base, standard) in [
        ("http://www.openmath.org/cd", true),
        ("https://example.org/cd", false),
    ] {
        let parsed = lenient(&format!(
            "<apply><fn><csymbol cd='arith1' cdbase='{base}'>plus</csymbol></fn>{args}</apply>"
        ));
        let mml = parsed.to_mathml().unwrap();
        if standard {
            assert_eq!(xml_text(&mml, "math"), "a+b");
            assert!(parsed.diagnostics().is_empty());
        } else {
            assert_eq!(xml_text(&mml, "math"), "plus⁡(a,b)");
            assert!(
                messages(&parsed)
                    .iter()
                    .any(|s| s.contains("cdbase") && s.contains(base))
            );
        }
    }
}

#[test]
fn composition_and_script_bases_have_visible_operand_boundaries() {
    let sum = "<apply><plus/><ci>a</ci><ci>b</ci></apply>";
    let product = "<apply><times/><ci>a</ci><ci>b</ci></apply>";
    let composition = "<apply><compose/><ci>a</ci><ci>b</ci></apply>";
    let cross = "<apply><csymbol cd='linalg1'>vectorproduct</csymbol><ci>a</ci><ci>b</ci></apply>";
    for (body, linear, group) in [
        (
            format!("<apply><compose/>{sum}<ci>h</ci></apply>"),
            "(a+b)∘h",
            "a+b",
        ),
        (
            format!("<apply><compose/><ci>h</ci>{sum}</apply>"),
            "h∘(a+b)",
            "a+b",
        ),
        (
            format!("<apply><compose/>{product}<ci>h</ci></apply>"),
            "(a⁢b)∘h",
            "a⁢b",
        ),
        (
            format!("<apply><inverse/>{composition}</apply>"),
            "(a∘b)^-1",
            "a∘b",
        ),
        (
            format!("<apply><transpose/>{sum}</apply>"),
            "(a+b)^T",
            "a+b",
        ),
        (
            format!("<apply><power/>{composition}<cn>2</cn></apply>"),
            "(a∘b)^2",
            "a∘b",
        ),
        (
            format!(
                "<apply><csymbol cd='linalg1'>vectorproduct</csymbol><ci>v</ci>{cross}</apply>"
            ),
            "v×(a×b)",
            "a×b",
        ),
    ] {
        let p = lenient(&body);
        assert_eq!(p.to_unicode_math().unwrap(), linear);
        assert_eq!(
            xml_text(&p.to_mathml().unwrap(), "math"),
            linear.replace('^', "")
        );
        let omml = p.to_omml().unwrap();
        assert_eq!(xml_text(&omml, "d"), group);
        if linear.contains('^') {
            assert!(omml.contains("<m:sSup><m:e><m:d>"), "{omml}");
        }
        let tex = p.to_latex().unwrap();
        assert!(tex.contains(r"\left(") && tex.contains(r"\right)"), "{tex}");
    }
}

#[test]
fn following_operands_stay_outside_binder_and_prefix_scope() {
    let var = "<bvar><ci>x</ci></bvar>";
    for (op, argument, symbol) in [
        (
            "and",
            format!("<apply><forall/>{var}<ci>P</ci></apply>"),
            "∧",
        ),
        ("times", format!("<lambda>{var}<ci>x</ci></lambda>"), "⁢"),
        (
            "times",
            format!("<apply><limit/>{var}<lowlimit><cn>0</cn></lowlimit><ci>f</ci></apply>"),
            "⁢",
        ),
        (
            "times",
            format!("<apply><diff/>{var}<ci>f</ci></apply>"),
            "⁢",
        ),
        ("times", format!("<apply><max/>{var}<ci>f</ci></apply>"), "⁢"),
        ("times", "<apply><sin/><ci>a</ci></apply>".into(), "⁢"),
        ("plus", format!("<apply><sum/>{var}<ci>a</ci></apply>"), "+"),
    ] {
        for prefix in ["", "<ci>z</ci>"] {
            let p = lenient(&format!(
                "<apply><{op}/>{prefix}{argument}<ci>y</ci></apply>"
            ));
            let mml = xml_text(&p.to_mathml().unwrap(), "math");
            let um = p.to_unicode_math().unwrap();
            for s in [mml, um] {
                assert!(
                    s.starts_with(
                        if prefix.is_empty() {
                            "(".into()
                        } else {
                            format!("z{symbol}(")
                        }
                        .as_str()
                    ),
                    "{s}"
                );
                assert!(s.ends_with(&format!("){symbol}y")), "{s}");
            }
            let omml = p.to_omml().unwrap();
            assert!(
                omml.contains(&format!(
                    "</m:d><m:r><m:t>{symbol}</m:t></m:r><m:r><m:t>y</m:t>"
                )),
                "{omml}"
            );
            let tex = p.to_latex().unwrap();
            assert!(
                tex.contains(r"\left(") && tex.split_once(r"\right)").unwrap().1.contains('y'),
                "{tex}"
            );
        }
    }
    let nested = lenient(
        "<apply><plus/><apply><plus/><ci>a</ci><apply><sin/><ci>b</ci></apply></apply><ci>c</ci></apply>",
    );
    assert_eq!(xml_text(&nested.to_mathml().unwrap(), "math"), "(a+sin⁡b)+c");
    let last = lenient("<apply><times/><ci>y</ci><apply><sin/><ci>a</ci></apply></apply>");
    assert_eq!(xml_text(&last.to_mathml().unwrap(), "math"), "y⁢sin⁡a");
}

#[test]
fn limit_groups_its_complete_body() {
    let p = lenient(
        "<apply><limit/><bvar><ci>x</ci></bvar><lowlimit><cn>0</cn></lowlimit><apply><times/><ci>a</ci><ci>b</ci></apply></apply>",
    );
    assert_eq!(xml_text(&p.to_mathml().unwrap(), "math"), "limx→0(a⁢b)");
    assert_eq!(xml_text(&p.to_omml().unwrap(), "d"), "a⁢b");
}

#[test]
fn vector_and_matrix_constructors_keep_the_component_rule() {
    let body = "<apply><power/><ci>i</ci><cn>2</cn></apply>";
    for (restriction, predicate) in [
        (
            "<lowlimit><cn>1</cn></lowlimit><uplimit><cn>3</cn></uplimit>",
            "1≤i≤3",
        ),
        (
            "<domainofapplication><ci>S</ci></domainofapplication>",
            "i∈S",
        ),
        ("<condition><ci>P</ci></condition>", "i,P"),
        ("<interval><cn>1</cn><cn>3</cn></interval>", "i∈[1,3]"),
    ] {
        let rule = format!("<bvar><ci>i</ci></bvar>{restriction}{body}");
        for tag in ["vector", "matrixrow", "matrix"] {
            let p = lenient(&format!("<{tag}>{rule}</{tag}>"));
            let (open, close) = if tag == "matrix" {
                ('[', ']')
            } else {
                ('(', ')')
            };
            assert_eq!(
                xml_text(&p.to_mathml().unwrap(), "math"),
                format!("{open}i2∣{predicate}{close}")
            );
            assert!(p.diagnostics().is_empty(), "{:?}", messages(&p));
        }
        let p = lenient(&format!("<matrix><matrixrow>{rule}</matrixrow></matrix>"));
        let mml = p.to_mathml().unwrap();
        assert_eq!(mml.matches("<mtd").count(), 1, "{mml}");
        assert_eq!(xml_text(&mml, "mtd"), format!("(i2∣{predicate})"));
    }
    let enumerated =
        lenient("<vector><interval><cn>0</cn><cn>1</cn></interval><ci>v</ci></vector>");
    assert_eq!(
        xml_text(&enumerated.to_mathml().unwrap(), "math"),
        "([0,1],v)"
    );
}

#[test]
fn extrema_use_membership_and_report_surplus_bodies() {
    for head in ["<min/>", "<max/>", "<csymbol cd='minmax1'>max</csymbol>"] {
        let p = lenient(&format!(
            "<apply>{head}<bvar><ci>x</ci></bvar><interval><cn>0</cn><cn>2</cn></interval><ci>f</ci></apply>"
        ));
        let mml = p.to_mathml().unwrap();
        assert!(xml_text(&mml, "math").ends_with("x∈[0,2]⁡f"), "{mml}");
        assert!(p.diagnostics().is_empty(), "{:?}", messages(&p));
    }
    let p = lenient("<apply><min/><bvar><ci>x</ci></bvar><ci>a</ci><ci>b</ci></apply>");
    assert!(
        messages(&p)
            .iter()
            .any(|m| m.contains("<min> expects 1 operand, got 2"))
    );
    assert_eq!(xml_text(&p.to_mathml().unwrap(), "math"), "minx⁡(a,b)");
}

#[test]
fn binder_restrictions_and_degrees_have_defined_owners() {
    for restriction in [
        "<condition><ci>P</ci></condition>",
        "<domainofapplication><ci>D</ci></domainofapplication>",
    ] {
        for (start, end) in [
            ("<lambda>", "</lambda>"),
            ("<bind><csymbol cd='fns1'>lambda</csymbol>", "</bind>"),
        ] {
            let p = lenient(&format!("{start}{restriction}<ci>f</ci>{end}"));
            assert!(
                messages(&p)
                    .iter()
                    .any(|m| m.contains("<lambda>") && m.contains("no bound variable"))
            );
        }
    }
    let var = "<bvar><ci>x</ci><degree><cn>3</cn></degree></bvar>";
    let int = lenient(&format!("<apply><int/>{var}<ci>f</ci></apply>"));
    assert!(
        messages(&int)
            .iter()
            .any(|m| m.contains("<degree>") && m.contains("<int>"))
    );
    assert!(xml_text(&int.to_mathml().unwrap(), "math").ends_with("fdx3"));
    let sum = lenient(&format!("<apply><sum/>{var}<ci>f</ci></apply>"));
    assert!(
        messages(&sum)
            .iter()
            .any(|m| m.contains("<degree> is not used by <sum>"))
    );
}

#[test]
fn domain_alone_selects_indexed_notation_and_joint_domains_bind_a_tuple() {
    let indexed = lenient(
        "<apply><plus/><domainofapplication><ci>S</ci></domainofapplication><ci>a</ci></apply>",
    );
    assert_eq!(xml_text(&indexed.to_mathml().unwrap(), "math"), "∑Sa");
    for (domain, expected) in [
        (
            "<domainofapplication><ci>D</ci></domainofapplication>",
            "(i,j)∈D",
        ),
        ("<interval><cn>1</cn><cn>4</cn></interval>", "(i,j)∈[1,4]"),
    ] {
        let p = lenient(&format!(
            "<apply><sum/><bvar><ci>i</ci></bvar><bvar><ci>j</ci></bvar>{domain}<ci>f</ci></apply>"
        ));
        assert_eq!(
            xml_text(&p.to_mathml().unwrap(), "math"),
            format!("∑{expected}f")
        );
        assert!(p.to_omml().unwrap().contains("<m:sub><m:d>"));
    }
}

#[test]
fn numbers_with_markup_preserve_presentation_and_token_order() {
    let frac = "<mfrac><mn>1</mn><mn>2</mn></mfrac>";
    let parsed = lenient(&format!("<cn>{frac}</cn>"));
    assert!(parsed.diagnostics().is_empty());
    assert!(parsed.to_latex().unwrap().contains(r"\frac{1}{2}"));
    assert!(parsed.to_mathml().unwrap().contains(frac));
    let omml = parsed.to_omml().unwrap();
    assert_eq!(xml_text(&omml, "num"), "1");
    assert_eq!(xml_text(&omml, "den"), "2");

    let mixed = lenient(&format!("<cn>3{frac}4</cn>"));
    assert_eq!(xml_text(&mixed.to_mathml().unwrap(), "math"), "3124");
    let typed = lenient(&format!("<cn type='rational'>{frac}<sep/>7</cn>"));
    let mml = typed.to_mathml().unwrap();
    assert!(mml.contains(frac));
    assert_eq!(xml_text(&mml, "math"), "12,7");
    assert!(
        messages(&typed)
            .iter()
            .any(|s| s.contains("<cn>") && s.contains("rational"))
    );
}

#[test]
fn shares_identify_the_reference_without_claiming_expansion() {
    for target in ["earlier", "later", "self", "missing"] {
        for share in [
            format!("<share href='#{target}'/>"),
            format!("<share href='#{target}'></share>"),
        ] {
            let p = lenient(&format!(
                "<apply id='self'><plus/><ci id='earlier'>x</ci>{share}<ci id='later'>y</ci></apply>"
            ));
            assert_eq!(
                xml_text(&p.to_mathml().unwrap(), "math"),
                format!("x+#{target}+y")
            );
            assert!(
                messages(&p)
                    .iter()
                    .any(|s| s.contains(&format!("#{target}")) && s.contains("was not resolved"))
            );
        }
    }
    let p = lenient("<share href='#ref'><ci>fallback</ci></share>");
    assert_eq!(xml_text(&p.to_mathml().unwrap(), "math"), "fallback");
    assert!(messages(&p).iter().any(|s| s.contains("#ref")));
}

#[test]
fn native_binary_operators_reject_chains_and_nary_relations_keep_them() {
    let operands = "<ci>a</ci><ci>b</ci><ci>c</ci>";
    for token in [
        "in",
        "notin",
        "notsubset",
        "notprsubset",
        "setdiff",
        "implies",
        "equivalent",
        "factorof",
        "vectorproduct",
        "scalarproduct",
        "outerproduct",
        "neq",
        "approx",
        "minus",
        "tendsto",
        "rem",
        "quotient",
    ] {
        let p = lenient(&format!("<apply><{token}/>{operands}</apply>"));
        assert!(
            messages(&p)
                .iter()
                .any(|m| m.contains(&format!("<{token}> expects 2 operands, got 3")))
        );
        assert_eq!(
            xml_text(&p.to_mathml().unwrap(), "math"),
            format!("{token}⁡(a,b,c)")
        );
    }
    for (token, op) in [("subset", "⊆"), ("prsubset", "⊂"), ("eq", "="), ("lt", "<")] {
        let p = lenient(&format!("<apply><{token}/>{operands}</apply>"));
        assert!(p.diagnostics().is_empty());
        assert_eq!(
            xml_text(&p.to_mathml().unwrap(), "math"),
            format!("a{op}b{op}c")
        );
    }
}
