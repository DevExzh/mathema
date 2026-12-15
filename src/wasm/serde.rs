//! AST serialization for the JS/WASM boundary.
//!
//! `serde-wasm-bindgen` builds a new JavaScript object tree directly from the
//! serde data model, avoiding a JSON string intermediate. Every value is
//! still copied into the JavaScript heap; the saving is the JSON encoding
//! and the `JSON.parse` on the other side.

use wasm_bindgen::JsValue;

/// Serialize any serde-compatible value to a `JsValue` using `serde-wasm-bindgen`.
///
/// This builds the JS object tree directly through the WASM/JS interface,
/// with no JSON string in between. It is a copy of the value, not a view of
/// WebAssembly memory.
///
/// The resulting `JsValue` is a native JS object tree matching the serde schema.
/// For `MathExpr`, this produces:
/// ```js
/// {
///   nodes: [{ Identifier: "x" }, { Superscript: { base: ..., sup: ... } }],
///   display: "Inline"
/// }
/// ```
pub fn to_js_value<T: ::serde::Serialize>(value: &T) -> Result<JsValue, JsValue> {
    let serializer = serde_wasm_bindgen::Serializer::new()
        .serialize_maps_as_objects(true)
        .serialize_large_number_types_as_bigints(false);
    value
        .serialize(&serializer)
        .map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Deserialize a `JsValue` back into a Rust type.
///
/// Useful for accepting AST modifications from JavaScript.
pub fn from_js_value<T: ::serde::de::DeserializeOwned>(value: JsValue) -> Result<T, JsValue> {
    serde_wasm_bindgen::from_value(value).map_err(|e| JsValue::from_str(&e.to_string()))
}

#[cfg(test)]
mod tests {
    use crate::ast::{ColumnAlign, DisplayStyle, MathExpr, MathNode, MatrixKind, SymbolKind};

    fn from_json(json: &str) -> serde_json::Result<MathExpr> {
        crate::Config::default().deserialize_ast_slice(json.as_bytes(), serde_json::from_slice)
    }

    #[test]
    fn serialize_simple_expr() {
        let expr = MathExpr::new(vec![MathNode::Identifier("x".into())], DisplayStyle::Inline);
        let json = serde_json::to_string(&expr).unwrap();
        assert!(json.contains("Identifier"));
        assert!(json.contains("Inline"));
    }

    #[test]
    fn serialize_complex_expr() {
        let expr = MathExpr::new(
            vec![MathNode::Superscript {
                base: Box::new(MathNode::Identifier("x".into())),
                sup: Box::new(MathNode::Number("2".into())),
            }],
            DisplayStyle::Block,
        );
        let json = serde_json::to_string(&expr).unwrap();
        assert!(json.contains("Superscript"));
        assert!(json.contains("Block"));
    }

    #[test]
    fn roundtrip_via_json() {
        let expr = MathExpr::new(vec![MathNode::Number("42".into())], DisplayStyle::Inline);
        let json = serde_json::to_string(&expr).unwrap();
        assert!(json.contains("\"Number\""));
        assert!(json.contains("42"));
        let roundtrip = from_json(&json).unwrap();
        assert_eq!(roundtrip, expr);
    }

    #[test]
    fn roundtrip_color_via_json() {
        let expr = MathExpr::new(
            vec![MathNode::Color {
                color: "red".into(),
                content: Box::new(MathNode::Identifier("x".into())),
            }],
            DisplayStyle::Inline,
        );
        let json = serde_json::to_string(&expr).unwrap();
        assert!(json.contains("Color"));
        assert_eq!(from_json(&json).unwrap(), expr);
    }

    #[test]
    fn matrix_variant_is_additive_and_roundtrips_via_json() {
        let expr = MathExpr::new(
            vec![MathNode::Matrix {
                kind: MatrixKind::SmallMatrix,
                alignment: ColumnAlign::Center,
                rows: vec![vec![vec![MathNode::Identifier("x".into())]]],
            }],
            DisplayStyle::Inline,
        );
        let json = serde_json::to_string(&expr).unwrap();
        assert!(json.contains("\"Matrix\""));
        assert!(json.contains("SmallMatrix"));
        assert_eq!(from_json(&json).unwrap(), expr);
        let legacy = r#"{"nodes":[{"Array":{"columns":["Center"],"rows":[[[{"Identifier":"x"}]]],"arraystretch":null,"add_jot":false}}],"display":"Inline"}"#;
        assert!(from_json(legacy).is_ok());
    }

    #[test]
    fn native_array_variant_is_additive_and_roundtrips_geometry_via_json() {
        let expr = MathExpr::new(
            vec![MathNode::NativeArray {
                columns: vec![ColumnAlign::Left],
                rows: vec![vec![vec![MathNode::Identifier("x".into())]]],
                arraystretch: None,
                add_jot: false,
                array_style: true,
                col_seps: 1,
                row_seps: 1,
                dashed_col_seps: 0,
                dashed_row_seps: 0,
            }],
            DisplayStyle::Inline,
        );
        let json = serde_json::to_string(&expr).unwrap();
        assert!(json.contains("\"NativeArray\""));
        assert!(json.contains("\"array_style\":true"));
        assert_eq!(from_json(&json).unwrap(), expr);
    }

    #[test]
    fn authored_math_space_atom_is_additive_and_old_ordinals_stay_valid() {
        let expr = MathExpr::new(
            vec![MathNode::MathAtom {
                atom_type: crate::ast::MathAtomType::Ord,
                content: Box::new(MathNode::Symbol(SymbolKind::Ordinary, "\u{2009}".into())),
            }],
            DisplayStyle::Inline,
        );
        let json = serde_json::to_string(&expr).unwrap();
        assert_eq!(from_json(&json).unwrap(), expr);

        let old = r#"{"nodes":[{"Symbol":["Ordinary","+"]}],"display":"Inline"}"#;
        let parsed = from_json(old).unwrap();
        assert_eq!(
            parsed.nodes,
            vec![MathNode::Symbol(SymbolKind::Ordinary, "+".into())]
        );
    }
}
