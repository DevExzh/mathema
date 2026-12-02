//! Byte sink for quick-xml events in the heap writer and standard profile.

use std::io::{self, Write};

use crate::{Error, OutputLimits, Result};

pub(super) struct XmlBytes {
    pub bytes: Vec<u8>,
    limits: OutputLimits,
}

impl XmlBytes {
    pub(super) fn new(capacity: usize, limits: &OutputLimits) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity.min(limits.max_bytes.unwrap_or(capacity))),
            limits: limits.clone(),
        }
    }

    pub(super) fn insert(&mut self, at: usize, value: &[u8]) -> Result<()> {
        self.check(value.len())?;
        self.bytes.splice(at..at, value.iter().copied());
        Ok(())
    }

    fn check(&self, additional: usize) -> Result<()> {
        self.limits
            .check_bytes(self.bytes.len().saturating_add(additional))
    }
}

impl Write for XmlBytes {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.check(buf.len()).map_err(io::Error::other)?;
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn to_err(error: io::Error) -> Error {
    error.downcast::<Error>().unwrap_or_else(Error::Io)
}
