use mathema::MathNode;

/// Collect the bases of leading scripts in tree order.
fn prescript_bases(nodes: &[MathNode], out: &mut Vec<String>) {
    for node in nodes {
        match node {
            MathNode::PreScripts { base, .. } => {
                out.push(format!("{base:?}"));
                prescript_bases(std::slice::from_ref(base), out);
            },
            MathNode::Row(children) | MathNode::Styled(_, children) => {
                prescript_bases(children, out)
            },
            MathNode::Array { rows, .. } => {
                for cell in rows.iter().flatten() {
                    prescript_bases(cell, out);
                }
            },
            MathNode::Fenced { content, .. } => {
                for item in content {
                    if let mathema::ast::FencedItem::Element(n) = item {
                        prescript_bases(std::slice::from_ref(n), out);
                    }
                }
            },
            MathNode::Subscript { base, sub: s, .. }
            | MathNode::Superscript { base, sup: s, .. } => {
                prescript_bases(std::slice::from_ref(base), out);
                prescript_bases(std::slice::from_ref(s), out);
            },
            MathNode::SubSup { base, sub, sup, .. } => {
                for n in [base, sub, sup] {
                    prescript_bases(std::slice::from_ref(n), out);
                }
            },
            MathNode::Nary { body, sub, sup, .. } => {
                prescript_bases(std::slice::from_ref(body), out);
                for n in [sub, sup].into_iter().flatten() {
                    prescript_bases(std::slice::from_ref(n), out);
                }
            },
            MathNode::Fraction { num, den, .. } => {
                prescript_bases(std::slice::from_ref(num), out);
                prescript_bases(std::slice::from_ref(den), out);
            },
            _ => {},
        }
    }
}

pub(crate) fn bases(expr: &mathema::MathExpr) -> Vec<String> {
    let mut out = Vec::new();
    prescript_bases(&expr.nodes, &mut out);
    out
}
