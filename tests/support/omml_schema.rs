use std::collections::HashMap;

use mathema::{OmmlOptions, OmmlRunProperties};

pub(crate) fn dialects() -> [OmmlOptions; 3] {
    [
        OmmlOptions::default(),
        OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl),
        OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl),
    ]
}

/// One particle of a sequence content model: child name, min, max.
type Particle = (&'static str, usize, usize);

const MANY: usize = usize::MAX;
/// Any element of `EG_OMathMathElements`.
const MATH: &str = "#math";
const MATH_ELEMENTS: [&str; 20] = [
    "acc",
    "bar",
    "box",
    "borderBox",
    "d",
    "eqArr",
    "f",
    "func",
    "groupChr",
    "limLow",
    "limUpp",
    "m",
    "nary",
    "phant",
    "rad",
    "sPre",
    "sSub",
    "sSubSup",
    "sSup",
    "r",
];

/// Content models of the math elements the writer emits, transcribed from
/// `shared-math.xsd`. Every model there is a plain sequence.
fn content_models() -> HashMap<&'static str, Vec<Particle>> {
    let arg = vec![("argPr", 0, 1), (MATH, 0, MANY), ("ctrlPr", 0, 1)];
    let mut m: HashMap<&'static str, Vec<Particle>> = HashMap::new();
    m.insert("oMathPara", vec![("oMathParaPr", 0, 1), ("oMath", 1, MANY)]);
    m.insert("oMathParaPr", vec![("jc", 0, 1)]);
    m.insert("oMath", vec![(MATH, 0, MANY)]);
    for a in ["e", "num", "den", "sub", "sup", "deg", "lim", "fName"] {
        m.insert(a, arg.clone());
    }
    m.insert("r", vec![("rPr", 0, 1), ("#host", 0, 1), ("t", 0, MANY)]);
    m.insert(
        "rPr",
        vec![
            ("lit", 0, 1),
            ("nor", 0, 1),
            ("scr", 0, 1),
            ("sty", 0, 1),
            ("brk", 0, 1),
            ("aln", 0, 1),
        ],
    );
    m.insert("acc", vec![("accPr", 0, 1), ("e", 1, 1)]);
    m.insert("accPr", vec![("chr", 0, 1), ("ctrlPr", 0, 1)]);
    m.insert("bar", vec![("barPr", 0, 1), ("e", 1, 1)]);
    m.insert("barPr", vec![("pos", 0, 1), ("ctrlPr", 0, 1)]);
    m.insert("box", vec![("boxPr", 0, 1), ("e", 1, 1)]);
    m.insert(
        "boxPr",
        vec![
            ("opEmu", 0, 1),
            ("noBreak", 0, 1),
            ("diff", 0, 1),
            ("brk", 0, 1),
            ("aln", 0, 1),
            ("ctrlPr", 0, 1),
        ],
    );
    m.insert("borderBox", vec![("borderBoxPr", 0, 1), ("e", 1, 1)]);
    m.insert(
        "borderBoxPr",
        vec![
            ("hideTop", 0, 1),
            ("hideBot", 0, 1),
            ("hideLeft", 0, 1),
            ("hideRight", 0, 1),
            ("strikeH", 0, 1),
            ("strikeV", 0, 1),
            ("strikeBLTR", 0, 1),
            ("strikeTLBR", 0, 1),
            ("ctrlPr", 0, 1),
        ],
    );
    m.insert("d", vec![("dPr", 0, 1), ("e", 1, MANY)]);
    m.insert(
        "dPr",
        vec![
            ("begChr", 0, 1),
            ("sepChr", 0, 1),
            ("endChr", 0, 1),
            ("grow", 0, 1),
            ("shp", 0, 1),
            ("ctrlPr", 0, 1),
        ],
    );
    m.insert("eqArr", vec![("eqArrPr", 0, 1), ("e", 1, MANY)]);
    m.insert("f", vec![("fPr", 0, 1), ("num", 1, 1), ("den", 1, 1)]);
    m.insert("fPr", vec![("type", 0, 1), ("ctrlPr", 0, 1)]);
    m.insert("func", vec![("funcPr", 0, 1), ("fName", 1, 1), ("e", 1, 1)]);
    m.insert("groupChr", vec![("groupChrPr", 0, 1), ("e", 1, 1)]);
    m.insert(
        "groupChrPr",
        vec![
            ("chr", 0, 1),
            ("pos", 0, 1),
            ("vertJc", 0, 1),
            ("ctrlPr", 0, 1),
        ],
    );
    m.insert(
        "limLow",
        vec![("limLowPr", 0, 1), ("e", 1, 1), ("lim", 1, 1)],
    );
    m.insert(
        "limUpp",
        vec![("limUppPr", 0, 1), ("e", 1, 1), ("lim", 1, 1)],
    );
    m.insert("m", vec![("mPr", 0, 1), ("mr", 1, MANY)]);
    m.insert(
        "mPr",
        vec![
            ("baseJc", 0, 1),
            ("plcHide", 0, 1),
            ("mcs", 0, 1),
            ("ctrlPr", 0, 1),
        ],
    );
    m.insert("mcs", vec![("mc", 1, MANY)]);
    m.insert("mc", vec![("mcPr", 0, 1)]);
    m.insert("mcPr", vec![("count", 0, 1), ("mcJc", 0, 1)]);
    m.insert("mr", vec![("e", 1, MANY)]);
    m.insert(
        "nary",
        vec![("naryPr", 0, 1), ("sub", 1, 1), ("sup", 1, 1), ("e", 1, 1)],
    );
    m.insert(
        "naryPr",
        vec![
            ("chr", 0, 1),
            ("limLoc", 0, 1),
            ("grow", 0, 1),
            ("subHide", 0, 1),
            ("supHide", 0, 1),
            ("ctrlPr", 0, 1),
        ],
    );
    m.insert("phant", vec![("phantPr", 0, 1), ("e", 1, 1)]);
    m.insert(
        "phantPr",
        vec![
            ("show", 0, 1),
            ("zeroWid", 0, 1),
            ("zeroAsc", 0, 1),
            ("zeroDesc", 0, 1),
            ("transp", 0, 1),
            ("ctrlPr", 0, 1),
        ],
    );
    m.insert("rad", vec![("radPr", 0, 1), ("deg", 1, 1), ("e", 1, 1)]);
    m.insert("radPr", vec![("degHide", 0, 1), ("ctrlPr", 0, 1)]);
    m.insert(
        "sPre",
        vec![("sPrePr", 0, 1), ("sub", 1, 1), ("sup", 1, 1), ("e", 1, 1)],
    );
    m.insert("sSub", vec![("sSubPr", 0, 1), ("e", 1, 1), ("sub", 1, 1)]);
    m.insert("sSup", vec![("sSupPr", 0, 1), ("e", 1, 1), ("sup", 1, 1)]);
    m.insert(
        "sSubSup",
        vec![
            ("sSubSupPr", 0, 1),
            ("e", 1, 1),
            ("sub", 1, 1),
            ("sup", 1, 1),
        ],
    );
    m
}

/// Allowed `m:val` values of the simple-typed leaf properties.
fn value_ok(element: &str, value: &str) -> bool {
    let on_off = ["0", "1", "on", "off", "true", "false"];
    match element {
        "sty" => ["p", "b", "i", "bi"].contains(&value),
        "scr" => [
            "roman",
            "script",
            "fraktur",
            "double-struck",
            "sans-serif",
            "monospace",
        ]
        .contains(&value),
        "jc" => ["left", "right", "center", "centerGroup"].contains(&value),
        "limLoc" => ["undOvr", "subSup"].contains(&value),
        "type" => ["bar", "skw", "lin", "noBar"].contains(&value),
        "pos" | "vertJc" => ["top", "bot"].contains(&value),
        "mcJc" => ["left", "center", "right", "inside", "outside"].contains(&value),
        "count" => value.parse::<u32>().is_ok_and(|n| (1..=255).contains(&n)),
        // CT_Char: at most one character.
        "chr" | "begChr" | "sepChr" | "endChr" => value.chars().count() <= 1,
        _ => on_off.contains(&value),
    }
}

struct Frame {
    local: String,
    children: Vec<String>,
}

fn check_sequence(parent: &str, children: &[String], model: &[Particle], xml: &str) {
    let mut idx = 0;
    let mut used = 0;
    for child in children {
        loop {
            assert!(
                idx < model.len(),
                "<m:{child}> not allowed here in <m:{parent}> (children {children:?})\n{xml}"
            );
            let (name, _, max) = model[idx];
            let matches = name == child.as_str()
                || (name == MATH && MATH_ELEMENTS.contains(&child.as_str()))
                || (name == "#host" && (child == "w:rPr" || child == "a:rPr"));
            if matches && used < max {
                used += 1;
                break;
            }
            assert!(
                used >= model[idx].1,
                "<m:{parent}> misses <m:{name}>\n{xml}"
            );
            idx += 1;
            used = 0;
        }
    }
    let first_missing = model[idx.min(model.len())..]
        .iter()
        .enumerate()
        .find(|&(i, &(_, min, _))| if i == 0 { used < min } else { min > 0 });
    assert!(
        first_missing.is_none(),
        "<m:{parent}> misses a required child {first_missing:?} (children {children:?})\n{xml}"
    );
    if parent == "rPr" {
        let nor = children.iter().any(|c| c == "nor");
        let style = children.iter().any(|c| c == "scr" || c == "sty");
        assert!(!(nor && style), "m:nor excludes m:scr/m:sty\n{xml}");
    }
}

/// Check well-formedness, declared prefixes and the math content models.
pub(crate) fn check_schema(xml: &str) {
    use quick_xml::events::Event;
    let models = content_models();
    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().expand_empty_elements = true;
    let mut declared: Vec<String> = vec!["xml".into()];
    let mut stack: Vec<Frame> = Vec::new();
    loop {
        match reader
            .read_event()
            .unwrap_or_else(|e| panic!("not well-formed: {e}\n{xml}"))
        {
            Event::Start(e) => {
                let qname = e.name().into_inner().to_owned();
                for attr in e.attributes() {
                    let attr = attr.unwrap();
                    let key = attr.key.into_inner();
                    if let Some(prefix) = key.strip_prefix("xmlns:") {
                        declared.push(prefix.to_owned());
                    } else if let Some((prefix, _)) = key.split_once(':') {
                        assert!(
                            declared.iter().any(|d| d == prefix),
                            "undeclared attribute prefix {key}\n{xml}"
                        );
                    }
                }
                let (prefix, local) = qname
                    .split_once(':')
                    .expect("writer output is always prefixed");
                assert!(
                    declared.iter().any(|d| d == prefix),
                    "undeclared prefix {prefix}\n{xml}"
                );
                if prefix == "m"
                    && let Some(val) = e.try_get_attribute("m:val").unwrap()
                {
                    let value = val
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .unwrap();
                    assert!(
                        value_ok(local, &value),
                        "invalid m:val {value:?} on <m:{local}>\n{xml}"
                    );
                }
                let recorded = if prefix == "m" {
                    local.to_owned()
                } else {
                    qname.clone()
                };
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(recorded);
                }
                stack.push(Frame {
                    local: if prefix == "m" {
                        local.to_owned()
                    } else {
                        qname
                    },
                    children: Vec::new(),
                });
            },
            Event::End(_) => {
                let frame = stack.pop().unwrap();
                if let Some(model) = models.get(frame.local.as_str()) {
                    check_sequence(&frame.local, &frame.children, model, xml);
                }
            },
            Event::Eof => break,
            _ => {},
        }
    }
    assert!(stack.is_empty());
}
