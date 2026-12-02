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
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let size = self.writable(buf.len()).map_err(io::Error::other)?;
        self.bytes.extend_from_slice(&buf[..size]);
        Ok(size)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn to_err(error: io::Error) -> Error {
    error.downcast::<Error>().unwrap_or_else(Error::Io)
}
