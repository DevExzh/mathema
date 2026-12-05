//! Byte sink for quick-xml events in the heap writer and standard profile.

use std::io::{self, Write};

use crate::writer::buffer::{EmissionControl, POLL_BYTES};
use crate::{Error, OutputLimits, Result};

pub(super) struct XmlBytes {
    pub bytes: Vec<u8>,
    max_bytes: usize,
    poll_at: usize,
    control: EmissionControl,
}

impl XmlBytes {
    pub(super) fn new(capacity: usize, limits: &OutputLimits) -> Result<Self> {
        let max_bytes = limits.max_bytes.unwrap_or(usize::MAX);
        let control = EmissionControl::new(limits.clone());
        control.poll()?;
        Ok(Self {
            bytes: Vec::with_capacity(capacity.min(max_bytes)),
            max_bytes,
            poll_at: control.initial_boundary(),
            control,
        })
    }

    pub(super) fn finish(self) -> Result<Vec<u8>> {
        self.control.poll()?;
        Ok(self.bytes)
    }

    pub(super) fn insert(&mut self, mut at: usize, mut value: &[u8]) -> Result<()> {
        while !value.is_empty() {
            let size = self.writable(value.len())?;
            self.bytes.splice(at..at, value[..size].iter().copied());
            value = &value[size..];
            at += size;
        }
        Ok(())
    }

    /// Replace `range` of what was written, as written again.
    pub(super) fn replace_bytes(
        &mut self,
        range: std::ops::Range<usize>,
        value: &[u8],
    ) -> Result<()> {
        let removed = range.len();
        let at = range.start;
        let grow = value.len().saturating_sub(removed);
        // A replacement that crosses no limit or poll boundary moves the
        // tail once.
        if grow == 0 || self.writable(grow)? == grow {
            let len = self.bytes.len();
            let end = at + value.len();
            if grow > 0 {
                self.bytes.resize(len + grow, 0);
            }
            self.bytes.copy_within(range.end..len, end);
            self.bytes[at..end].copy_from_slice(value);
            let shrink = removed - (value.len() - grow);
            self.bytes.truncate(len + grow - shrink);
            if self.poll_at != usize::MAX {
                self.poll_at -= shrink;
            }
            return Ok(());
        }
        self.bytes.drain(range);
        // Rewriting written bytes still costs work.
        if self.poll_at != usize::MAX {
            self.poll_at -= removed;
        }
        self.insert(at, value)
    }

    fn writable(&mut self, additional: usize) -> Result<usize> {
        let len = self.bytes.len();
        if additional > self.max_bytes - len {
            return Err(Error::OutputLimit {
                limit: self.max_bytes,
            });
        }
        if len == self.poll_at {
            self.control.poll()?;
            self.poll_at = len.saturating_add(POLL_BYTES);
        }
        let size = additional.min(self.poll_at - len);
        let capacity = self.bytes.capacity();
        if len + size > capacity && capacity.saturating_mul(2).max(8) > self.max_bytes {
            self.bytes.reserve_exact(self.max_bytes - len);
        }
        Ok(size)
    }
}

impl Write for XmlBytes {
    #[inline]
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let size = self.writable(buf.len()).map_err(io::Error::other)?;
        self.bytes.extend_from_slice(&buf[..size]);
        Ok(size)
    }

    /// quick-xml writes every piece with `write_all`: one limit check per
    /// piece, without the default loop's call per chunk, which the compiler
    /// does not always inline.
    #[inline]
    fn write_all(&mut self, mut buf: &[u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let size = self.writable(buf.len()).map_err(io::Error::other)?;
            if size == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            self.bytes.extend_from_slice(&buf[..size]);
            buf = &buf[size..];
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn to_err(error: io::Error) -> Error {
    error.downcast::<Error>().unwrap_or_else(Error::Io)
}
