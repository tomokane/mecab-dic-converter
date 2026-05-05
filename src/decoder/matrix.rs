use std::{
    fmt,
    fs::File,
    path::{Path, PathBuf},
};

use memmap2::{Mmap, MmapOptions};
use thiserror::Error;
use zerocopy::byteorder::little_endian::{I16, U16};
use zerocopy::{AsBytes, FromBytes, FromZeroes, Unaligned};

pub const MATRIX_FILE_NAME: &str = "matrix.bin";
pub const MATRIX_HEADER_SIZE: usize = std::mem::size_of::<RawMatrixHeader>();

const _: [(); 4] = [(); MATRIX_HEADER_SIZE];

/// Errors produced while parsing MeCab `matrix.bin` files.
#[derive(Debug, Error)]
pub enum MatrixParseError {
    #[error("failed to open {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("matrix.bin is too small: expected at least {minimum} bytes, got {actual}")]
    FileTooSmall { minimum: usize, actual: usize },
    #[error("matrix.bin length must be even to contain i16 costs, got {actual} bytes")]
    InvalidByteLength { actual: usize },
    #[error("failed to borrow the fixed matrix header from the file prefix")]
    InvalidHeaderLayout,
    #[error("failed to borrow the matrix body as little-endian i16 costs")]
    InvalidCostLayout,
    #[error(
        "invalid matrix.bin size for right_context_size={right_context_size}, left_context_size={left_context_size}: expected {expected} bytes, got {actual}"
    )]
    InvalidMatrixSize {
        right_context_size: usize,
        left_context_size: usize,
        expected: usize,
        actual: usize,
    },
    #[error(
        "matrix index out of range: right_context_id={right_context_id}, left_context_id={left_context_id}, right_context_size={right_context_size}, left_context_size={left_context_size}"
    )]
    IndexOutOfRange {
        right_context_id: usize,
        left_context_id: usize,
        right_context_size: usize,
        left_context_size: usize,
    },
}

/// Fixed 4-byte header at the start of `matrix.bin`.
#[derive(AsBytes, Clone, Copy, Debug, Eq, FromBytes, FromZeroes, PartialEq, Unaligned)]
#[repr(C)]
pub struct RawMatrixHeader {
    right_context_size: U16,
    left_context_size: U16,
}

impl RawMatrixHeader {
    pub fn right_context_size(&self) -> u16 {
        self.right_context_size.get()
    }

    pub fn left_context_size(&self) -> u16 {
        self.left_context_size.get()
    }
}

/// Memory-mapped `matrix.bin` file.
pub struct MatrixFile {
    mmap: Mmap,
}

impl MatrixFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, MatrixParseError> {
        let path_ref = path.as_ref();
        let file = File::open(path_ref).map_err(|source| MatrixParseError::Io {
            path: path_ref.to_path_buf(),
            source,
        })?;
        // SAFETY: The mapping is read-only and the file descriptor outlives the map creation.
        let mmap =
            unsafe { MmapOptions::new().map(&file) }.map_err(|source| MatrixParseError::Io {
                path: path_ref.to_path_buf(),
                source,
            })?;

        Ok(Self { mmap })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.mmap
    }

    pub fn parse(&self) -> Result<MatrixView<'_>, MatrixParseError> {
        MatrixView::parse(&self.mmap)
    }
}

impl fmt::Debug for MatrixFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MatrixFile")
            .field("len", &self.mmap.len())
            .finish()
    }
}

/// Borrowed view of a parsed `matrix.bin` file.
#[derive(Clone, Debug)]
pub struct MatrixView<'a> {
    header: &'a RawMatrixHeader,
    costs: &'a [I16],
}

impl<'a> MatrixView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, MatrixParseError> {
        if bytes.len() < MATRIX_HEADER_SIZE {
            return Err(MatrixParseError::FileTooSmall {
                minimum: MATRIX_HEADER_SIZE,
                actual: bytes.len(),
            });
        }
        if !bytes.len().is_multiple_of(std::mem::size_of::<i16>()) {
            return Err(MatrixParseError::InvalidByteLength {
                actual: bytes.len(),
            });
        }

        let header =
            RawMatrixHeader::ref_from_prefix(bytes).ok_or(MatrixParseError::InvalidHeaderLayout)?;
        let right_context_size = usize::from(header.right_context_size());
        let left_context_size = usize::from(header.left_context_size());
        let expected = MATRIX_HEADER_SIZE + (right_context_size * left_context_size * 2);
        if expected != bytes.len() {
            return Err(MatrixParseError::InvalidMatrixSize {
                right_context_size,
                left_context_size,
                expected,
                actual: bytes.len(),
            });
        }

        let costs = I16::slice_from(&bytes[MATRIX_HEADER_SIZE..])
            .ok_or(MatrixParseError::InvalidCostLayout)?;

        Ok(Self { header, costs })
    }

    pub fn header(&self) -> &'a RawMatrixHeader {
        self.header
    }

    pub fn right_context_size(&self) -> usize {
        usize::from(self.header.right_context_size())
    }

    pub fn left_context_size(&self) -> usize {
        usize::from(self.header.left_context_size())
    }

    pub fn len(&self) -> usize {
        self.costs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.costs.is_empty()
    }

    pub fn costs(&self) -> &'a [I16] {
        self.costs
    }

    pub fn transition_cost(
        &self,
        right_context_id: usize,
        left_context_id: usize,
    ) -> Result<i16, MatrixParseError> {
        if right_context_id >= self.right_context_size()
            || left_context_id >= self.left_context_size()
        {
            return Err(MatrixParseError::IndexOutOfRange {
                right_context_id,
                left_context_id,
                right_context_size: self.right_context_size(),
                left_context_size: self.left_context_size(),
            });
        }

        Ok(self.costs[right_context_id + (self.right_context_size() * left_context_id)].get())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_matrix_bytes(
        right_context_size: u16,
        left_context_size: u16,
        costs: &[i16],
    ) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(MATRIX_HEADER_SIZE + (costs.len() * 2));
        bytes.extend_from_slice(&right_context_size.to_le_bytes());
        bytes.extend_from_slice(&left_context_size.to_le_bytes());
        for cost in costs {
            bytes.extend_from_slice(&cost.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn parses_handcrafted_matrix_layout() {
        let bytes = build_matrix_bytes(3, 2, &[1, 2, 3, 4, 5, 6]);
        let view = MatrixView::parse(&bytes).expect("matrix should parse");

        assert_eq!(view.right_context_size(), 3);
        assert_eq!(view.left_context_size(), 2);
        assert_eq!(view.len(), 6);
        assert_eq!(view.transition_cost(0, 0).expect("cost should exist"), 1);
        assert_eq!(view.transition_cost(2, 0).expect("cost should exist"), 3);
        assert_eq!(view.transition_cost(1, 1).expect("cost should exist"), 5);
    }

    #[test]
    fn rejects_matrix_with_mismatched_body_size() {
        let bytes = build_matrix_bytes(3, 2, &[1, 2, 3]);
        let error = MatrixView::parse(&bytes).expect_err("short matrix must fail");

        assert!(matches!(
            error,
            MatrixParseError::InvalidMatrixSize {
                right_context_size: 3,
                left_context_size: 2,
                ..
            }
        ));
    }

    #[test]
    fn parses_checked_in_matrix_when_available() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512")
            .join(MATRIX_FILE_NAME);
        if !path.exists() {
            return;
        }

        let file = MatrixFile::open(&path).expect("matrix.bin should open");
        let view = file.parse().expect("matrix.bin should parse");

        assert_eq!(view.right_context_size(), 39_687);
        assert_eq!(view.left_context_size(), 35_597);
        assert_eq!(view.len(), 39_687 * 35_597);
    }
}
