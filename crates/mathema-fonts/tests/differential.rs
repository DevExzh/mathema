//! Decode the actual target expansion independently of the host extractor.
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
};

/// The lowercase hex SHA-256 of `bytes`.
fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            write!(hex, "{byte:02x}").unwrap();
            hex
        })
}

include!("inputs/family.rs");

const FACES: [&str; 13] = [
    "Math",
    "RomanRegular",
    "RomanBold",
    "RomanItalic",
    "RomanBoldItalic",
    "SansRegular",
    "SansBold",
    "SansItalic",
    "SansBoldItalic",
    "MonoRegular",
    "MonoItalic",
    "MonoBold",
    "MonoBoldItalic",
];
const HASHES: &str = include_str!("../../../tests/fixtures/font-baseline/c589b329.sha256");

fn oracle(name: &str, bytes: &[u8]) {
    if let Some(dir) = std::env::var_os("MATHEMA_FONT_DUMP_DIR") {
        let p = Path::new(&dir).join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }
    let digest = sha256_hex(bytes);
    let expected = HASHES
        .lines()
        .find_map(|line| {
            let (hash, path) = line.split_once("  ")?;
            (path == name).then_some(hash)
        })
        .unwrap();
    if digest != expected
        && let Some(dir) = std::env::var_os("MATHEMA_FONT_BASELINE_DIR")
    {
        let old = fs::read(Path::new(&dir).join(name)).unwrap();
        let pos = bytes
            .iter()
            .zip(&old)
            .position(|(a, b)| a != b)
            .unwrap_or(bytes.len().min(old.len()));
        let line = bytes[..pos].iter().filter(|&&b| b == b'\n').count();
        panic!(
            "{name} at byte {pos}, record {}: expected {:?}, got {:?}",
            line + 1,
            String::from_utf8_lossy(&old).lines().nth(line),
            String::from_utf8_lossy(bytes).lines().nth(line)
        );
    }
    assert_eq!(
        digest, expected,
        "{name}: set MATHEMA_FONT_BASELINE_DIR to a reference capture for the first differing record"
    );
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}
fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn slice<'a>(index: &[u8], data: &'a [u8], i: usize) -> &'a [u8] {
    &data[u32_at(index, 4 * i)..u32_at(index, 4 * i + 4)]
}

struct Paths<'a> {
    paths: &'a [u8],
    refs: &'a [u8],
    contours: &'a [u8],
    commands: &'a [u8],
}

fn var(bytes: &mut &[u8]) -> u32 {
    let mut value = 0;
    for shift in (0..32).step_by(7) {
        let (&b, rest) = bytes.split_first().unwrap();
        *bytes = rest;
        value |= u32::from(b & 127) << shift;
        if b < 128 {
            return value;
        }
    }
    panic!("invalid LEB128")
}

fn signed(bytes: &mut &[u8]) -> i32 {
    let n = var(bytes);
    ((n >> 1) as i32) ^ -((n & 1) as i32)
}

#[derive(Default)]
struct Drawing {
    events: String,
    svg: String,
    last: char,
    number: bool,
    bounds: Option<[i16; 4]>,
}

impl Drawing {
    fn cmd(&mut self, op: char) {
        self.events.push(op);
        if self.last != op || matches!(op, 'M' | 'Z') {
            self.svg.push(op);
            self.number = false;
        }
        self.last = op;
    }
    fn point(&mut self, x: i32, y: i32) {
        let (x, y) = (i16::try_from(x).unwrap(), i16::try_from(y).unwrap());
        let b = self.bounds.get_or_insert([x, y, x, y]);
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        write!(self.events, " {x} {y}").unwrap();
        for v in [i32::from(x), -i32::from(y)] {
            if self.number && v >= 0 {
                self.svg.push(' ');
            }
            write!(self.svg, "{v}").unwrap();
            self.number = true;
        }
    }
}

impl Paths<'_> {
    fn draw(&self, id: u16) -> Drawing {
        let mut drawing = Drawing::default();
        if id == 0 {
            return drawing;
        }
        let mut refs = slice(self.paths, self.refs, usize::from(id - 1));
        while !refs.is_empty() {
            let contour = var(&mut refs);
            let mut x = signed(&mut refs);
            let mut y = signed(&mut refs);
            drawing.cmd('M');
            drawing.point(x, y);
            let mut body = slice(self.contours, self.commands, contour as usize);
            while let Some((&tag, rest)) = body.split_first() {
                body = rest;
                drawing.cmd(char::from(tag));
                let points = match tag {
                    b'L' => 1,
                    b'Q' => 2,
                    b'C' => 3,
                    _ => panic!("bad contour tag {tag}"),
                };
                for _ in 0..points {
                    x += signed(&mut body);
                    y += signed(&mut body);
                    drawing.point(x, y);
                }
            }
            drawing.cmd('Z');
        }
        drawing
    }
}

type Map = BTreeMap<u32, u16>;

fn expand_runs(bytes: &[u8], pos: usize, count: usize, gids: u16) -> Map {
    let mut map = Map::new();
    for r in bytes[pos..pos + 8 * count].as_chunks::<8>().0 {
        let first = u32_at(r, 0) as u32;
        for delta in 0..=u16_at(r, 4) {
            let cp = first + u32::from(delta);
            assert!(char::from_u32(cp).is_some());
            let gid = u16_at(r, 6).checked_add(delta).unwrap();
            assert!(gid < gids);
            assert!(map.insert(cp, gid).is_none());
        }
    }
    map
}

fn records<const N: usize>(bytes: &[u8]) -> impl Iterator<Item = [u16; N]> + '_ {
    assert_eq!(bytes.len() % (2 * N), 0);
    bytes
        .as_chunks::<2>()
        .0
        .as_chunks::<N>()
        .0
        .iter()
        .map(|row| row.map(u16::from_le_bytes))
}

type Aliases = BTreeMap<u16, [Option<u16>; 3]>;

fn math_dump(sections: &[&[u8]], count: u16) -> Aliases {
    let [
        constants,
        italics,
        accents,
        scripts,
        vertical,
        horizontal,
        variants,
        parts,
        _coverage,
    ] = sections
    else {
        panic!("Math directory")
    };
    let constants: Vec<_> = records::<1>(constants).map(|[word]| word).collect();
    assert_eq!(constants.len(), 57);
    // Project v2 onto the 18 signed constants and two unsigned values in the
    // frozen renderer's trace. Their original order predates this format.
    let values = [
        5, 38, 44, 47, 51, 37, 40, 27, 26, 11, 8, 49, 50, 6, 52, 53, 54, 55,
    ]
    .map(|i| constants[i] as i16);
    let display_min = constants[3];
    let mut out = format!("constants {values:?} {display_min} {}\n", constants[56]);
    let mut lines = vec![String::new(); usize::from(count)];
    let mut aliases = Aliases::new();
    for (tag, bytes) in [('i', italics), ('a', accents)] {
        for [base, value] in records(bytes) {
            writeln!(lines[base as usize], "{tag} {base} {}", value as i16).unwrap();
        }
    }
    for [base, a, b] in records(scripts) {
        writeln!(lines[base as usize], "s {base} {a} {b}").unwrap();
        aliases.insert(base, [Some(a), Some(b), None]);
    }
    let variants: Vec<_> = records::<2>(variants).collect();
    let parts: Vec<_> = records::<5>(parts).collect();
    let mut next_variant = 0;
    let mut next_part = 0;
    for (axis, bytes, expected_assemblies) in [('v', vertical, 43), ('h', horizontal, 71)] {
        let mut assemblies = 0;
        for [base, start, n, pstart, np, present, _correction] in records::<7>(bytes) {
            assert_eq!(usize::from(start), next_variant);
            assert_eq!(usize::from(pstart), next_part);
            next_variant += usize::from(n);
            next_part += usize::from(np);
            let line = &mut lines[base as usize];
            let sizes = &variants[usize::from(start)..usize::from(start) + usize::from(n)];
            assert!(sizes.is_sorted_by_key(|v| v[1]));
            for [gid, adv] in sizes {
                writeln!(line, "{axis} {base} {gid} {adv}").unwrap();
            }

            let stored = &parts[usize::from(pstart)..next_part];
            assert_eq!(present, u16::from(!stored.is_empty()));
            assemblies += usize::from(present);
            if axis == 'v' {
                for [gid, a, b, adv, flags] in stored {
                    writeln!(line, "p {base} {gid} {a} {b} {adv} {flags}").unwrap();
                }
            }
            if axis == 'v' {
                aliases.entry(base).or_default()[2] = sizes
                    .iter()
                    .find(|v| v[1] >= display_min)
                    .or_else(|| sizes.last())
                    .map(|v| v[0]);
            }
        }
        assert_eq!(assemblies, expected_assemblies);
    }
    assert_eq!(next_part, parts.len());
    assert_eq!(next_variant, variants.len());
    for line in lines {
        out.push_str(&line);
    }
    oracle("faces/math-tables.txt", out.as_bytes());
    aliases
}

fn lookups(maps: &[Map], aliases: &Aliases, coverage: &[u8]) {
    assert_eq!(coverage.len(), 16384);
    let mut covered = BTreeSet::new();
    for ch in (0..=0x10ffff).filter_map(char::from_u32) {
        let cp = ch as u32;
        let ink = if cp < 0x20000 {
            coverage[cp as usize / 8] & (1 << (cp % 8)) != 0
        } else {
            maps[0].get(&cp).is_some_and(|&g| g != 0)
        };
        if ink
            || ch.is_ascii_graphic()
            || ch.is_whitespace()
            || ch.is_control()
            || matches!(cp,
            0xad|0x34f|0x180e|0x200b..=0x200f|0x202a..=0x202e|0x2060..=0x206f|0xfe00..=0xfe0f|0xfeff)
        {
            covered.insert(cp);
        }
    }
    for (i, id) in FACES
        .into_iter()
        .chain(["MathScript", "MathScriptScript", "MathDisplay"])
        .enumerate()
    {
        let map = &maps[if i < 13 { i } else { 0 }];
        let mut out = String::new();
        let mut codes = covered.clone();
        if (1..FACES.len()).contains(&i) {
            // Text faces supplement the math coverage only with a real glyph.
            codes.extend(
                map.iter()
                    .filter_map(|(&cp, &gid)| (gid != 0).then_some(cp)),
            );
        }
        for cp in codes {
            writeln!(out, "covered {cp}").unwrap();
            if i >= 13
                && let Some(gid) = map
                    .get(&cp)
                    .and_then(|g| aliases.get(g))
                    .and_then(|a| a[i - 13])
            {
                writeln!(out, "alias {cp} {gid}").unwrap();
            }
        }
        oracle(&format!("lookups/{id}.txt"), out.as_bytes());
    }
}

#[test]
fn matches_frozen_renderer_for_every_gid_and_scalar() {
    let data = MATHEMA_FONT_DATA;
    assert_eq!(&data[..8], b"Mathema\x02");
    let index = &data[8..8 + 17 * 4];
    assert_eq!(u32_at(index, 0), 8 + 17 * 4);
    assert_eq!(u32_at(index, 64), data.len());
    let sections: Vec<_> = (0..16).map(|i| slice(index, data, i)).collect();
    let paths = Paths {
        paths: sections[3],
        refs: sections[4],
        contours: sections[5],
        commands: sections[6],
    };
    let mut maps = Vec::new();
    let mut glyph_count = 0usize;
    assert_eq!(sections[0].len(), FACES.len() * 24);
    for (face, desc) in FACES.iter().zip(sections[0].as_chunks::<24>().0) {
        let upem = u16_at(desc, 0);
        let count = u16_at(desc, 2);
        glyph_count += usize::from(count);
        let unicode = expand_runs(sections[2], u32_at(desc, 8), u32_at(desc, 12), count);
        let overrides = expand_runs(sections[2], u32_at(desc, 16), u32_at(desc, 20), count);
        let cps: BTreeSet<_> = unicode.keys().chain(overrides.keys()).collect();
        let mut out = format!("upem {upem} gids {count}\n");
        for cp in cps {
            if let Some(g) = unicode.get(cp) {
                writeln!(out, "u {cp} {g}").unwrap();
            }
            if let Some(g) = overrides.get(cp) {
                writeln!(out, "r {cp} {g}").unwrap();
            }
        }
        for n in 0..count {
            let row = &sections[1][u32_at(desc, 4) + 12 * usize::from(n)..];
            let id = u16_at(row, 10);
            let bbox = (id != 0).then(|| std::array::from_fn(|i| u16_at(row, 2 + 2 * i) as i16));
            let d = paths.draw(id);
            assert_eq!(d.bounds, bbox, "{face} gid {n}");
            writeln!(
                out,
                "g {n} {} {bbox:?} {}|{}",
                u16_at(row, 0),
                d.events,
                d.svg
            )
            .unwrap();
        }
        oracle(&format!("faces/{face}.txt"), out.as_bytes());
        maps.push(unicode);
    }
    let aliases = math_dump(&sections[7..], u16_at(sections[0], 2));
    oracle("faces/math-coverage.bin", sections[15]);
    lookups(&maps, &aliases, sections[15]);
    assert_eq!(glyph_count, 14514);
    assert_eq!(
        sha256_hex(data),
        include_str!("inputs/payload.sha256").trim()
    );
    eprintln!(
        "{glyph_count} glyphs, {} paths, {} contours, {} bytes, sha256 {}",
        paths.paths.len() / 4 - 1,
        paths.contours.len() / 4 - 1,
        data.len(),
        sha256_hex(data)
    );
    if let Some(dir) = std::env::var_os("MATHEMA_FONT_DUMP_DIR") {
        fs::write(Path::new(&dir).join("Mathema-v2.bin"), data).unwrap();
    }
}

#[test]
fn source_fonts_match_frozen_hashes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/render/fonts");
    let manifest = include_str!("../../../tests/fixtures/font-baseline/inputs.sha256");
    let mut total = 0;
    for line in manifest.lines() {
        let (hash, name) = line.split_once("  ").unwrap();
        let bytes = fs::read(dir.join(name)).unwrap();
        assert_eq!(sha256_hex(&bytes), hash, "{name}");
        total += bytes.len();
    }
    assert_eq!(total, 1882416);
    assert!(MATHEMA_FONT_DATA.len() < total);
}
