#![cfg(feature = "serde")]

use mathema::{Config, MathExpr, MathNode};
use serde::Deserialize;

fn decode(data: &[u8]) -> serde_json::Result<MathExpr> {
    let mut decoder = serde_json::Deserializer::from_slice(data);
    decoder.disable_recursion_limit();
    let expr = MathExpr::deserialize(&mut decoder)?;
    decoder.end()?;
    Ok(expr)
}

#[test]
fn deep_document_is_rejected_during_decode_without_a_format_recursion_guard() {
    let depth = 100_000;
    let node = format!(
        "{}\"LineBreak\"{}",
        r#"{"Sqrt":"#.repeat(depth),
        "}".repeat(depth)
    );
    let document = format!(r#"{{"nodes":[{node}],"display":"Inline"}}"#);
    let error = decode(document.as_bytes()).unwrap_err();
    assert!(error.to_string().contains("AST nesting depth"), "{error}");

    let error = Config::default()
        .deserialize_ast_slice(document.as_bytes(), decode)
        .unwrap_err();
    assert!(error.to_string().contains("AST nesting depth"), "{error}");

    let error = Config::default()
        .deserialize_ast_slice(node.as_bytes(), |bytes| {
            let mut decoder = serde_json::Deserializer::from_slice(bytes);
            decoder.disable_recursion_limit();
            MathNode::deserialize(&mut decoder)
        })
        .unwrap_err();
    assert!(error.to_string().contains("AST nesting depth"), "{error}");
}

#[test]
fn nested_matrix_cells_share_the_same_depth_budget() {
    let depth = 1024;
    let input = format!(
        r#"{{"display":"Block","nodes":[{}"LineBreak"{}]}}"#,
        r#"{"Matrix":{"kind":"Matrix","alignment":"Center","rows":[[["#.repeat(depth),
        "]]]}}".repeat(depth)
    );
    let error = Config::default()
        .deserialize_ast_slice(input.as_bytes(), decode)
        .unwrap_err();
    assert!(error.to_string().contains("AST nesting depth"), "{error}");
}

#[test]
fn configured_serde_budgets_count_roots_children_and_encoded_bytes() {
    let input = br#" {"nodes":[{"Row":["LineBreak"]},"LineBreak"],"display":"Inline"} "#;
    let exact = Config::default()
        .with_max_input_bytes(Some(input.len()))
        .with_max_nodes(Some(3))
        .with_max_depth(1);
    assert!(exact.deserialize_ast_slice(input, decode).is_ok());
    for (config, message) in [
        (exact.with_max_depth(0), "nesting depth"),
        (exact.with_max_nodes(Some(2)), "node count"),
    ] {
        let error = config.deserialize_ast_slice(input, decode).unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
    let smaller = exact.with_max_input_bytes(Some(input.len() - 1));
    let error = smaller
        .deserialize_ast_slice(input, |_| -> serde_json::Result<MathExpr> {
            panic!("oversized frame reached the decoder")
        })
        .unwrap_err();
    assert!(error.to_string().contains("input"), "{error}");
    assert!(exact.deserialize_ast_slice(input, decode).is_ok());
}

#[test]
fn bare_serde_uses_default_budgets_and_accepts_future_fields() {
    use mathema::ast::FencedItem;
    let json =
        r#"{"display":"Block","nodes":[{"Sqrt":"LineBreak"}],"meta":{"future":1},"extra":true}"#;
    let expr = serde_json::from_str::<MathExpr>(json).unwrap();
    assert_eq!(
        serde_json::from_reader::<_, MathExpr>(json.as_bytes()).unwrap(),
        expr
    );
    let value = serde_json::from_str::<serde_json::Value>(json).unwrap();
    assert_eq!(serde_json::from_value::<MathExpr>(value).unwrap(), expr);

    #[derive(Deserialize)]
    struct Pair {
        roots: [MathExpr; 2],
    }
    let pair = format!(r#"{{"roots":[{json},{json}]}}"#);
    assert_eq!(
        serde_json::from_str::<Pair>(&pair).unwrap().roots,
        [expr.clone(), expr]
    );
    let result = Config::default()
        .with_max_nodes(Some(3))
        .deserialize_ast_slice(pair.as_bytes(), serde_json::from_slice::<Pair>);
    assert!(result.err().unwrap().to_string().contains("node count"));
    assert!(serde_json::from_str::<FencedItem>(r#"{"Element":"LineBreak"}"#).is_ok());
    assert!(serde_json::from_str::<FencedItem>(r#"{"Middle":"|"}"#).is_ok());
}

#[test]
fn bare_fenced_items_limit_decoded_text() {
    let large = "x".repeat(mathema::error::DEFAULT_MAX_INPUT_BYTES + 1);
    let item = serde_json::json!({ "Middle": large });
    let error = serde_json::from_value::<mathema::ast::FencedItem>(item).unwrap_err();
    assert!(error.to_string().contains("decoded byte limit"));
}
