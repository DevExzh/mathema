use super::*;
use read_fonts::{FontRef, TableProvider, ps::charstring::CommandSink, types::Fixed};
use syn::parse::Parser;

fn workspace_math() -> Option<Vec<u8>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    // Cargo omits the workspace differential suite from the published package.
    // In a checkout a missing font must still fail its tests.
    dir.join("tests/differential.rs")
        .try_exists()
        .unwrap()
        .then(|| fs::read(dir.join("../../src/render/fonts/LatinModernMath-Regular.otf")).unwrap())
}

fn tag_offset(data: &[u8], tag: &[u8; 4]) -> usize {
    let dir = FontRef::new(data).unwrap();
    dir.table_directory()
        .table_records()
        .iter()
        .find(|r| r.tag() == read_fonts::types::Tag::new(tag))
        .unwrap()
        .offset() as usize
}

fn be16(bytes: &[u8], pos: usize) -> usize {
    u16::from_be_bytes(bytes[pos..pos + 2].try_into().unwrap()) as usize
}

#[test]
fn malformed_tables_have_specific_errors() {
    let Some(math) = workspace_math() else { return };
    let check = |edit: fn(&mut [u8]), needle: &str| {
        let mut bytes = math.clone();
        edit(&mut bytes);
        let msg = extract::face(&mut pack::Family::default(), 0, &bytes).unwrap_err();
        assert!(msg.contains(needle), "{needle}: {msg}");
    };
    check(|b| b[..4].copy_from_slice(b"ttcf"), "OTTO");
    check(
        |b| b[20..24].copy_from_slice(&u32::MAX.to_be_bytes()),
        "range outside file",
    );
    check(
        |b| {
            let p = tag_offset(b, b"head") + 18;
            b[p..p + 2].fill(0);
        },
        "UPEM",
    );
    check(
        |b| {
            let p = tag_offset(b, b"hhea") + 34;
            b[p..p + 2].fill(0);
        },
        "hmtx",
    );
    check(
        |b| {
            let p = tag_offset(b, b"maxp") + 4;
            b[p..p + 2].copy_from_slice(&4803u16.to_be_bytes());
        },
        "hmtx",
    );
    check(
        |b| {
            let p = tag_offset(b, b"MATH") + 4;
            b[p..p + 2].fill(0);
        },
        "missing required",
    );
    check(
        |b| {
            let m = tag_offset(b, b"MATH");
            let constants = m + be16(b, m + 4);
            // MathLeading is the first MathValueRecord. Its device offset is null.
            b[constants + 10..constants + 12].copy_from_slice(&1u16.to_be_bytes());
        },
        "device-adjusted MathValue",
    );
    check(
        |b| {
            let m = tag_offset(b, b"MATH");
            let variants = m + be16(b, m + 8);
            let cons = variants + be16(b, variants + 10);
            b[cons + 4..cons + 6].copy_from_slice(&u16::MAX.to_be_bytes());
        },
        "variant of GID",
    );
    check(
        |b| {
            let p = tag_offset(b, b"GSUB");
            let f = p + be16(b, p + 6);
            let len = be16(b, f);
            for r in b[f + 2..f + 2 + 6 * len].as_chunks_mut::<6>().0 {
                if &r[..4] == b"ssty" {
                    r[..4].copy_from_slice(b"xxxx");
                }
            }
        },
        "missing ssty",
    );
    check(
        |b| {
            let c = tag_offset(b, b"cmap");
            let off = u32::from_be_bytes(b[c + 8..c + 12].try_into().unwrap());
            let pos = c + off as usize;
            b[pos + 2..pos + 4].copy_from_slice(&2u16.to_be_bytes());
        },
        "cmap: record 0",
    );
}

#[test]
fn empty_paths_and_ink_have_distinct_representations() {
    let mut pool = outline::Pool::default();
    assert_eq!(
        pool.insert(outline::Outline::default()).unwrap(),
        ([0; 4], 0)
    );
    let mut dot = outline::Outline::default();
    dot.move_to(Fixed::ZERO, Fixed::ZERO);
    dot.line_to(Fixed::ZERO, Fixed::ZERO);
    dot.close();
    assert_eq!(pool.insert(dot).unwrap(), ([0; 4], 1));
    let mut fractional = outline::Outline::default();
    fractional.move_to(Fixed::from_bits(1), Fixed::ZERO);
    fractional.close();
    assert!(pool.insert(fractional).unwrap_err().contains("nonintegral"));
    let mut broken = outline::Outline::default();
    broken.close();
    assert!(pool.insert(broken).unwrap_err().contains("outside contour"));
    assert!(short(65536, "path ID").is_err());
}

#[test]
fn validates_face_inventory_before_io() {
    let error = |source| {
        let inputs = Punctuated::<Input, Token![,]>::parse_terminated
            .parse_str(source)
            .unwrap();
        expand(inputs, Path::new(".")).unwrap_err().to_string()
    };
    assert!(error(r#"Math => math("x")"#).contains("missing faces: RomanRegular"));
    assert!(error(r#"Math => math("x"), Math => math("y")"#).contains("duplicate face ID"));
    assert!(error(r#"Math => math("x"), RomanItalic => text("x")"#).contains("distinct relative"));
    assert!(error(r#"RomanItalic => math("x")"#).contains("wrong face role"));
}

#[test]
fn unused_math_fields_in_the_source_profile() {
    let Some(math) = workspace_math() else { return };
    let font = FontRef::new(&math).unwrap();
    let info = font.math().unwrap().math_glyph_info().unwrap();
    assert_eq!(
        info.extended_shape_coverage()
            .unwrap()
            .unwrap()
            .iter()
            .count(),
        250
    );
    assert!(info.math_kern_info().is_none());
}
