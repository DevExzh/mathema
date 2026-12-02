//! A small, bounded, read-only reader for the OLE compound file (CFB)
//! container that Office stores embedded equations in (`oleObject1.bin` in a
//! `.docx`, a whole `.doc`), as specified in [MS-CFB].
//!
//! Only what finding an equation needs is read: the header, the FAT (through
//! the header and DIFAT sectors), the directory, the mini FAT and the mini
//! stream. Every structure comes from untrusted input, so:
//!
//! - every sector index is checked against the sectors the input holds;
//! - DIFAT, directory and mini FAT chains are walked with a visited set, so a
//!   chain that loops is an error rather than a hang;
//! - a stream chain is followed for exactly the sectors its declared size
//!   needs, so it cannot loop, and a declared size larger than the container
//!   is refused before anything is allocated;
//! - the directory tree is walked with an explicit stack, a visited set and a
//!   bound on storage nesting;
//! - the bytes copied out of all streams together never exceed the input's
//!   length.
//!
//! Memory and time are therefore linear in the input's length.
//!
//! [MS-CFB]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cfb/

use crate::error::{Error, Result};

/// The CFB signature. Detection uses its first four bytes, so a damaged
/// header is still reported as a container rather than as bad MTEF.
const MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const HEADER_LEN: usize = 512;
const DIR_ENTRY_LEN: usize = 128;
const MINI_SECTOR_LEN: usize = 64;
/// Streams shorter than this live in the mini stream ([MS-CFB] 2.2).
const MINI_STREAM_CUTOFF: u64 = 4096;
const MAX_REGULAR_SECTOR: u32 = 0xFFFF_FFFA;
const NO_STREAM: u32 = 0xFFFF_FFFF;
/// Storages nested deeper than this are not searched. Real documents nest
/// equation objects two levels deep (`ObjectPool/_n/ObjectPool/_m`).
const MAX_STORAGE_DEPTH: usize = 32;
/// Sectors walked between two work-budget checkpoints.
const CHECKPOINT_SECTORS: usize = 8;

const TYPE_STORAGE: u8 = 1;
const TYPE_STREAM: u8 = 2;
const TYPE_ROOT: u8 = 5;

const EQUATION_NATIVE: &str = "Equation Native";
const OLE10_NATIVE: &str = "\u{1}Ole10Native";
const COMP_OBJ: &str = "\u{1}CompObj";

/// Whether `bytes` start like an OLE compound file.
pub(super) fn is_container(bytes: &[u8]) -> bool {
    bytes.starts_with(&MAGIC[..4])
}

/// An equation stream found in an OLE compound file.
///
/// Returned by [`MtefReader::ole_equations`](super::MtefReader::ole_equations).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OleEquation {
    /// Where the stream is in the container: storage names and the stream
    /// name joined by `/`, for example `Equation Native` or
    /// `ObjectPool/_1234567890/Equation Native`. The OLE 1 native stream is
    /// spelled `\u{1}Ole10Native`, as it is named.
    pub path: String,
    /// The equation data: the whole `Equation Native` stream (with its
    /// 28-byte header), or the MTEF data an OLE 1 native stream holds after
    /// its 4-byte length.
    pub data: Vec<u8>,
    /// Which kind of stream holds the equation.
    pub kind: OleEquationKind,
    /// For an OLE 1 object, the data length its 4-byte prefix declares.
    pub(super) declared: Option<u32>,
}

/// The stream an [`OleEquation`] comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OleEquationKind {
    /// An `Equation Native` stream: an optional 28-byte `EQNOLEFILEHDR`,
    /// then MTEF data.
    EquationNative,
    /// The `\u{1}Ole10Native` stream of an OLE 1 equation object: bare MTEF
    /// in a buffer that can hold leftovers after the equation, which only
    /// [`OleEquation::read`](crate::reader::mtef::OleEquation::read) knows
    /// to expect.
    Ole1,
}

impl OleEquation {
    /// A problem with an OLE 1 object's declared length: none (an empty
    /// equation), or more than the stream holds.
    pub(super) fn length_problem(&self) -> Option<String> {
        let declared = self.declared?;
        if declared == 0 {
            Some(format!(
                "the {} stream declares no equation data",
                self.path.escape_debug()
            ))
        } else if declared as usize > self.data.len() {
            Some(format!(
                "the {} stream declares {declared} bytes of equation data but holds {}",
                self.path.escape_debug(),
                self.data.len()
            ))
        } else {
            None
        }
    }
}

/// Every equation in an OLE compound file, in directory order.
///
/// A storage holding an `Equation Native` stream contributes that stream. A
/// storage without one contributes its `\u{1}Ole10Native` stream when its
/// `\u{1}CompObj` stream names an equation object (an OLE 1 `Equation`,
/// `Equation.2`, `Equation.3` or `Equation.DSMT*` object, as older Office
/// versions converted them) and its data starts with an MTEF version.
pub(super) fn equations(bytes: &[u8]) -> Result<Vec<OleEquation>> {
    let mut file = Container::open(bytes)?;
    let found = file.find()?;
    let mut budget = bytes.len();
    found
        .iter()
        .map(|candidate| file.read_candidate(candidate, &mut budget))
        .collect()
}

/// The one equation an OLE compound file holds: the root storage's own
/// equation when it has one (an equation object), else the only equation in
/// the file. No equation is an error naming the container; so are several,
/// unless `first_of_several`, when the first is taken and the second value
/// says so.
pub(super) fn single_equation(
    bytes: &[u8],
    first_of_several: bool,
) -> Result<(OleEquation, Option<String>)> {
    let mut file = Container::open(bytes)?;
    let found = file.find()?;
    let mut note = None;
    let chosen = match found.iter().find(|c| c.storage == 0) {
        Some(root) => root,
        None => match found.as_slice() {
            [only] => only,
            [] => return Err(file.no_equation()),
            [first, second, ..] => {
                let message = format!(
                    "the OLE compound file holds {} equations ({}, {}{})",
                    found.len(),
                    file.path(first.entry).escape_debug(),
                    file.path(second.entry).escape_debug(),
                    if found.len() > 2 { ", ..." } else { "" },
                );
                if !first_of_several {
                    return Err(error(format!(
                        "{message}; read them one at a time with MtefReader::ole_equations"
                    )));
                }
                note = Some(format!("{message}; only the first was read"));
                first
            },
        },
    };
    let mut budget = bytes.len();
    Ok((file.read_candidate(chosen, &mut budget)?, note))
}

fn error(message: impl Into<String>) -> Error {
    Error::MtefParse {
        message: message.into(),
    }
}

fn damaged(what: &str) -> Error {
    error(format!("damaged OLE compound file (CFB) container: {what}"))
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    data.get(at..at + 2)
        .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    data.get(at..at + 4)
        .map_or(NO_STREAM, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Counts walked sectors and charges the request's work budget.
struct Work(usize);

impl Work {
    fn step(&mut self) -> Result<()> {
        self.0 += 1;
        if self.0.is_multiple_of(CHECKPOINT_SECTORS) {
            crate::error::request_checkpoint(1)?;
        }
        Ok(())
    }
}

/// A set of indices below a known bound.
struct Visited(Vec<u64>);

impl Visited {
    fn new(len: usize) -> Self {
        Self(vec![0; len.div_ceil(64)])
    }
    /// Mark `i`; false when it was already marked.
    fn insert(&mut self, i: usize) -> bool {
        let (word, bit) = (i / 64, 1u64 << (i % 64));
        let fresh = self.0[word] & bit == 0;
        self.0[word] |= bit;
        fresh
    }
}

/// What makes a stream an equation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An `Equation Native` stream, read whole.
    Native,
    /// An OLE 1 native stream: a 4-byte length, then the MTEF data.
    Ole10,
}

struct Candidate {
    /// The directory entry of the stream.
    entry: usize,
    /// The directory entry of the storage holding it.
    storage: usize,
    kind: Kind,
}

/// A parsed directory entry's fields that matter here.
struct Entry {
    kind: u8,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
    size: u64,
}

struct Container<'a> {
    data: &'a [u8],
    sector_len: usize,
    /// Sectors the input holds (the last one may be partial).
    sectors: usize,
    major_version: u16,
    fat: Vec<u32>,
    /// Byte offsets of the directory entries.
    entries: Vec<usize>,
    /// For each directory entry reached from the root, its storage.
    parents: Vec<u32>,
    first_mini_fat: u32,
    mini_fat_sectors: u32,
    /// The mini FAT and the sectors of the mini stream, read on first use.
    mini: Option<(Vec<u32>, Vec<u32>)>,
}

impl<'a> Container<'a> {
    fn open(data: &'a [u8]) -> Result<Self> {
        if data.len() < HEADER_LEN {
            return Err(damaged(&format!(
                "its header needs {HEADER_LEN} bytes, but the input has {}",
                data.len()
            )));
        }
        if data[..8] != MAGIC {
            return Err(damaged("the signature is wrong"));
        }
        let major_version = u16_at(data, 26);
        let sector_shift = u16_at(data, 30);
        let sector_len = match sector_shift {
            9 => 512,
            12 => 4096,
            other => {
                return Err(damaged(&format!(
                    "sector shift {other} is neither 9 nor 12"
                )));
            },
        };
        if u16_at(data, 32) != 6 {
            return Err(damaged("the mini sector shift is not 6"));
        }
        let sectors = (data.len().saturating_sub(sector_len))
            .div_ceil(sector_len)
            .min(MAX_REGULAR_SECTOR as usize);
        let mut file = Container {
            data,
            sector_len,
            sectors,
            major_version,
            fat: Vec::new(),
            entries: Vec::new(),
            parents: Vec::new(),
            first_mini_fat: u32_at(data, 60),
            mini_fat_sectors: u32_at(data, 64),
            mini: None,
        };
        file.fat = file.read_fat()?;
        file.entries = file.read_directory(u32_at(data, 48))?;
        Ok(file)
    }

    /// The bytes of sector `id`; the last sector of the input may be short.
    fn sector(&self, id: u32) -> Result<&'a [u8]> {
        let id = id as usize;
        if id >= self.sectors {
            return Err(damaged(&format!(
                "sector {id} is past the end of the input ({} sectors)",
                self.sectors
            )));
        }
        let start = (id + 1) * self.sector_len;
        let end = (start + self.sector_len).min(self.data.len());
        Ok(&self.data[start..end])
    }

    /// The FAT, from the 109 sector indices in the header and the DIFAT
    /// chain. Only as many FAT sectors as can describe the input's sectors
    /// are read; FAT entries past the input's end are never consulted.
    fn read_fat(&self) -> Result<Vec<u32>> {
        let per_sector = self.sector_len / 4;
        let declared = u32_at(self.data, 44) as usize;
        let wanted = declared.min(self.sectors.div_ceil(per_sector));
        let mut fat_sectors: Vec<u32> = Vec::with_capacity(wanted.min(self.sectors));
        let mut work = Work(0);
        let take = |id: u32, fat_sectors: &mut Vec<u32>| -> Result<()> {
            if fat_sectors.len() < wanted && id <= MAX_REGULAR_SECTOR {
                if id as usize >= self.sectors {
                    return Err(damaged(&format!(
                        "FAT sector {id} is past the end of the input"
                    )));
                }
                fat_sectors.push(id);
            }
            Ok(())
        };
        for i in 0..109 {
            take(u32_at(self.data, 76 + 4 * i), &mut fat_sectors)?;
        }
        let mut next = u32_at(self.data, 68);
        let mut seen = Visited::new(self.sectors);
        while fat_sectors.len() < wanted && next <= MAX_REGULAR_SECTOR {
            work.step()?;
            if next as usize >= self.sectors {
                return Err(damaged(&format!(
                    "DIFAT sector {next} is past the end of the input"
                )));
            }
            if !seen.insert(next as usize) {
                return Err(damaged("the DIFAT chain loops"));
            }
            let sector = self.sector(next)?;
            for i in 0..per_sector - 1 {
                take(u32_at(sector, 4 * i), &mut fat_sectors)?;
            }
            next = u32_at(sector, 4 * (per_sector - 1));
        }
        let mut fat = Vec::with_capacity(fat_sectors.len() * per_sector);
        for id in fat_sectors {
            work.step()?;
            let sector = self.sector(id)?;
            fat.extend((0..per_sector).map(|i| u32_at(sector, 4 * i)));
        }
        Ok(fat)
    }

    /// The next sector after `id` in a FAT-chained structure.
    fn next(&self, table: &[u32], id: u32, what: &str) -> Result<u32> {
        table
            .get(id as usize)
            .copied()
            .ok_or_else(|| damaged(&format!("{what} sector {id} has no FAT entry")))
    }

    /// Walk a whole chain of regular sectors with a visited set, for the
    /// directory and the mini FAT. At most `limit` sectors are taken.
    fn chain(&self, start: u32, limit: usize, what: &str) -> Result<Vec<u32>> {
        let mut out = Vec::new();
        let mut seen = Visited::new(self.sectors);
        let mut work = Work(0);
        let mut id = start;
        while id <= MAX_REGULAR_SECTOR && out.len() < limit {
            work.step()?;
            if id as usize >= self.sectors {
                return Err(damaged(&format!(
                    "{what} sector {id} is past the end of the input"
                )));
            }
            if !seen.insert(id as usize) {
                return Err(damaged(&format!("the {what} chain loops")));
            }
            out.push(id);
            id = self.next(&self.fat, id, what)?;
        }
        Ok(out)
    }

    fn read_directory(&self, first: u32) -> Result<Vec<usize>> {
        let per_sector = self.sector_len / DIR_ENTRY_LEN;
        let mut entries = Vec::new();
        for id in self.chain(first, self.sectors, "directory")? {
            let start = (id as usize + 1) * self.sector_len;
            let sector = self.sector(id)?;
            for i in 0..per_sector {
                if (i + 1) * DIR_ENTRY_LEN <= sector.len() {
                    entries.push(start + i * DIR_ENTRY_LEN);
                }
            }
        }
        match entries.first() {
            Some(&root) if self.data[root + 66] == TYPE_ROOT => Ok(entries),
            _ => Err(damaged("the directory has no root entry")),
        }
    }

    fn entry(&self, index: usize) -> Entry {
        let at = self.entries[index];
        let d = self.data;
        let low = u64::from(u32_at(d, at + 120));
        // Version 3 files may leave garbage in the high half ([MS-CFB] 2.6.3).
        let high = if self.major_version == 3 {
            0
        } else {
            u64::from(u32_at(d, at + 124))
        };
        Entry {
            kind: d[at + 66],
            left: u32_at(d, at + 68),
            right: u32_at(d, at + 72),
            child: u32_at(d, at + 76),
            start: u32_at(d, at + 116),
            size: low | (high << 32),
        }
    }

    /// The UTF-16 code units of an entry's name.
    fn name_units(&self, index: usize) -> impl Iterator<Item = u16> + '_ {
        let at = self.entries[index];
        let len = (usize::from(u16_at(self.data, at + 64)) / 2).clamp(1, 32) - 1;
        (0..len).map(move |i| u16_at(self.data, at + 2 * i))
    }

    /// Whether an entry is named `name`, compared as [MS-CFB] compares
    /// names (ASCII letters ignoring case is all the names here need).
    fn is_named(&self, index: usize, name: &str) -> bool {
        let mut units = self.name_units(index);
        name.encode_utf16()
            .all(|want| units.next().is_some_and(|have| fold(have) == fold(want)))
            && units.next().is_none()
    }

    fn name(&self, index: usize) -> String {
        char::decode_utf16(self.name_units(index))
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }

    fn path(&self, index: usize) -> String {
        let mut names = vec![self.name(index)];
        let mut at = self.parents[index] as usize;
        while at != 0 {
            names.push(self.name(at));
            at = self.parents[at] as usize;
        }
        names.reverse();
        names.join("/")
    }

    /// Walk the directory tree from the root and collect the equation
    /// streams, recording each reached entry's storage for [`Self::path`].
    fn find(&mut self) -> Result<Vec<Candidate>> {
        let count = self.entries.len();
        let mut parents = vec![NO_STREAM; count];
        let mut seen = Visited::new(count);
        seen.insert(0);
        parents[0] = 0;
        // Per storage: its `Equation Native`, `Ole10Native` and `CompObj`.
        let mut slots: Vec<(usize, [Option<usize>; 3])> = Vec::new();
        let mut slot_of = vec![NO_STREAM; count];
        let mut stack: Vec<(u32, usize, usize)> = vec![(self.entry(0).child, 0, 1)];
        let mut work = Work(0);
        while let Some((id, storage, depth)) = stack.pop() {
            if id == NO_STREAM || id as usize >= count {
                continue;
            }
            let index = id as usize;
            if !seen.insert(index) {
                continue;
            }
            work.step()?;
            parents[index] = storage as u32;
            let entry = self.entry(index);
            stack.push((entry.left, storage, depth));
            stack.push((entry.right, storage, depth));
            match entry.kind {
                TYPE_STORAGE if depth <= MAX_STORAGE_DEPTH => {
                    stack.push((entry.child, index, depth + 1));
                },
                TYPE_STREAM => {
                    let slot = [EQUATION_NATIVE, OLE10_NATIVE, COMP_OBJ]
                        .iter()
                        .position(|name| self.is_named(index, name));
                    if let Some(slot) = slot {
                        if slot_of[storage] == NO_STREAM {
                            slot_of[storage] = slots.len() as u32;
                            slots.push((storage, [None; 3]));
                        }
                        slots[slot_of[storage] as usize].1[slot] = Some(index);
                    }
                },
                _ => {},
            }
        }
        self.parents = parents;
        let mut out = Vec::new();
        for (storage, [native, ole10, comp_obj]) in slots {
            if let Some(entry) = native {
                out.push(Candidate {
                    entry,
                    storage,
                    kind: Kind::Native,
                });
            } else if let (Some(entry), Some(comp_obj)) = (ole10, comp_obj)
                && self.names_equation(comp_obj)
                && self.holds_mtef(entry)
            {
                out.push(Candidate {
                    entry,
                    storage,
                    kind: Kind::Ole10,
                });
            }
        }
        out.sort_by_key(|c| c.entry);
        Ok(out)
    }
}

impl Container<'_> {
    fn no_equation(&self) -> Error {
        let names: Vec<String> = (1..self.entries.len())
            .filter(|&i| self.parents[i] == 0)
            .take(8)
            .map(|i| self.name(i).escape_debug().to_string())
            .collect();
        let held = if names.is_empty() {
            "nothing".to_owned()
        } else {
            names.join(", ")
        };
        error(format!(
            "the OLE compound file (CFB) container holds no equation: no Equation Native stream and no OLE 1 equation object (its root storage holds {held})"
        ))
    }

    /// Read a candidate's equation data, charging `budget`.
    fn read_candidate(&mut self, candidate: &Candidate, budget: &mut usize) -> Result<OleEquation> {
        let path = self.path(candidate.entry);
        let mut data = self.read_stream(candidate.entry, usize::MAX, budget, &path)?;
        let mut declared = None;
        let kind = match candidate.kind {
            Kind::Native => OleEquationKind::EquationNative,
            Kind::Ole10 => {
                // The length of the data that follows; a mismatch is
                // reported when the equation is read. (A candidate has at
                // least 5 bytes.)
                let length = u32_at(&data, 0);
                data.truncate(4usize.saturating_add(length as usize));
                data.drain(..data.len().min(4));
                declared = Some(length);
                OleEquationKind::Ole1
            },
        };
        Ok(OleEquation {
            path,
            data,
            kind,
            declared,
        })
    }

    /// Whether a `\u{1}CompObj` stream names an equation object in its user
    /// type or its programmatic identifier ([MS-OLEDS] 2.3.8).
    fn names_equation(&mut self, comp_obj: usize) -> bool {
        let mut budget = 512;
        let Ok(data) = self.read_stream(comp_obj, 512, &mut budget, "CompObj") else {
            return false;
        };
        // A length-prefixed ANSI string at `at`, and the offset after it.
        let string = |at: usize| -> Option<(&[u8], usize)> {
            let len = u32_at(&data, at) as usize;
            let start = at.checked_add(4)?;
            Some((data.get(start..start.checked_add(len)?)?, start + len))
        };
        // Up to the NUL the length counts.
        let text = |s: &[u8]| -> Vec<u8> {
            let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
            s[..end].to_ascii_uppercase()
        };
        let Some((user_type, at)) = string(28) else {
            return false;
        };
        if is_equation_user_type(&text(user_type)) {
            return true;
        }
        // The clipboard format: none, a standard format number, or a name.
        let at = match u32_at(&data, at) {
            0 => at + 4,
            0xFFFF_FFFF | 0xFFFF_FFFE => at + 8,
            _ => match string(at) {
                Some((_, after)) => after,
                None => return false,
            },
        };
        string(at).is_some_and(|(prog_id, _)| is_equation_prog_id(&text(prog_id)))
    }

    /// Whether an OLE 1 native stream's data starts with an MTEF version
    /// (2 to 5); other equation editors (Expressionist) store other data.
    fn holds_mtef(&mut self, ole10: usize) -> bool {
        let mut budget = 5;
        self.read_stream(ole10, 5, &mut budget, "Ole10Native")
            .is_ok_and(|head| matches!(head.get(4), Some(2..=5)))
    }

    /// The mini FAT and the mini stream's sectors.
    fn mini(&mut self) -> Result<(&[u32], &[u32])> {
        if self.mini.is_none() {
            let root = self.entry(0);
            let root_size = usize::try_from(root.size)
                .ok()
                .filter(|&size| size <= self.data.len())
                .ok_or_else(|| damaged("the mini stream is larger than the input"))?;
            let sectors = self.chain(
                root.start,
                root_size.div_ceil(self.sector_len),
                "mini stream",
            )?;
            let limit = (self.mini_fat_sectors as usize).min(self.sectors);
            let per_sector = self.sector_len / 4;
            let mut fat = Vec::new();
            for id in self.chain(self.first_mini_fat, limit, "mini FAT")? {
                let sector = self.sector(id)?;
                fat.extend((0..per_sector).map(|i| u32_at(sector, 4 * i)));
            }
            self.mini = Some((fat, sectors));
        }
        let (fat, sectors) = self.mini.as_ref().expect("filled above");
        Ok((fat, sectors))
    }

    /// Read at most `limit` bytes of a stream, charging them to `budget`
    /// (the bytes all reads together may take). A chain is
    /// followed for exactly the sectors those bytes need, so it cannot loop.
    fn read_stream(
        &mut self,
        index: usize,
        limit: usize,
        budget: &mut usize,
        path: &str,
    ) -> Result<Vec<u8>> {
        let entry = self.entry(index);
        let size = usize::try_from(entry.size)
            .ok()
            .filter(|&size| size <= self.data.len())
            .ok_or_else(|| {
                damaged(&format!(
                    "the {} stream declares {} bytes, more than the input holds",
                    path.escape_debug(),
                    entry.size
                ))
            })?;
        let wanted = size.min(limit);
        *budget = budget.checked_sub(wanted).ok_or_else(|| {
            damaged("its streams share sectors: together they hold more data than the input")
        })?;
        let mut out = Vec::with_capacity(wanted);
        let truncated = |have: usize| {
            damaged(&format!(
                "the {} stream ends after {have} of its {size} bytes",
                path.escape_debug()
            ))
        };
        let mut work = Work(0);
        let mut id = entry.start;
        if entry.size < MINI_STREAM_CUTOFF {
            let sector_len = self.sector_len;
            let data = self.data;
            let sectors_in_input = self.sectors;
            let (fat, sectors) = self.mini()?;
            while out.len() < wanted {
                work.step()?;
                let offset = (id as usize).checked_mul(MINI_SECTOR_LEN);
                let sector = offset
                    .and_then(|offset| sectors.get(offset / sector_len))
                    .filter(|&&s| (s as usize) < sectors_in_input)
                    .ok_or_else(|| truncated(out.len()))?;
                let start = (*sector as usize + 1) * sector_len + offset.unwrap_or(0) % sector_len;
                let take = MINI_SECTOR_LEN.min(wanted - out.len());
                let chunk = data
                    .get(start..start + take)
                    .ok_or_else(|| truncated(out.len()))?;
                out.extend_from_slice(chunk);
                if out.len() < wanted {
                    id = *fat.get(id as usize).ok_or_else(|| truncated(out.len()))?;
                }
            }
        } else {
            while out.len() < wanted {
                work.step()?;
                if id as usize >= self.sectors {
                    return Err(truncated(out.len()));
                }
                let sector = self.sector(id)?;
                let take = sector.len().min(wanted - out.len());
                out.extend_from_slice(&sector[..take]);
                if out.len() < wanted {
                    if sector.len() < self.sector_len {
                        return Err(truncated(out.len()));
                    }
                    id = self.next(&self.fat, id, "stream")?;
                }
            }
        }
        Ok(out)
    }
}

/// The programmatic identifiers of equation objects (upper case):
/// `Equation` (OLE 1), `Equation.2`, `Equation.3`, `Equation.DSMT4` and the
/// other `Equation.` classes of MathType and its relatives.
fn is_equation_prog_id(prog_id: &[u8]) -> bool {
    prog_id == b"EQUATION" || prog_id.starts_with(b"EQUATION.")
}

/// The user types of equation objects (upper case), as their CompObj
/// streams spell them: `Equation`, `Equation.3`, `Microsoft Equation 3.0`,
/// `Microsoft Equation Editor 2.0`, `MathType 4.0 Equation`, `MathType
/// Equation`.
fn is_equation_user_type(user_type: &[u8]) -> bool {
    is_equation_prog_id(user_type)
        || user_type.starts_with(b"MICROSOFT EQUATION")
        || user_type.starts_with(b"MATHTYPE")
}

/// Fold an ASCII letter to upper case.
fn fold(unit: u16) -> u16 {
    if (u16::from(b'a')..=u16::from(b'z')).contains(&unit) {
        unit - 32
    } else {
        unit
    }
}
