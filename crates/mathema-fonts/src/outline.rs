//! Preserve the original y-up Type 2 callback stream, including repeated commands.
use crate::{Result, offset, short};
use read_fonts::{ps::charstring::CommandSink, types::Fixed};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Pool {
    contours: Interned,
    paths: Interned,
}

#[derive(Default)]
struct Interned {
    ids: BTreeMap<Vec<u8>, u32>,
    offsets: Vec<u32>,
    bytes: Vec<u8>,
}

impl Interned {
    fn intern(&mut self, value: Vec<u8>) -> Result<u32> {
        if let Some(&id) = self.ids.get(&value) {
            return Ok(id);
        }
        let id = offset(self.offsets.len())?;
        let new_len = self
            .bytes
            .len()
            .checked_add(value.len())
            .ok_or("CFF pool length overflow")?;
        offset(new_len)?;
        self.offsets.push(offset(self.bytes.len())?);
        self.bytes.extend_from_slice(&value);
        self.ids.insert(value, id);
        Ok(id)
    }

    fn entry(&self, id: u32) -> Result<&[u8]> {
        let index = id as usize;
        let start = *self.offsets.get(index).ok_or("CFF pool ID out of range")? as usize;
        let end = self
            .offsets
            .get(index + 1)
            .map_or(self.bytes.len(), |&n| n as usize);
        self.bytes
            .get(start..end)
            .ok_or_else(|| "invalid CFF pool offsets".into())
    }
    fn finish(mut self) -> Result<[Vec<u8>; 2]> {
        self.offsets.push(offset(self.bytes.len())?);
        Ok([
            self.offsets
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
            self.bytes,
        ])
    }
}

fn unsigned(out: &mut Vec<u8>, mut n: u32) {
    while n >= 128 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn signed(out: &mut Vec<u8>, n: i32) {
    unsigned(out, ((n as u32) << 1) ^ (n >> 31) as u32);
}

fn read_var(bytes: &mut &[u8]) -> Result<u32> {
    let mut n = 0;
    for shift in (0..32).step_by(7) {
        let (&b, rest) = bytes.split_first().ok_or("truncated CFF pool varint")?;
        *bytes = rest;
        if shift == 28 && b > 15 {
            return Err("CFF pool varint exceeds u32".into());
        }
        n |= u32::from(b & 127) << shift;
        if b < 128 {
            return Ok(n);
        }
    }
    Err("unterminated CFF pool varint".into())
}

fn read_coord(bytes: &mut &[u8], previous: i16) -> Result<i16> {
    let n = read_var(bytes)?;
    let delta = ((n >> 1) as i32) ^ -((n & 1) as i32);
    i32::from(previous)
        .checked_add(delta)
        .and_then(|p| i16::try_from(p).ok())
        .ok_or_else(|| "decoded CFF coordinate exceeds i16".into())
}

fn include(bounds: &mut Option<[i16; 4]>, [x, y]: [i16; 2]) {
    let b = bounds.get_or_insert([x, y, x, y]);
    *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
}

struct Contour {
    anchor: [i16; 2],
    last: [i16; 2],
    body: Vec<u8>,
}

#[derive(Default)]
pub struct Outline {
    active: Option<Contour>,
    contours: Vec<Contour>,
    bounds: Option<[i16; 4]>,
    error: Option<&'static str>,
}

impl Outline {
    fn point(&mut self, x: Fixed, y: Fixed) -> [i16; 2] {
        let point = [x, y].map(|v| {
            let raw = v.to_bits();
            if raw & 0xffff != 0 {
                self.error = Some("nonintegral control point");
            }
            // A 16.16 coordinate's integer part always fits an i16.
            (raw >> 16) as i16
        });
        include(&mut self.bounds, point);
        point
    }

    fn draw(&mut self, op: u8, points: &[[i16; 2]]) {
        let Some(c) = self.active.as_mut() else {
            self.error = Some("drawing command outside contour");
            return;
        };
        c.body.push(op);
        for &[x, y] in points {
            signed(&mut c.body, i32::from(x) - i32::from(c.last[0]));
            signed(&mut c.body, i32::from(y) - i32::from(c.last[1]));
            c.last = [x, y];
        }
    }
}

impl CommandSink for Outline {
    fn move_to(&mut self, x: Fixed, y: Fixed) {
        if self.active.is_some() {
            self.error = Some("unclosed contour before move");
        }
        let anchor = self.point(x, y);
        self.active = Some(Contour {
            anchor,
            last: anchor,
            body: Vec::new(),
        });
    }
    fn line_to(&mut self, x: Fixed, y: Fixed) {
        let end = self.point(x, y);
        self.draw(b'L', &[end]);
    }
    fn curve_to(&mut self, a: Fixed, b: Fixed, c: Fixed, d: Fixed, x: Fixed, y: Fixed) {
        let points = [self.point(a, b), self.point(c, d), self.point(x, y)];
        self.draw(b'C', &points);
    }
    fn close(&mut self) {
        if let Some(c) = self.active.take() {
            self.contours.push(c);
        } else {
            self.error = Some("close outside contour");
        }
    }
}

impl Pool {
    // Validate the packed representation while the input GID and its span are
    // still available for diagnostics. Shared bodies can have different anchors.
    fn check_path(&self, id: u32, bounds: [i16; 4]) -> Result<()> {
        let mut refs = self.paths.entry(id)?;
        let mut decoded = None;
        while !refs.is_empty() {
            let mut body = self.contours.entry(read_var(&mut refs)?)?;
            let mut point = [read_coord(&mut refs, 0)?, read_coord(&mut refs, 0)?];
            include(&mut decoded, point);
            while let Some((&op, rest)) = body.split_first() {
                body = rest;
                let count = match op {
                    b'L' => 1,
                    b'C' => 3,
                    _ => return Err("invalid CFF pool command".into()),
                };
                for _ in 0..count {
                    point = [
                        read_coord(&mut body, point[0])?,
                        read_coord(&mut body, point[1])?,
                    ];
                    include(&mut decoded, point);
                }
            }
        }
        if decoded != Some(bounds) {
            return Err("packed CFF control bounds differ".into());
        }
        Ok(())
    }
    pub fn insert(&mut self, outline: Outline) -> Result<([i16; 4], u16)> {
        if let Some(error) = outline.error {
            return Err(error.into());
        }
        if outline.active.is_some() {
            return Err("unclosed contour at end of glyph".into());
        }
        let Some(bounds) = outline.bounds else {
            return Ok(([0; 4], 0));
        };
        let mut refs = Vec::new();
        for c in outline.contours {
            unsigned(&mut refs, self.contours.intern(c.body)?);
            for v in c.anchor {
                signed(&mut refs, i32::from(v));
            }
        }
        let id = self.paths.intern(refs)?;
        self.check_path(id, bounds)?;
        let path = short(id as usize, "CFF path ID")?
            .checked_add(1)
            .ok_or("CFF path ID exceeds u16")?;
        Ok((bounds, path))
    }
    pub fn finish(self) -> Result<[Vec<u8>; 4]> {
        let [paths, refs] = self.paths.finish()?;
        let [contours, commands] = self.contours.finish()?;
        Ok([paths, refs, contours, commands])
    }
}
