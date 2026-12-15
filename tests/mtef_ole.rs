//! MTEF in OLE compound files (CFB): the `oleObject*.bin` an Office document
//! embeds, stored ones from `tests/fixtures/mtef-ole/` (one from a real
//! document, two built by `tests/fixtures/mtef/synthetic.py`) and containers
//! built here, including damaged and hostile ones.

use std::path::Path;
use std::time::{Duration, Instant};

use mathema::reader::mtef::{MtefReader, OleEquationKind};
use mathema::{
    Config, DiagnosticKind, Error, RequestControl, Strictness, from_mtef_bytes,
    from_mtef_bytes_with,
};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .unwrap()
}

fn lenient() -> Config {
    Config::default().with_strictness(Strictness::Lenient)
}

fn message(error: Error) -> String {
    error.to_string()
}

// ── Stored containers ────────────────────────────────────────────────────

#[test]
fn stored_containers_read_like_their_streams() {
    let cases = [
        ("govdocs-docx-oleobject.bin", "Equation Native", r"\geq"),
        (
            "synthetic-equation-native-object.bin",
            "Equation Native",
            r"f(x)= \exp \left( -\frac{x}{2} \right)",
        ),
        (
            "synthetic-ole1-equation.bin",
            "\u{1}Ole10Native",
            r"s_i= 2{t}_i+ u_{1i};i= 1,2",
        ),
    ];
    for (name, stream, latex) in cases {
        let bytes = fixture(&format!("mtef-ole/{name}"));
        let result = from_mtef_bytes(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(result.to_latex().unwrap(), latex, "{name}");
        let info = result.mtef_info().unwrap();
        assert_eq!(info.ole_stream.as_deref(), Some(stream), "{name}");

        let found = MtefReader::ole_equations(&bytes).unwrap();
        assert_eq!(found.len(), 1, "{name}");
        assert_eq!(found[0].path, stream, "{name}");
        // Read on its own, the equation reads as the container does.
        let alone = found[0].read(&Config::default()).unwrap();
        assert_eq!(alone.to_mathml().unwrap(), result.to_mathml().unwrap());
        assert_eq!(
            alone.mtef_info().unwrap().ole_stream.as_deref(),
            Some(stream)
        );
        let kind = if stream == "Equation Native" {
            OleEquationKind::EquationNative
        } else {
            OleEquationKind::Ole1
        };
        assert_eq!(found[0].kind, kind);
    }
}

#[test]
fn an_ole1_buffer_reports_its_slack() {
    let bytes = fixture("mtef-ole/synthetic-ole1-equation.bin");
    let result = from_mtef_bytes(&bytes).unwrap();
    assert!(
        result
            .diagnostics()
            .iter()
            .any(|d| d.kind == DiagnosticKind::Warning
                && d.message
                    .contains("ignored 41 bytes of OLE 1 buffer leftovers")),
        "{:?}",
        result.diagnostics()
    );
    // Without the container the same bytes are not known to be a buffer.
    let data = &MtefReader::ole_equations(&bytes).unwrap()[0].data;
    assert!(from_mtef_bytes(data).is_err());
    assert!(from_mtef_bytes_with(data, &lenient()).is_ok());
}

#[test]
fn every_byte_of_a_stored_container_can_be_damaged() {
    for name in [
        "govdocs-docx-oleobject.bin",
        "synthetic-equation-native-object.bin",
        "synthetic-ole1-equation.bin",
    ] {
        let original = fixture(&format!("mtef-ole/{name}"));
        for at in 0..original.len() {
            for value in [
                0x00,
                0xFF,
                original[at] ^ 0x01,
                original[at].wrapping_add(0x80),
            ] {
                let mut bytes = original.clone();
                bytes[at] = value;
                let _ = from_mtef_bytes(&bytes);
                let _ = from_mtef_bytes_with(&bytes, &lenient());
                let _ = MtefReader::ole_equations(&bytes);
            }
        }
        for len in 0..original.len() {
            let _ = from_mtef_bytes(&original[..len]);
            let _ = MtefReader::ole_equations(&original[..len]);
        }
    }
}

// ── A small CFB writer ─────────────────────────────────────────────────

const END: u32 = 0xFFFF_FFFE;
const FREE: u32 = 0xFFFF_FFFF;
const FAT_SECT: u32 = 0xFFFF_FFFD;

enum Node {
    Storage(&'static str, Vec<Node>),
    Stream(&'static str, Vec<u8>),
}

struct Entry {
    name: String,
    kind: u8,
    child: u32,
    right: u32,
    start: u32,
    size: u64,
}

/// Where the parts of a built container are, for tests that damage them.
struct Built {
    bytes: Vec<u8>,
    sector_len: usize,
    /// Byte offset of the FAT sector.
    fat: usize,
    /// Byte offset of the first directory entry.
    directory: usize,
}

impl Built {
    fn set_u32(&mut self, at: usize, value: u32) {
        self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn set_fat(&mut self, sector: u32, next: u32) {
        let at = self.fat + 4 * sector as usize;
        self.set_u32(at, next);
    }
    fn entry(&self, index: usize) -> usize {
        self.directory + 128 * index
    }
}

/// Build a CFB file holding `nodes` under its root: version 3 with 512-byte
/// sectors, or version 4 with 4096-byte ones. Streams shorter than 4096
/// bytes go to the mini stream. One FAT sector; siblings are chained through
/// their right links.
fn build(nodes: Vec<Node>, version4: bool) -> Built {
    let sector_len: usize = if version4 { 4096 } else { 512 };
    let mut entries = vec![Entry {
        name: "Root Entry".into(),
        kind: 5,
        child: FREE,
        right: FREE,
        start: END,
        size: 0,
    }];
    let mut mini = Vec::new();
    let mut mini_fat: Vec<u32> = Vec::new();
    let mut large: Vec<(usize, Vec<u8>)> = Vec::new();
    fn add(
        nodes: Vec<Node>,
        parent: usize,
        entries: &mut Vec<Entry>,
        mini: &mut Vec<u8>,
        mini_fat: &mut Vec<u32>,
        large: &mut Vec<(usize, Vec<u8>)>,
    ) {
        let mut previous: Option<usize> = None;
        for node in nodes {
            let index = entries.len();
            let (name, kind) = match &node {
                Node::Storage(name, _) => (*name, 1),
                Node::Stream(name, _) => (*name, 2),
            };
            entries.push(Entry {
                name: name.into(),
                kind,
                child: FREE,
                right: FREE,
                start: END,
                size: 0,
            });
            match previous {
                None => entries[parent].child = index as u32,
                Some(p) => entries[p].right = index as u32,
            }
            previous = Some(index);
            match node {
                Node::Storage(_, children) => add(children, index, entries, mini, mini_fat, large),
                Node::Stream(_, data) => {
                    entries[index].size = data.len() as u64;
                    if data.len() < 4096 {
                        if !data.is_empty() {
                            let first = mini_fat.len() as u32;
                            let count = data.len().div_ceil(64);
                            for i in 0..count as u32 {
                                mini_fat.push(if i + 1 == count as u32 {
                                    END
                                } else {
                                    first + i + 1
                                });
                            }
                            entries[index].start = first;
                            mini.extend_from_slice(&data);
                            mini.resize(mini.len().div_ceil(64) * 64, 0);
                        }
                    } else {
                        large.push((index, data));
                    }
                },
            }
        }
    }
    add(nodes, 0, &mut entries, &mut mini, &mut mini_fat, &mut large);

    // Sector 0 is the FAT; then the directory, the mini FAT, the mini
    // stream and the large streams.
    let mut sectors: Vec<Vec<u8>> = vec![Vec::new()];
    let mut fat = vec![FAT_SECT];
    let chain = |data: &[u8], sectors: &mut Vec<Vec<u8>>, fat: &mut Vec<u32>| -> u32 {
        if data.is_empty() {
            return END;
        }
        let first = sectors.len() as u32;
        let count = data.len().div_ceil(sector_len);
        for (i, piece) in data.chunks(sector_len).enumerate() {
            let mut sector = piece.to_vec();
            sector.resize(sector_len, 0);
            sectors.push(sector);
            fat.push(if i + 1 == count {
                END
            } else {
                first + i as u32 + 1
            });
        }
        first
    };
    // The directory is written after the streams' starts are known; reserve
    // its sectors first so that its position is fixed.
    let directory_len = (entries.len() * 128).div_ceil(sector_len) * sector_len;
    let directory_start = chain(&vec![0; directory_len], &mut sectors, &mut fat);
    let mini_fat_bytes: Vec<u8> = mini_fat.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mini_fat_start = chain(&mini_fat_bytes, &mut sectors, &mut fat);
    let mini_start = chain(&mini, &mut sectors, &mut fat);
    entries[0].start = mini_start;
    entries[0].size = mini.len() as u64;
    for (index, data) in &large {
        entries[*index].start = chain(data, &mut sectors, &mut fat);
    }
    assert!(
        fat.len() <= sector_len / 4,
        "the test writer has one FAT sector"
    );
    fat.resize(sector_len / 4, FREE);
    sectors[0] = fat.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut directory = Vec::new();
    for entry in &entries {
        let mut raw = [0u8; 128];
        let units: Vec<u16> = entry.name.encode_utf16().collect();
        for (i, unit) in units.iter().enumerate() {
            raw[2 * i..2 * i + 2].copy_from_slice(&unit.to_le_bytes());
        }
        raw[64..66].copy_from_slice(&((units.len() as u16 + 1) * 2).to_le_bytes());
        raw[66] = entry.kind;
        raw[67] = 1;
        raw[68..72].copy_from_slice(&FREE.to_le_bytes());
        raw[72..76].copy_from_slice(&entry.right.to_le_bytes());
        raw[76..80].copy_from_slice(&entry.child.to_le_bytes());
        raw[116..120].copy_from_slice(&entry.start.to_le_bytes());
        raw[120..128].copy_from_slice(&entry.size.to_le_bytes());
        directory.extend_from_slice(&raw);
    }
    directory.resize(directory_len, 0);
    for (i, piece) in directory.chunks(sector_len).enumerate() {
        sectors[directory_start as usize + i] = piece.to_vec();
    }

    let mut header = vec![0u8; sector_len];
    header[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    header[24..26].copy_from_slice(&0x3Eu16.to_le_bytes());
    header[26..28].copy_from_slice(&(if version4 { 4u16 } else { 3 }).to_le_bytes());
    header[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes());
    header[30..32].copy_from_slice(&(if version4 { 12u16 } else { 9 }).to_le_bytes());
    header[32..34].copy_from_slice(&6u16.to_le_bytes());
    let directory_sectors = if version4 {
        directory_len / sector_len
    } else {
        0
    };
    header[40..44].copy_from_slice(&(directory_sectors as u32).to_le_bytes());
    header[44..48].copy_from_slice(&1u32.to_le_bytes());
    header[48..52].copy_from_slice(&directory_start.to_le_bytes());
    header[56..60].copy_from_slice(&4096u32.to_le_bytes());
    header[60..64].copy_from_slice(&mini_fat_start.to_le_bytes());
    let mini_fat_sectors = mini_fat_bytes.len().div_ceil(sector_len) as u32;
    header[64..68].copy_from_slice(&mini_fat_sectors.to_le_bytes());
    header[68..72].copy_from_slice(&END.to_le_bytes());
    header[76..80].copy_from_slice(&0u32.to_le_bytes());
    for i in 1..109 {
        header[76 + 4 * i..80 + 4 * i].copy_from_slice(&FREE.to_le_bytes());
    }
    let mut bytes = header;
    for sector in &sectors {
        bytes.extend_from_slice(sector);
    }
    Built {
        bytes,
        sector_len,
        fat: sector_len,
        directory: sector_len * (directory_start as usize + 1),
    }
}

/// An `Equation Native` stream: `\alpha= \frac{l}{r}` in MTEF 5.
fn equation_native() -> Vec<u8> {
    fixture("mtef/v5-fraction.bin")
}

/// The same stream padded past the mini-stream cutoff with zeros, which
/// the header counts as part of the object.
fn large_equation_native() -> Vec<u8> {
    let mut data = equation_native();
    let size = data.len() - 28 + 5000;
    data[8..12].copy_from_slice(&(size as u32).to_le_bytes());
    data.resize(28 + size, 0);
    data
}

fn comp_obj(user_type: &str, prog_id: &str) -> Vec<u8> {
    let mut out = vec![0u8; 28];
    for s in [user_type, "", prog_id] {
        if s.is_empty() {
            out.extend_from_slice(&0u32.to_le_bytes());
            continue;
        }
        out.extend_from_slice(&(s.len() as u32 + 1).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
        out.push(0);
    }
    out
}

fn ole10(data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(data);
    out
}

const FRACTION: &str = r"\alpha= \frac{l}{r}";

fn latex(bytes: &[u8]) -> String {
    from_mtef_bytes(bytes)
        .unwrap_or_else(|e| panic!("{e}"))
        .to_latex()
        .unwrap()
}

fn strict_error(bytes: &[u8]) -> String {
    match from_mtef_bytes(bytes) {
        Ok(_) => panic!("expected an error"),
        Err(error) => message(error),
    }
}

// ── Layouts ────────────────────────────────────────────────────────────

#[test]
fn equation_native_in_the_mini_stream_and_in_sectors() {
    for version4 in [false, true] {
        for data in [equation_native(), large_equation_native()] {
            let built = build(vec![Node::Stream("Equation Native", data)], version4);
            assert_eq!(latex(&built.bytes), FRACTION);
        }
    }
}

#[test]
fn names_compare_ignoring_case() {
    let built = build(
        vec![Node::Stream("EQUATION NATIVE", equation_native())],
        false,
    );
    assert_eq!(latex(&built.bytes), FRACTION);
}

#[test]
fn a_document_with_one_nested_equation_reads_it() {
    let built = build(
        vec![
            Node::Stream("WordDocument", vec![7; 600]),
            Node::Storage(
                "ObjectPool",
                vec![Node::Storage(
                    "_1234",
                    vec![Node::Stream("Equation Native", equation_native())],
                )],
            ),
        ],
        false,
    );
    let result = from_mtef_bytes(&built.bytes).unwrap();
    assert_eq!(result.to_latex().unwrap(), FRACTION);
    assert_eq!(
        result.mtef_info().unwrap().ole_stream.as_deref(),
        Some("ObjectPool/_1234/Equation Native")
    );
}

#[test]
fn several_equations_are_listed_and_not_guessed_between() {
    let built = build(
        vec![Node::Storage(
            "ObjectPool",
            vec![
                Node::Storage(
                    "_1",
                    vec![Node::Stream("Equation Native", equation_native())],
                ),
                Node::Storage(
                    "_2",
                    vec![Node::Stream("Equation Native", large_equation_native())],
                ),
            ],
        )],
        false,
    );
    let error = strict_error(&built.bytes);
    assert!(error.contains("holds 2 equations"), "{error}");
    assert!(error.contains("ole_equations"), "{error}");
    // Lenient mode reads the first and says so.
    let result = from_mtef_bytes_with(&built.bytes, &lenient()).unwrap();
    assert_eq!(result.to_latex().unwrap(), FRACTION);
    assert_eq!(
        result.mtef_info().unwrap().ole_stream.as_deref(),
        Some("ObjectPool/_1/Equation Native")
    );
    assert!(
        result
            .diagnostics()
            .iter()
            .any(|d| d.kind == DiagnosticKind::Warning && d.message.contains("only the first")),
        "{:?}",
        result.diagnostics()
    );
    let found = MtefReader::ole_equations(&built.bytes).unwrap();
    let paths: Vec<_> = found.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "ObjectPool/_1/Equation Native",
            "ObjectPool/_2/Equation Native"
        ]
    );
    for equation in &found {
        assert_eq!(latex(&equation.data), FRACTION);
    }
}

#[test]
fn the_root_equation_wins_over_nested_ones() {
    let built = build(
        vec![
            Node::Stream("Equation Native", equation_native()),
            Node::Storage(
                "Embedded",
                vec![Node::Stream("Equation Native", fixture("mtef/v3-pile.bin"))],
            ),
        ],
        false,
    );
    assert_eq!(latex(&built.bytes), FRACTION);
}

#[test]
fn a_container_without_an_equation_is_named() {
    let built = build(
        vec![
            Node::Stream(
                "\u{1}CompObj",
                comp_obj("Microsoft Graph Chart", "MSGraph.Chart.8"),
            ),
            Node::Stream("CONTENTS", vec![1; 100]),
        ],
        false,
    );
    let error = strict_error(&built.bytes);
    assert!(
        error.contains("OLE compound file (CFB) container holds no equation"),
        "{error}"
    );
    assert!(error.contains("CONTENTS"), "{error}");
    let result = from_mtef_bytes_with(&built.bytes, &lenient()).unwrap();
    assert_eq!(result.to_latex().unwrap(), "");
    assert!(
        result.diagnostics()[0]
            .message
            .contains("holds no equation"),
        "{:?}",
        result.diagnostics()
    );
    assert!(MtefReader::ole_equations(&built.bytes).unwrap().is_empty());
}

#[test]
fn ole1_equation_objects_need_their_class_and_mtef_data() {
    let mtef = fixture("mtef/v3-pile.bin");
    let object = |user_type: &'static str, prog_id: &'static str, data: &[u8]| {
        build(
            vec![
                Node::Stream("\u{1}CompObj", comp_obj(user_type, prog_id)),
                Node::Stream("\u{1}Ole10Native", ole10(data)),
            ],
            false,
        )
    };
    let golden = latex(&mtef);
    for (user_type, prog_id) in [
        ("Microsoft Equation 3.0", "Equation.3"),
        ("Equation", "Equation"),
        ("MathType Equation", ""),
    ] {
        let built = object(user_type, prog_id, &mtef);
        assert_eq!(latex(&built.bytes), golden, "{user_type}");
    }
    // A picture object, and an equation object of another editor.
    for built in [
        object("Paintbrush Picture", "PBrush", &mtef),
        object("Expressionist Equation", "Equation", b"]|\x00\x01\x02"),
    ] {
        let error = strict_error(&built.bytes);
        assert!(error.contains("holds no equation"), "{error}");
    }
    // No CompObj: the class is unknown.
    let built = build(vec![Node::Stream("\u{1}Ole10Native", ole10(&mtef))], false);
    assert!(strict_error(&built.bytes).contains("holds no equation"));
}

#[test]
fn an_ole1_length_past_its_stream_is_a_cut_equation() {
    let mtef = fixture("mtef/v3-pile.bin");
    let object = |declared: u32, data: &[u8]| {
        let mut native = declared.to_le_bytes().to_vec();
        native.extend_from_slice(data);
        build(
            vec![
                Node::Stream("\u{1}CompObj", comp_obj("Equation", "Equation.3")),
                Node::Stream("\u{1}Ole10Native", native),
            ],
            false,
        )
    };
    // Longer than the stream, or the largest length, or none: an error in
    // Strict mode, a warning in Lenient mode.
    for declared in [mtef.len() as u32 + 50, u32::MAX] {
        let built = object(declared, &mtef);
        let error = strict_error(&built.bytes);
        assert!(error.contains("but holds"), "{error}");
        let result = from_mtef_bytes_with(&built.bytes, &lenient()).unwrap();
        assert_eq!(result.to_latex().unwrap(), latex(&mtef));
        assert!(
            result
                .diagnostics()
                .iter()
                .any(|d| d.message.contains("but holds"))
        );
    }
    let built = object(0, &mtef);
    assert!(strict_error(&built.bytes).contains("declares no equation data"));
    let mut native = ole10(&mtef);
    native.truncate(mtef.len() - 10);
    let built = build(
        vec![
            Node::Stream("\u{1}CompObj", comp_obj("Equation", "Equation.3")),
            Node::Stream("\u{1}Ole10Native", native),
        ],
        false,
    );
    let error = strict_error(&built.bytes);
    assert!(error.contains("Ole10Native"), "{error}");
}

#[test]
fn decode_errors_name_the_stream() {
    let mut data = equation_native();
    data[28] = 9; // MTEF version 9
    let built = build(vec![Node::Stream("Equation Native", data)], false);
    let error = strict_error(&built.bytes);
    assert!(
        error.contains("in the Equation Native stream of the OLE compound file"),
        "{error}"
    );
}

#[test]
fn bare_and_equation_native_inputs_are_unchanged() {
    let data = equation_native();
    assert_eq!(latex(&data), FRACTION);
    assert!(
        from_mtef_bytes(&data)
            .unwrap()
            .mtef_info()
            .unwrap()
            .ole_stream
            .is_none()
    );
    assert!(MtefReader::ole_equations(&data).is_err());
}

// ── Damaged and hostile containers ─────────────────────────────────────

fn assert_damaged(bytes: &[u8], expected: &str) {
    let error = strict_error(bytes);
    assert!(error.contains(expected), "expected {expected:?} in {error}");
    let result = from_mtef_bytes_with(bytes, &lenient()).unwrap();
    assert!(!result.diagnostics().is_empty());
    assert!(MtefReader::ole_equations(bytes).is_err());
}

fn simple() -> Built {
    build(
        vec![Node::Stream("Equation Native", large_equation_native())],
        false,
    )
}

#[test]
fn a_short_or_unsigned_header_is_a_damaged_container() {
    let built = simple();
    assert_damaged(
        &built.bytes[..300],
        "damaged OLE compound file (CFB) container",
    );
    let mut bytes = built.bytes.clone();
    bytes[7] = 0;
    assert_damaged(&bytes, "signature");
    let mut bytes = built.bytes.clone();
    bytes[30] = 10;
    assert_damaged(&bytes, "sector shift");
    let mut bytes = built.bytes;
    bytes[32] = 7;
    assert_damaged(&bytes, "mini sector shift");
}

#[test]
fn out_of_range_sectors_are_refused() {
    // The FAT sector, the directory and a stream's chain.
    let mut built = simple();
    built.set_u32(76, 900);
    assert_damaged(&built.bytes, "past the end of the input");
    let mut built = simple();
    built.set_u32(48, 900);
    assert_damaged(&built.bytes, "past the end of the input");
    let mut built = simple();
    let start = built.entry(1) + 116;
    built.set_u32(start, 900);
    assert_damaged(&built.bytes, "Equation Native stream ends after 0 of");
}

#[test]
fn looping_chains_end() {
    // The directory chain loops on itself.
    let mut built = simple();
    // Sector 1 is the only directory sector.
    built.set_fat(1, 1);
    assert_damaged(&built.bytes, "directory chain loops");

    // A large stream's chain loops: it is followed only for the sectors its
    // size needs, so it ends, reading the looped sectors again.
    let mut built = simple();
    let start = u32::from_le_bytes(built.bytes[built.entry(1) + 116..][..4].try_into().unwrap());
    built.set_fat(start + 1, start);
    let started = Instant::now();
    let _ = from_mtef_bytes(&built.bytes);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_difat_chain_that_loops_is_refused() {
    // Enough sectors that more than 109 FAT sectors could be needed.
    let mut built = simple();
    let sector_len = built.sector_len;
    built
        .bytes
        .resize(built.bytes.len() + 128 * 110 * sector_len, 0);
    built.set_u32(44, 200);
    for i in 1..109 {
        built.set_u32(76 + 4 * i, 0);
    }
    // The DIFAT chain starts at the last sector, which names itself next.
    let last = (built.bytes.len() / sector_len - 2) as u32;
    built.set_u32(68, last);
    let sector = (last as usize + 1) * sector_len;
    for i in 0..sector_len / 4 - 1 {
        built.set_u32(sector + 4 * i, FREE);
    }
    built.set_u32(sector + sector_len - 4, last);
    let unlimited = Config::default().with_max_input_bytes(None);
    let error = message(MtefReader::ole_equations_with(&built.bytes, &unlimited).unwrap_err());
    assert!(error.contains("DIFAT chain loops"), "{error}");
    // The default limit refuses the input before reading it.
    assert!(matches!(
        MtefReader::ole_equations(&built.bytes),
        Err(Error::InputTooLarge { .. })
    ));
}

#[test]
fn declared_sizes_past_the_input_are_refused() {
    let mut built = build(
        vec![Node::Stream("Equation Native", large_equation_native())],
        true,
    );
    let size = built.entry(1) + 120;
    built.bytes[size..size + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_damaged(&built.bytes, "more than the input holds");
    // Version 3 ignores the high half of the size.
    let mut built = simple();
    let high = built.entry(1) + 124;
    built.set_u32(high, 0xFFFF_FFFF);
    assert_eq!(latex(&built.bytes), FRACTION);
}

#[test]
fn a_truncated_container_reports_the_cut_stream() {
    let built = simple();
    let cut = built.bytes.len() - 2 * built.sector_len;
    let error = strict_error(&built.bytes[..cut]);
    assert!(error.contains("Equation Native"), "{error}");
    // A mini stream cut short.
    let built = build(
        vec![Node::Stream("Equation Native", equation_native())],
        false,
    );
    let cut = built.bytes.len() - built.sector_len + 10;
    assert_damaged(&built.bytes[..cut], "Equation Native stream ends after");
}

#[test]
fn a_directory_tree_that_loops_ends() {
    let mut built = build(
        vec![Node::Storage(
            "A",
            vec![Node::Stream("Equation Native", equation_native())],
        )],
        false,
    );
    // The stream's right sibling is the storage holding it, whose child is
    // the root: every link leads back.
    let stream_right = built.entry(2) + 72;
    built.set_u32(stream_right, 1);
    let storage_left = built.entry(1) + 68;
    built.set_u32(storage_left, 0);
    assert_eq!(latex(&built.bytes), FRACTION);
}

#[test]
fn deep_storages_are_searched_to_a_bound() {
    fn nest(depth: usize, leaf: Node) -> Node {
        (0..depth).fold(leaf, |inner, _| Node::Storage("S", vec![inner]))
    }
    let shallow = build(
        vec![nest(20, Node::Stream("Equation Native", equation_native()))],
        false,
    );
    assert_eq!(latex(&shallow.bytes), FRACTION);
    let deep = build(
        vec![nest(
            200,
            Node::Stream("Equation Native", equation_native()),
        )],
        false,
    );
    assert!(strict_error(&deep.bytes).contains("holds no equation"));
}

#[test]
fn shared_sectors_cannot_multiply_the_output() {
    // 60 entries that all name the same large stream.
    let mut nodes = Vec::new();
    for _ in 0..60 {
        nodes.push(Node::Storage(
            "_n",
            vec![Node::Stream("Equation Native", equation_native())],
        ));
    }
    let mut built = build(
        vec![
            Node::Stream("Equation Native", large_equation_native()),
            Node::Storage("ObjectPool", nodes),
        ],
        false,
    );
    let (start, size) = {
        let at = built.entry(1);
        (
            u32::from_le_bytes(built.bytes[at + 116..at + 120].try_into().unwrap()),
            u64::from_le_bytes(built.bytes[at + 120..at + 128].try_into().unwrap()),
        )
    };
    for index in 2..123 {
        let at = built.entry(index);
        if built.bytes[at + 66] == 2 {
            built.set_u32(at + 116, start);
            built.bytes[at + 120..at + 128].copy_from_slice(&size.to_le_bytes());
        }
    }
    let error = message(MtefReader::ole_equations(&built.bytes).unwrap_err());
    assert!(error.contains("more data than the input"), "{error}");
    // The single read still takes the root's equation.
    assert_eq!(latex(&built.bytes), FRACTION);
}

#[test]
fn the_input_limit_counts_the_container() {
    let built = simple();
    let config = Config::default().with_max_input_bytes(Some(built.bytes.len() - 1));
    assert!(matches!(
        from_mtef_bytes_with(&built.bytes, &config),
        Err(Error::InputTooLarge { .. })
    ));
}

// ── Boundaries ─────────────────────────────────────────────────────────

/// `\alpha= \frac{l}{r}` padded with zeros to `len` stream bytes.
fn padded_equation_native(len: usize) -> Vec<u8> {
    let mut data = equation_native();
    data[8..12].copy_from_slice(&(len as u32 - 28).to_le_bytes());
    data.resize(len, 0);
    data
}

#[test]
fn streams_whose_size_is_a_whole_number_of_sectors() {
    // 320 = 5 mini sectors, 4096 = the cutoff (a regular stream of 8
    // sectors), 8192 = 16 sectors.
    for len in [320, 4096, 8192] {
        let data = padded_equation_native(len);
        let built = build(vec![Node::Stream("Equation Native", data.clone())], false);
        assert_eq!(latex(&built.bytes), FRACTION, "{len}");
        let found = MtefReader::ole_equations(&built.bytes).unwrap();
        assert_eq!(found[0].data, data, "{len}");
    }
    // The stream itself, byte for byte, when it is not padded.
    let built = simple();
    assert_eq!(
        MtefReader::ole_equations(&built.bytes).unwrap()[0].data,
        large_equation_native()
    );
}

#[test]
fn a_4096_byte_stream_is_not_in_the_mini_stream() {
    // The test writer puts a 4096-byte stream in regular sectors; reading it
    // from the mini stream instead finds other bytes.
    let data = padded_equation_native(4096);
    let built = build(
        vec![
            Node::Stream("Small", vec![0xAB; 600]),
            Node::Stream("Equation Native", data.clone()),
        ],
        false,
    );
    assert_eq!(
        MtefReader::ole_equations(&built.bytes).unwrap()[0].data,
        data
    );
}

#[test]
fn a_name_of_the_same_length_is_another_name() {
    for name in ["Equation Nativf", "Fquation Native", "Equation_Native"] {
        let built = build(vec![Node::Stream(name, equation_native())], false);
        assert!(
            strict_error(&built.bytes).contains("holds no equation"),
            "{name}"
        );
    }
}

#[test]
fn storages_are_searched_32_levels_deep() {
    fn nest(depth: usize, leaf: Node) -> Node {
        (0..depth).fold(leaf, |inner, _| Node::Storage("S", vec![inner]))
    }
    let at = |depth| {
        build(
            vec![nest(
                depth,
                Node::Stream("Equation Native", equation_native()),
            )],
            false,
        )
    };
    assert_eq!(latex(&at(32).bytes), FRACTION);
    assert!(strict_error(&at(33).bytes).contains("holds no equation"));
}

#[test]
fn the_root_entry_must_be_a_root() {
    let mut built = simple();
    let kind = built.entry(0) + 66;
    built.bytes[kind] = 1;
    assert_damaged(&built.bytes, "no root entry");
}

#[test]
fn a_version_4_size_uses_its_high_half() {
    let mut built = build(
        vec![Node::Stream("Equation Native", large_equation_native())],
        true,
    );
    let high = built.entry(1) + 124;
    built.set_u32(high, 1);
    assert_damaged(&built.bytes, "more than the input holds");
}

#[test]
fn a_header_alone_is_not_short() {
    let built = simple();
    let error = strict_error(&built.bytes[..512]);
    assert!(!error.contains("header needs"), "{error}");
    assert!(error.contains("damaged"), "{error}");
}

#[test]
fn fat_sectors_listed_in_a_difat_sector_are_read() {
    let mut built = simple();
    let sector_len = built.sector_len;
    // Move the FAT sector's index from the header to a new DIFAT sector at
    // the end, in its last entry before the link.
    let difat = (built.bytes.len() / sector_len - 1) as u32;
    let mut sector = vec![0xFFu8; sector_len];
    let last = sector_len / 4 - 2;
    sector[4 * last..4 * last + 4].copy_from_slice(&0u32.to_le_bytes());
    sector[sector_len - 4..].copy_from_slice(&END.to_le_bytes());
    built.bytes.extend_from_slice(&sector);
    built.set_u32(76, FREE);
    built.set_u32(68, difat);
    built.set_u32(72, 1);
    assert_eq!(latex(&built.bytes), FRACTION);
}

#[test]
fn the_class_can_be_named_by_the_program_id_alone() {
    let mtef = fixture("mtef/v3-pile.bin");
    let golden = latex(&mtef);
    // User type, clipboard format (none, a standard one, a named one), and
    // the program identifier.
    let with_clipboard = |clipboard: &[u8]| {
        let mut out = vec![0u8; 28];
        out.extend_from_slice(&7u32.to_le_bytes());
        out.extend_from_slice(b"Object\0");
        out.extend_from_slice(clipboard);
        out.extend_from_slice(&11u32.to_le_bytes());
        out.extend_from_slice(b"Equation.3\0");
        out
    };
    let mut named = 13u32.to_le_bytes().to_vec();
    named.extend_from_slice(b"Native Data\0\0");
    for clipboard in [
        0u32.to_le_bytes().to_vec(),
        [0xFF, 0xFF, 0xFF, 0xFF, 3, 0, 0, 0].to_vec(),
        [0xFE, 0xFF, 0xFF, 0xFF, 3, 0, 0, 0].to_vec(),
        named,
    ] {
        let built = build(
            vec![
                Node::Stream("\u{1}CompObj", with_clipboard(&clipboard)),
                Node::Stream("\u{1}Ole10Native", ole10(&mtef)),
            ],
            false,
        );
        assert_eq!(latex(&built.bytes), golden, "{clipboard:?}");
    }
}

#[test]
fn reading_a_container_charges_the_work_budget() {
    use mathema::from_mtef_bytes_with_control;
    fn least_budget(bytes: &[u8]) -> usize {
        let fits = |budget| {
            from_mtef_bytes_with_control(
                bytes,
                &Config::default(),
                &RequestControl::with_max_work(budget),
            )
            .is_ok()
        };
        let (mut low, mut high) = (0, 1 << 20);
        assert!(fits(high));
        while low + 1 < high {
            let mid = (low + high) / 2;
            if fits(mid) { high = mid } else { low = mid }
        }
        high
    }
    // A 1 MiB stream: 256 sectors of 4096 bytes, one work unit for every 8.
    let data = padded_equation_native(1 << 20);
    let built = build(vec![Node::Stream("Equation Native", data.clone())], true);
    let alone = least_budget(&data);
    let contained = least_budget(&built.bytes);
    assert!(contained > alone + 16, "{alone} {contained}");
    assert!(contained < alone + 80, "{alone} {contained}");
}

#[test]
fn left_siblings_are_searched() {
    let mut built = build(
        vec![
            Node::Stream("A", vec![1; 70]),
            Node::Stream("Equation Native", equation_native()),
        ],
        false,
    );
    // Reach the equation only through `A`'s left link.
    let a = built.entry(1);
    built.set_u32(a + 72, FREE);
    built.set_u32(a + 68, 2);
    assert_eq!(latex(&built.bytes), FRACTION);
}

// ── OLE 1 buffers ──────────────────────────────────────────────────────

fn ole1_object(buffer: &[u8]) -> Built {
    build(
        vec![
            Node::Stream("\u{1}CompObj", comp_obj("Equation", "Equation")),
            Node::Stream("\u{1}Ole10Native", ole10(buffer)),
        ],
        false,
    )
}

/// A buffer of a multiple of 4 bytes holding `mtef` and then `tail`.
fn buffer(mtef: &[u8], tail: &[u8]) -> Vec<u8> {
    let mut out = mtef.to_vec();
    out.extend_from_slice(tail);
    out.resize(out.len().div_ceil(4) * 4, 0);
    out
}

#[test]
fn ole1_leftovers_are_accepted_only_when_they_cannot_be_content() {
    let mtef = fixture("mtef/v3-pile.bin");
    let golden = latex(&mtef);
    // Leftovers as real buffers hold them: a string and zeros.
    let built = ole1_object(&buffer(&mtef, b"Equation Editor\0\xff\0\0\0\0\0\0\0"));
    assert_eq!(latex(&built.bytes), golden);
    // A second, complete equation after the first (`2` in MTEF 3).
    let two = [
        3, 1, 1, 3, 0, 0x0A, 0x01, 0x02, 0x88, 0x32, 0x00, 0x00, 0x00,
    ];
    let built = ole1_object(&buffer(&mtef, &two));
    let error = strict_error(&built.bytes);
    assert!(error.contains("decode as equation content"), "{error}");
    // More than a buffer leaves.
    let built = ole1_object(&buffer(&mtef, &[0x55; 100]));
    assert!(strict_error(&built.bytes).contains("more than an OLE 1 buffer leaves"));
    // Nothing drawn before the leftovers.
    let built = ole1_object(&buffer(&[3, 1, 1, 3, 0, 0], b"Equation Editor\0"));
    assert!(strict_error(&built.bytes).contains("draws nothing"));
}

#[test]
fn ole1_leftovers_have_bounds() {
    // An equation of a multiple of 4 bytes.
    let mtef = fixture("mtef/v3-bars.bin");
    assert_eq!(mtef.len() % 4, 0);
    let golden = latex(&mtef);
    let with = |tail: &[u8]| {
        let mut out = mtef.clone();
        out.extend_from_slice(tail);
        ole1_object(&out)
    };
    // Up to 72 bytes of leftovers, not more.
    let mut tail = b"Equation Editor".to_vec();
    tail.resize(72, 0);
    assert_eq!(latex(&with(&tail).bytes), golden);
    tail.resize(76, 0);
    assert!(strict_error(&with(&tail).bytes).contains("more than an OLE 1 buffer leaves"));
    // Records that close lists right up to the end are what an early END
    // inside a nested structure leaves (a FULL size, an empty LINE and two
    // ENDs); followed by a run of zeros they are leftovers.
    let closing = [0, 0, 0, 0, 0x0A, 0x01, 0x00, 0x00];
    let error = strict_error(&with(&closing).bytes);
    assert!(error.contains("close lists"), "{error}");
    let mut padded = closing.to_vec();
    padded.extend([0; 4]);
    assert_eq!(latex(&with(&padded).bytes), golden);
}

#[test]
fn the_class_must_be_an_equation_class() {
    let mtef = fixture("mtef/v3-pile.bin");
    for (user_type, prog_id) in [
        ("Microsoft Equation 2.0", ""),
        ("Microsoft Equation Editor 2.0", ""),
        ("MathType 4.0 Equation", ""),
        ("Claris Equation", "Equation.CWEE1"),
        ("Equation.3", ""),
    ] {
        let built = build(
            vec![
                Node::Stream("\u{1}CompObj", comp_obj(user_type, prog_id)),
                Node::Stream("\u{1}Ole10Native", ole10(&mtef)),
            ],
            false,
        );
        assert_eq!(latex(&built.bytes), latex(&mtef), "{user_type}");
    }
    for (user_type, prog_id) in [
        ("Equation Plotter", "Plotter.Equation"),
        ("Chart with Equations", "Equations.Chart"),
        ("Not MathType", "NotEquation.3"),
    ] {
        let built = build(
            vec![
                Node::Stream("\u{1}CompObj", comp_obj(user_type, prog_id)),
                Node::Stream("\u{1}Ole10Native", ole10(&mtef)),
            ],
            false,
        );
        assert!(
            strict_error(&built.bytes).contains("holds no equation"),
            "{user_type}"
        );
    }
}

#[test]
fn listing_honours_the_request_control() {
    let built = simple();
    let control = RequestControl::new();
    control.cancel();
    assert!(matches!(
        MtefReader::ole_equations_with_control(&built.bytes, &Config::default(), &control),
        Err(Error::RequestCancelled)
    ));
    let control = RequestControl::new();
    assert_eq!(
        MtefReader::ole_equations_with_control(&built.bytes, &Config::default(), &control)
            .unwrap()
            .len(),
        1
    );
    let small = Config::default().with_max_input_bytes(Some(100));
    assert!(matches!(
        MtefReader::ole_equations_with(&built.bytes, &small),
        Err(Error::InputTooLarge { .. })
    ));
}

#[test]
fn every_listed_equation_reads_as_the_container_would() {
    let bytes = fixture("mtef-ole/synthetic-ole1-equation.bin");
    let equation = &MtefReader::ole_equations(&bytes).unwrap()[0];
    let parsed = MtefReader::parse_ole_equation(equation, &Config::default()).unwrap();
    assert!(!parsed.expr.nodes.is_empty());
    assert_eq!(
        equation
            .read(&Config::default())
            .unwrap()
            .to_latex()
            .unwrap(),
        latex(&bytes)
    );
}

/// Where the leftovers a read accepted start, if it accepted any.
fn leftovers_at(result: &mathema::ConvertResult) -> Option<usize> {
    result.diagnostics().iter().find_map(|d| {
        d.message.contains("OLE 1 buffer leftovers").then(|| {
            let at = d.message.rsplit("at byte ").next().unwrap();
            at.trim_end_matches(')').parse().unwrap()
        })
    })
}

#[test]
fn a_damaged_ole1_equation_never_loses_content_silently() {
    // Zero each byte of a stored OLE 1 equation in turn: an END too early
    // leaves the rest of the equation after it, which Strict mode must not
    // take for leftovers.
    let bytes = fixture("mtef-ole/synthetic-ole1-equation.bin");
    let data = MtefReader::ole_equations(&bytes).unwrap()[0].data.clone();
    let original = leftovers_at(&from_mtef_bytes(&ole1_object(&data).bytes).unwrap()).unwrap();
    for at in 5..original {
        let mut damaged = data.clone();
        damaged[at] = 0;
        if let Ok(result) = from_mtef_bytes(&ole1_object(&damaged).bytes)
            && let Some(cut) = leftovers_at(&result)
        {
            // A record that draws anything is longer than 2 bytes; a damaged
            // tag can merge the closing ENDs.
            assert!(
                cut + 2 >= original,
                "byte {at}: leftovers from {cut}, not {original}"
            );
        }
    }
}
