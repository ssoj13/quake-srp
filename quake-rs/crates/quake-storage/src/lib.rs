#![no_std]
#![forbid(unsafe_code)]
//! Bounded random access for flash, memory and block devices. No heap required.

use core::fmt::Debug;

#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    Bounds,
    Device,
}

/// The byte length must remain stable for the lifetime of an open pack.
/// An implementation must fill all of `out` or return an error.
pub trait ReadAt: Debug + Sync + Send {
    fn byte_len(&self) -> u64;
    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), ReadError>;

    fn check_range(&self, offset: u64, len: usize) -> Result<(), ReadError> {
        if offset.checked_add(len as u64).is_some_and(|end| end <= self.byte_len()) {
            Ok(())
        } else {
            Err(ReadError::Bounds)
        }
    }
}

impl ReadAt for &[u8] {
    fn byte_len(&self) -> u64 {
        self.len() as u64
    }
    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), ReadError> {
        self.check_range(offset, out.len())?;
        out.copy_from_slice(&self[offset as usize..][..out.len()]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_ends_exactly_at_the_boundary() {
        let source = &b"PACK"[..];
        let mut buf = [0; 2];
        source.read_at(2, &mut buf).unwrap();
        assert_eq!(&buf, b"CK");
        assert_eq!(source.read_at(4, &mut []), Ok(()));
        assert_eq!(source.read_at(5, &mut []), Err(ReadError::Bounds));
    }

    #[test]
    fn overrun_and_overflow_leave_the_destination_untouched() {
        let source = &b"PACK"[..];
        let mut buf = [0x55; 2];
        for offset in [3, u64::MAX, u64::from(u32::MAX) + 1] {
            assert_eq!(source.read_at(offset, &mut buf), Err(ReadError::Bounds));
            assert_eq!(buf, [0x55; 2]);
        }
    }
}
