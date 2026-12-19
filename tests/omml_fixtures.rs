//! Round trips and schema validation for the Word and PowerPoint fixtures.

use mathema::ast::visit::{MutVisitor, Walk, walk_node_mut};
use mathema::ast::{ColumnAlign, MathAtomType, MathNode, TextStyle};
use mathema::reader::Reader;
use mathema::reader::omml::OmmlReader;
use mathema::writer::omml::OmmlWriter;
use mathema::{
    Config, OmmlAtomBoxes, OmmlJustification, OmmlOptions, OmmlParagraph, OmmlRunProperties,
};

#[path = "support/omml_schema.rs"]
mod omml_schema;
use omml_schema::{check_schema, dialects};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/omml");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap()
}

fn nodes(para: &OmmlParagraph) -> Vec<Vec<MathNode>> {
    para.equations
        .iter()
        .map(|e| e.to_math_expr().unwrap().into_nodes())
        .collect()
}

/// Default OMML export omits host run properties, including foreground color.
fn drop_expected_colors(nodes: &mut [MathNode]) {
    struct DropColors;
    impl MutVisitor for DropColors {
        fn visit_node_mut(&mut self, node: &mut MathNode, walk: Walk<'_>) {
            while let MathNode::Color { content, .. } = node {
                *node = std::mem::replace(content.as_mut(), MathNode::Row(Vec::new()));
            }
            walk_node_mut(self, node, walk);
        }
    }
    for node in nodes {
        DropColors.visit_root_mut(node).unwrap();
    }
}

/// Read, write, read again and write again: the AST and the markup must be
/// stable after the first pass, and every output must be schema-shaped.
fn round_trip(name: &str, options: &OmmlOptions) -> (OmmlParagraph, String) {
    // Word's own boxes are read as atoms: keep them in each dialect.
    let options = &options.with_atom_boxes(OmmlAtomBoxes::Keep);
    let config = Config::default();
    let source = fixture(name);
    let first = OmmlReader::parse_paragraph(&source, &config).unwrap();
    let (out1, diagnostics) = OmmlWriter::write_paragraph(&first, &config, options).unwrap();
    check_schema(&out1);
    let second = OmmlReader::parse_paragraph(&out1, &config).unwrap();
    let mut expected = nodes(&first);
    if options.run_properties == OmmlRunProperties::None
        && diagnostics.iter().any(|d| d.message.contains("run color"))
    {
        for equation in &mut expected {
            drop_expected_colors(equation);
        }
    }
    assert_eq!(expected, nodes(&second), "{name}: AST changed\n{out1}");
    assert_eq!(first.justification, second.justification);
    let (out2, _) = OmmlWriter::write_paragraph(&second, &config, options).unwrap();
    assert_eq!(out1, out2, "{name}: OMML not stable");
    (first, out1)
}

fn find<'a>(node: &'a MathNode, pred: &dyn Fn(&MathNode) -> bool) -> Option<&'a MathNode> {
    if pred(node) {
        return Some(node);
    }
    let children: Vec<&MathNode> = match node {
        MathNode::Row(c) | MathNode::Styled(_, c) => c.iter().collect(),
        MathNode::Color { content, .. } => vec![content],
        MathNode::Fenced { content, .. } => content
            .iter()
            .filter_map(|i| match i {
                mathema::ast::FencedItem::Element(n) => Some(n),
                _ => None,
            })
            .collect(),
        MathNode::Subscript { base, sub, .. } => vec![base, sub],
        MathNode::Superscript { base, sup, .. } => vec![base, sup],
        MathNode::SubSup { base, sub, sup, .. } => vec![base, sub, sup],
        MathNode::Underscript { base, under, .. } => vec![base, under],
        MathNode::Overscript { base, over, .. } => vec![base, over],
        MathNode::Fraction { num, den, .. } => vec![num, den],
        MathNode::Nary { sub, sup, body, .. } => {
            let mut v: Vec<&MathNode> = vec![body];
            v.extend(sub.as_deref());
            v.extend(sup.as_deref());
            v
        },
        MathNode::Array { rows, .. } => rows.iter().flatten().flatten().collect(),
        MathNode::MathAtom { content, .. } => vec![content],
        _ => vec![],
    };
    children.into_iter().find_map(|c| find(c, pred))
}

fn contains(eq: &[MathNode], pred: &dyn Fn(&MathNode) -> bool) -> bool {
    eq.iter().any(|n| find(n, pred).is_some())
}

#[test]
fn word_paragraph_round_trips() {
    for options in dialects() {
        let (para, out) = round_trip("word_paragraph.omml", &options);
        assert_eq!(para.justification, Some(OmmlJustification::Left));
        assert!(out.contains(r#"<m:oMathParaPr><m:jc m:val="left"/></m:oMathParaPr>"#));
        let eqs = nodes(&para);
        assert_eq!(eqs.len(), 4);

        // Cases: an equation array whose normal text keeps its spaces.
        assert!(contains(&eqs[0], &|n| matches!(
            n,
            MathNode::Array { add_jot: true, .. }
        )));
        assert!(contains(&eqs[0], &|n| *n
            == MathNode::Text(TextStyle::Normal, "  if ".into())));
        assert!(out.contains(r#"<m:t xml:space="preserve">  otherwise</m:t>"#));
        assert_eq!(out.matches("<m:eqArr>").count(), 1);

        // lim under m:func, and nothing else becomes a function.
        assert!(contains(
            &eqs[1],
            &|n| matches!(n, MathNode::Symbol(_, s) if s == "\u{2061}")
        ));
        assert_eq!(out.matches("<m:func>").count(), 2, "{out}");

        // Integral with a differential box, radical degree, vector accent.
        assert!(contains(&eqs[2], &|n| matches!(
            n,
            MathNode::MathAtom {
                atom_type: MathAtomType::Ord,
                ..
            }
        )));
        assert!(contains(&eqs[2], &|n| matches!(n, MathNode::Root { .. })));
        assert!(contains(&eqs[2], &|n| matches!(
            n,
            MathNode::Accent {
                accent: '\u{20D7}',
                ..
            }
        )));
        assert!(contains(&eqs[2], &|n| matches!(
            n,
            MathNode::Styled(TextStyle::DoubleStruck, _)
        )));
        assert!(out.contains(r#"<m:limLoc m:val="subSup"/>"#));

        // Bracketed 2 × 2 matrix.
        assert!(contains(
            &eqs[3],
            &|n| matches!(n, MathNode::Array { add_jot: false, columns, .. } if *columns == [ColumnAlign::Center, ColumnAlign::Center])
        ));
    }
}

#[test]
fn word_run_color_survives_with_wordprocessing_properties() {
    let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    let (_, out) = round_trip("word_paragraph.omml", &options);
    assert!(
        out.contains(r#"<m:r><w:rPr><w:color w:val="C00000"/></w:rPr><m:t>e</m:t></m:r>"#),
        "{out}"
    );

    // Without host properties the color is reported, never put in m:rPr.
    let config = Config::default();
    let para = OmmlReader::parse_paragraph(&fixture("word_paragraph.omml"), &config).unwrap();
    let (out, diags) =
        OmmlWriter::write_paragraph(&para, &config, &OmmlOptions::default()).unwrap();
    assert!(!out.contains("C00000"));
    assert!(
        diags.iter().any(|d| d.message.contains("color")),
        "{diags:?}"
    );
}

#[test]
fn powerpoint_paragraph_round_trips() {
    for options in dialects() {
        let (para, out) = round_trip("powerpoint_paragraph.omml", &options);
        assert_eq!(para.justification, Some(OmmlJustification::CenterGroup));
        let eqs = nodes(&para);
        assert_eq!(eqs.len(), 2);
        // Math alphanumerics are read as base letters with a style.
        assert!(contains(&eqs[0], &|n| *n == MathNode::Identifier("a".into())));
        assert!(contains(&eqs[0], &|n| *n == MathNode::Identifier("\u{03B8}".into())));
        assert!(contains(
            &eqs[1],
            &|n| matches!(n, MathNode::Styled(TextStyle::BoldItalic, c) if c == &[MathNode::Identifier("v".into())])
        ));
        assert!(contains(
            &eqs[1],
            &|n| matches!(n, MathNode::Styled(TextStyle::DoubleStruck, c) if c == &[MathNode::Identifier("R".into())])
        ));
        assert!(contains(&eqs[1], &|n| *n
            == MathNode::Text(TextStyle::Normal, " for all ".into())));
        assert_eq!(out.matches("<m:func>").count(), 1);
    }
    let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl);
    let (_, out) = round_trip("powerpoint_paragraph.omml", &options);
    assert!(
        out.contains(
            r#"<a:rPr><a:solidFill><a:srgbClr val="0070C0"/></a:solidFill></a:rPr><m:t>=</m:t>"#
        ),
        "{out}"
    );
}

#[test]
fn plurimath_word_equations_round_trip() {
    for options in dialects() {
        let (para, out) = round_trip("plurimath_047_nary_eqarr.omml", &options);
        // The equation array under the sum stays an equation array; the
        // hidden upper limit (a zero-width space) is an empty one.
        assert!(out.contains("<m:sub><m:eqArr>"), "{out}");
        assert!(out.contains(r#"<m:supHide m:val="1"/>"#));
        assert!(para.diagnostics.is_empty(), "{:?}", para.diagnostics);

        let (_, out) = round_trip("plurimath_066_delimited_eqarr.omml", &options);
        // Only begChr is given, so endChr keeps its default ")".
        assert!(
            out.contains(r#"<m:d><m:dPr><m:begChr m:val="{"/></m:dPr><m:e><m:eqArr>"#),
            "{out}"
        );

        let (_, out) = round_trip("plurimath_075_func.omml", &options);
        assert!(out.contains("<m:func><m:fName>"), "{out}");
    }
}

#[test]
fn single_expression_api_round_trips_fixtures() {
    let config = Config::default();
    for name in [
        "word_paragraph.omml",
        "powerpoint_paragraph.omml",
        "plurimath_047_nary_eqarr.omml",
        "plurimath_066_delimited_eqarr.omml",
        "plurimath_075_func.omml",
    ] {
        let first = OmmlReader::parse(&fixture(name), &config).unwrap();
        let out1 = <OmmlWriter as mathema::writer::Writer>::write(&first.expr, &config).unwrap();
        check_schema(&out1);
        let second = OmmlReader::parse(&out1, &config).unwrap();
        let mut expected = first.expr.into_nodes();
        drop_expected_colors(&mut expected);
        assert_eq!(expected, second.expr.nodes, "{name}\n{out1}");
    }
}

/// Remove DrawingML `a:rPr` elements (they never nest).
fn strip_drawing_run_properties(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<a:rPr") {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let open_end = tail.find('>').expect("tag is closed");
        rest = if tail[..open_end].ends_with('/') {
            &tail[open_end + 1..]
        } else {
            let close = tail.find("</a:rPr>").expect("a:rPr is closed");
            &tail[close + "</a:rPr>".len()..]
        };
    }
    out.push_str(rest);
    out
}

#[test]
fn drawing_dialect_is_schema_shaped_without_its_run_properties() {
    let config = Config::default();
    let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl);
    for name in ["word_paragraph.omml", "powerpoint_paragraph.omml"] {
        let para = OmmlReader::parse_paragraph(&fixture(name), &config).unwrap();
        let (out, _) = OmmlWriter::write_paragraph(&para, &config, &options).unwrap();
        assert!(out.contains("<a:rPr"), "{name}: {out}");
        let stripped = strip_drawing_run_properties(&out);
        assert!(!stripped.contains("a:rPr"));
        // With a:rPr gone, only the schema's own content models remain.
        check_schema(&stripped);
    }
}

// ── Optional XSD validation ─────────────────────────────────────────────

/// Validate writer output with `xmllint --schema` against the OMML schema
/// (ECMA-376 Part 1, Annex A, `shared-math.xsd`), which is not distributed
/// with this crate. Run it with:
///
/// ```text
/// MATHEMA_OMML_XSD=/path/to/OMML.xsd cargo test --test omml_fixtures -- --ignored
/// ```
///
/// The schema imports two documents that are not part of it; minimal
/// stand-ins declaring only what it references are generated by default.
/// Set `MATHEMA_OMML_SCHEMA_DIR` to the directory containing the complete
/// ECMA-376 Transitional XSD set to validate against the published imports.
/// DrawingML output is validated with its `a:rPr` elements removed, since
/// the schema only allows WordprocessingML run properties there.
#[test]
#[ignore = "needs xmllint and MATHEMA_OMML_XSD pointing at the OMML schema"]
fn writer_output_validates_against_omml_xsd() {
    let xsd = std::env::var_os("MATHEMA_OMML_XSD")
        .map(std::path::PathBuf::from)
        .expect("set MATHEMA_OMML_XSD to the path of the OMML schema");
    let have_xmllint = std::process::Command::new("xmllint")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(have_xmllint, "xmllint is not installed");
    let dir = std::env::temp_dir().join(format!("mathema-omml-xsd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let schema = std::fs::read_to_string(&xsd).unwrap().replace(
        r#"<xsd:import namespace="http://www.w3.org/XML/1998/namespace"/>"#,
        r#"<xsd:import namespace="http://www.w3.org/XML/1998/namespace" schemaLocation="xml.xsd"/>"#,
    );
    std::fs::write(dir.join("OMML.xsd"), schema).unwrap();
    if let Some(xml_xsd) = std::env::var_os("MATHEMA_XML_XSD") {
        std::fs::copy(xml_xsd, dir.join("xml.xsd")).unwrap();
    } else {
        std::fs::write(dir.join("xml.xsd"), XML_XSD).unwrap();
    }
    if let Some(schema_dir) = std::env::var_os("MATHEMA_OMML_SCHEMA_DIR") {
        let schema_dir = std::path::Path::new(&schema_dir);
        for entry in std::fs::read_dir(schema_dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension == "xsd") {
                std::fs::copy(&path, dir.join(entry.file_name())).unwrap();
            }
        }
    } else {
        std::fs::write(dir.join("wml.xsd"), WML_STUB_XSD).unwrap();
        std::fs::write(dir.join("shared-commonSimpleTypes.xsd"), SHARED_STUB_XSD).unwrap();
    }

    let config = Config::default();
    let mut outputs = Vec::new();
    for name in [
        "word_paragraph.omml",
        "powerpoint_paragraph.omml",
        "plurimath_047_nary_eqarr.omml",
    ] {
        let para = OmmlReader::parse_paragraph(&fixture(name), &config).unwrap();
        for options in &dialects() {
            let out = OmmlWriter::write_paragraph(&para, &config, options)
                .unwrap()
                .0;
            if options.run_properties == OmmlRunProperties::DrawingMl {
                // DrawingML's math host rules forbid the Word-only matrix
                // justification element. The shared-math XSD cannot express
                // that host restriction, so keep this assertion beside the
                // external schema check.
                assert!(
                    !out.contains("<m:mcJc"),
                    "DrawingML output contains Word-only m:mcJc: {out}"
                );
            }
            outputs.push(strip_drawing_run_properties(&out));
        }
    }
    for (i, xml) in outputs.iter().enumerate() {
        let path = dir.join(format!("out{i}.xml"));
        std::fs::write(&path, xml).unwrap();
        let status = std::process::Command::new("xmllint")
            .arg("--noout")
            .arg("--schema")
            .arg(dir.join("OMML.xsd"))
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success(), "schema validation failed:\n{xml}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const XML_XSD: &str = r#"<?xml version="1.0"?>
<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" targetNamespace="http://www.w3.org/XML/1998/namespace">
  <xsd:attribute name="space"><xsd:simpleType><xsd:restriction base="xsd:NCName">
    <xsd:enumeration value="default"/><xsd:enumeration value="preserve"/></xsd:restriction></xsd:simpleType></xsd:attribute>
</xsd:schema>"#;

const SHARED_STUB_XSD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema"
  targetNamespace="http://schemas.openxmlformats.org/officeDocument/2006/sharedTypes" elementFormDefault="qualified">
  <xsd:simpleType name="ST_OnOff"><xsd:restriction base="xsd:string">
    <xsd:enumeration value="true"/><xsd:enumeration value="false"/><xsd:enumeration value="on"/>
    <xsd:enumeration value="off"/><xsd:enumeration value="0"/><xsd:enumeration value="1"/>
  </xsd:restriction></xsd:simpleType>
  <xsd:simpleType name="ST_String"><xsd:restriction base="xsd:string"/></xsd:simpleType>
  <xsd:simpleType name="ST_XAlign"><xsd:restriction base="xsd:string">
    <xsd:enumeration value="left"/><xsd:enumeration value="center"/><xsd:enumeration value="right"/>
    <xsd:enumeration value="inside"/><xsd:enumeration value="outside"/>
  </xsd:restriction></xsd:simpleType>
  <xsd:simpleType name="ST_YAlign"><xsd:restriction base="xsd:string">
    <xsd:enumeration value="inline"/><xsd:enumeration value="top"/><xsd:enumeration value="center"/>
    <xsd:enumeration value="bottom"/><xsd:enumeration value="inside"/><xsd:enumeration value="outside"/>
  </xsd:restriction></xsd:simpleType>
  <xsd:simpleType name="ST_TwipsMeasure"><xsd:restriction base="xsd:unsignedLong"/></xsd:simpleType>
</xsd:schema>"#;

const WML_STUB_XSD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema"
  xmlns="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
  targetNamespace="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
  elementFormDefault="qualified" attributeFormDefault="qualified">
  <xsd:complexType name="CT_OnOff"><xsd:attribute name="val" type="xsd:string"/></xsd:complexType>
  <xsd:complexType name="CT_Color"><xsd:attribute name="val" type="xsd:hexBinary" use="required"/></xsd:complexType>
  <xsd:complexType name="CT_RPr"><xsd:sequence>
    <xsd:element name="b" type="CT_OnOff" minOccurs="0"/>
    <xsd:element name="i" type="CT_OnOff" minOccurs="0"/>
    <xsd:element name="color" type="CT_Color" minOccurs="0"/>
  </xsd:sequence></xsd:complexType>
  <xsd:group name="EG_RPr"><xsd:sequence><xsd:element name="rPr" type="CT_RPr"/></xsd:sequence></xsd:group>
  <xsd:group name="EG_RPrMath"><xsd:sequence><xsd:element name="rPr" type="CT_RPr"/></xsd:sequence></xsd:group>
  <xsd:group name="EG_RunInnerContent"><xsd:choice><xsd:element name="br"/></xsd:choice></xsd:group>
  <xsd:group name="EG_PContentMath"><xsd:choice><xsd:element name="bookmarkStart"/></xsd:choice></xsd:group>
</xsd:schema>"#;
