//! UTF-8 output bounded by both the allocation ceiling and the next work poll.

use super::limits::{OutputFailure, OutputLimits};
use crate::{RequestControl, Result};

pub(super) const POLL_BYTES: usize = 4096;

pub(super) struct EmissionControl {
    active: Option<RequestControl>,
    limits: OutputLimits,
}

impl EmissionControl {
    pub(super) fn new(limits: OutputLimits) -> Self {
        Self {
            active: crate::error::active_request_control(),
            limits,
        }
    }

    fn polling(&self) -> bool {
        self.active.is_some() || self.limits.has_cancellation()
    }

    pub(super) fn initial_boundary(&self) -> usize {
        if self.polling() {
            POLL_BYTES
        } else {
            usize::MAX
        }
    }

    pub(super) fn poll(&self) -> Result<()> {
        self.limits.check_cancelled()?;
        self.active
            .as_ref()
            .map_or(Ok(()), |control| control.checkpoint(1))
    }
}

pub(crate) struct OutputBuffer {
    text: String,
    /// Bytes up to this offset fit in the allocation and have been authorized.
    writable_end: usize,
    max_bytes: usize,
    poll_at: usize,
    control: EmissionControl,
    failure: Option<OutputFailure>,
    // OMML can collect diagnostics without retaining the generated document.
    discarded: Option<usize>,
}

impl OutputBuffer {
    pub(crate) fn new(capacity: usize, limits: OutputLimits) -> Self {
        let max_bytes = limits.max_bytes.unwrap_or(usize::MAX);
        let control = EmissionControl::new(limits);
        let poll_at = control.initial_boundary();
        let failure = if poll_at == usize::MAX {
            None
        } else {
            control.poll().err().map(OutputFailure::from_error)
        };
        let capacity = if failure.is_some() {
            0
        } else {
            capacity.min(max_bytes)
        };
        Self {
            text: String::with_capacity(capacity),
            writable_end: capacity.min(poll_at),
            max_bytes,
            poll_at,
            control,
            failure,
            discarded: None,
        }
    }

    pub(crate) fn counting(limits: &OutputLimits) -> Self {
        let mut out = Self::new(0, limits.with_byte_ceiling(None));
        out.discarded = Some(0);
        out
    }

    fn poll(&mut self) -> bool {
        if let Err(error) = self.control.poll() {
            self.fail(OutputFailure::from_error(error));
            return false;
        }
        true
    }

    fn fail(&mut self, failure: OutputFailure) {
        self.failure = Some(failure);
        self.writable_end = 0;
    }

    #[inline]
    pub(crate) fn stopped(&self) -> bool {
        self.failure.is_some()
    }

    #[inline]
    pub(crate) fn push_str(&mut self, value: &str) {
        // Both lengths are bounded by isize::MAX.
        if self.text.len() + value.len() <= self.writable_end {
            self.text.push_str(value);
        } else {
            self.write_slow(value, None);
        }
    }

    /// Append what `write` writes, in place where `max` more bytes fit the
    /// allocation and the authorized output, else through a temporary
    /// string.
    #[inline]
    pub(crate) fn push_with<R>(&mut self, max: usize, write: impl FnOnce(&mut String) -> R) -> R {
        let start = self.text.len();
        if start + max > self.writable_end || self.stopped() {
            let mut text = String::new();
            let result = write(&mut text);
            self.push_str(&text);
            return result;
        }
        let result = write(&mut self.text);
        if self.text.len() > self.writable_end {
            // Longer than promised: charge it as any other write.
            let tail = self.text.split_off(start);
            self.write_slow(&tail, None);
        }
        result
    }

    #[inline]
    pub(crate) fn push(&mut self, value: char) {
        if self.text.len() + value.len_utf8() <= self.writable_end {
            self.text.push(value);
        } else {
            self.write_slow(value.encode_utf8(&mut [0; 4]), None);
        }
    }

    // All growth, charging and errors are off the small-fragment path.
    #[cold]
    fn write_slow(&mut self, mut value: &str, mut at: Option<usize>) {
        if self.stopped() {
            return;
        }
        let len = self.logical_len();
        if value.len() > self.max_bytes - len {
            self.fail(OutputFailure::Bytes(self.max_bytes));
            return;
        }
        while !value.is_empty() {
            let len = self.logical_len();
            let mut n = value.len().min(self.poll_at - len);
            while !value.is_char_boundary(n) {
                n -= 1;
            }
            if n == 0 {
                if !self.poll() {
                    return;
                }
                self.poll_at = len.saturating_add(POLL_BYTES);
                continue;
            }
            if let Some(discarded) = &mut self.discarded {
                *discarded += n;
            } else {
                if len + n > self.text.capacity() {
                    let capacity = (len + n).max(self.text.capacity().saturating_mul(2)).max(8);
                    self.text.reserve_exact(capacity.min(self.max_bytes) - len);
                }
                let fragment = &value[..n];
                if let Some(pos) = &mut at {
                    self.text.insert_str(*pos, fragment);
                    *pos += n;
                } else {
                    self.text.push_str(fragment);
                }
                self.writable_end = self.text.capacity().min(self.max_bytes).min(self.poll_at);
            }
            value = &value[n..];
        }
    }

    pub(crate) fn fits(&mut self, additional: usize) -> bool {
        if self.stopped() {
            return false;
        }
        if additional > self.max_bytes - self.text.len() {
            self.fail(OutputFailure::Bytes(self.max_bytes));
            return false;
        }
        true
    }

    pub(crate) fn split_off(&mut self, at: usize) -> String {
        let tail = self.text.split_off(at);
        self.revoke_bytes(tail.len());
        tail
    }

    pub(crate) fn insert_str(&mut self, at: usize, value: &str) {
        if self.text.len() + value.len() <= self.writable_end && !self.stopped() {
            self.text.insert_str(at, value);
        } else {
            self.write_slow(value, Some(at));
        }
    }

    pub(crate) fn logical_len(&self) -> usize {
        self.discarded.unwrap_or(self.text.len())
    }

    pub(crate) fn truncate(&mut self, len: usize) {
        let removed = self.logical_len().saturating_sub(len);
        self.revoke_bytes(removed);
        if let Some(discarded) = &mut self.discarded {
            *discarded -= removed;
        } else {
            self.text.truncate(len);
        }
    }

    pub(crate) fn replace_range(&mut self, range: std::ops::Range<usize>, value: &str) {
        if self.stopped() {
            return;
        }
        let removed = range.len();
        let at = range.start;
        self.text.replace_range(range, "");
        self.revoke_bytes(removed);
        self.insert_str(at, value);
    }

    fn revoke_bytes(&mut self, removed: usize) {
        // Rewriting previously emitted bytes still costs work.
        if self.poll_at != usize::MAX {
            self.poll_at -= removed;
            self.writable_end = self.writable_end.min(self.poll_at);
        }
    }

    pub(crate) fn finish(mut self) -> Result<String> {
        if !self.stopped() && self.poll_at != usize::MAX {
            self.poll();
        }
        match self.failure {
            Some(failure) => Err(failure.into_error()),
            None => Ok(self.text),
        }
    }

    /// [`Self::finish`], with the limits this output was written under, for
    /// another write.
    pub(crate) fn finish_keeping_limits(mut self) -> (Result<String>, OutputLimits) {
        if !self.stopped() && self.poll_at != usize::MAX {
            self.poll();
        }
        let text = match self.failure {
            Some(failure) => Err(failure.into_error()),
            None => Ok(self.text),
        };
        (text, self.control.limits)
    }
}

impl std::ops::Deref for OutputBuffer {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_large_fragment_polls_on_utf8_boundaries() {
        let control = RequestControl::with_max_work(2);
        let text = "界".repeat(POLL_BYTES);
        let result = control.scope(|| {
            let mut buffer = OutputBuffer::new(text.len(), OutputLimits::unlimited());
            buffer.push_str(&text);
            // The first two windows hold 1365 complete three-byte characters each.
            assert_eq!(buffer.len(), 2 * (POLL_BYTES / 3 * 3));
            buffer.finish()
        });
        assert!(matches!(
            result,
            Err(crate::Error::LimitExceeded {
                kind: crate::LimitKind::Work,
                limit: 2
            })
        ));
    }
}
