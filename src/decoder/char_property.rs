use std::{
    fmt,
    fs::File,
    path::{Path, PathBuf},
    str,
};

use memmap2::{Mmap, MmapOptions};
use thiserror::Error;
use zerocopy::FromBytes;
use zerocopy::byteorder::little_endian::U32;

pub const CHAR_PROPERTY_FILE_NAME: &str = "char.bin";
pub const CHAR_INFO_TABLE_LEN: usize = 0xffff;
const CATEGORY_NAME_SLOT_LEN: usize = 32;

/// Errors raised while parsing or querying `char.bin`.
#[derive(Debug, Error)]
pub enum CharPropertyParseError {
    #[error("failed to open {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("char.bin is too small to contain the category count")]
    FileTooSmall,
    #[error("invalid char.bin size: expected {expected} bytes, got {actual}")]
    InvalidFileSize { expected: usize, actual: usize },
    #[error("failed to borrow the char.bin info table as 32-bit little-endian words")]
    InvalidInfoLayout,
    #[error("category index {index} is out of bounds for {category_count} categories")]
    InvalidCategoryIndex { index: usize, category_count: usize },
    #[error("invalid UTF-8 in category name slot {index}: {source}")]
    InvalidCategoryNameUtf8 {
        index: usize,
        #[source]
        source: str::Utf8Error,
    },
    #[error("codepoint {codepoint:#06x} is out of range for the char.bin map")]
    CodepointOutOfRange { codepoint: u32 },
}

/// Decoded 32-bit `CharInfo` entry from MeCab `char.bin`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodedCharInfo {
    raw: u32,
    type_bits: u32,
    default_type: u8,
    length: u8,
    group: bool,
    invoke: bool,
}

impl DecodedCharInfo {
    pub fn decode(raw: u32) -> Self {
        Self {
            raw,
            type_bits: raw & ((1 << 18) - 1),
            default_type: ((raw >> 18) & 0xff) as u8,
            length: ((raw >> 26) & 0x0f) as u8,
            group: ((raw >> 30) & 0x01) != 0,
            invoke: ((raw >> 31) & 0x01) != 0,
        }
    }

    pub fn raw(&self) -> u32 {
        self.raw
    }

    pub fn type_bits(&self) -> u32 {
        self.type_bits
    }

    pub fn default_type(&self) -> u8 {
        self.default_type
    }

    pub fn length(&self) -> u8 {
        self.length
    }

    pub fn group(&self) -> bool {
        self.group
    }

    pub fn invoke(&self) -> bool {
        self.invoke
    }

    pub fn is_kind_of(&self, other: Self) -> bool {
        (self.type_bits & other.type_bits) != 0
    }
}

/// Result of decoding the first UTF-8 code unit sequence against `char.bin`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharPropertyLookup {
    codepoint: u16,
    byte_len: usize,
    info: DecodedCharInfo,
}

impl CharPropertyLookup {
    pub fn codepoint(&self) -> u16 {
        self.codepoint
    }

    pub fn byte_len(&self) -> usize {
        self.byte_len
    }

    pub fn info(&self) -> DecodedCharInfo {
        self.info
    }
}

/// Result of scanning forward until the input leaves a given char-category family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharTypeBoundary {
    byte_offset: usize,
    char_count: usize,
    next: Option<CharPropertyLookup>,
}

impl CharTypeBoundary {
    pub fn byte_offset(&self) -> usize {
        self.byte_offset
    }

    pub fn char_count(&self) -> usize {
        self.char_count
    }

    pub fn next(&self) -> Option<CharPropertyLookup> {
        self.next
    }
}

/// Memory-mapped `char.bin` file.
pub struct CharPropertyFile {
    mmap: Mmap,
}

impl CharPropertyFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CharPropertyParseError> {
        let path_ref = path.as_ref();
        let file = File::open(path_ref).map_err(|source| CharPropertyParseError::Io {
            path: path_ref.to_path_buf(),
            source,
        })?;
        // SAFETY: The mapping is read-only and the file descriptor outlives the map creation.
        let mmap = unsafe { MmapOptions::new().map(&file) }.map_err(|source| {
            CharPropertyParseError::Io {
                path: path_ref.to_path_buf(),
                source,
            }
        })?;
        Ok(Self { mmap })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.mmap
    }

    pub fn parse(&self) -> Result<CharPropertyView<'_>, CharPropertyParseError> {
        CharPropertyView::parse(&self.mmap)
    }
}

impl fmt::Debug for CharPropertyFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CharPropertyFile")
            .field("len", &self.mmap.len())
            .finish()
    }
}

/// Borrowed view over a parsed `char.bin` file.
#[derive(Clone, Debug)]
pub struct CharPropertyView<'a> {
    category_count: usize,
    category_bytes: &'a [u8],
    info_words: &'a [U32],
}

impl<'a> CharPropertyView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, CharPropertyParseError> {
        if bytes.len() < std::mem::size_of::<U32>() {
            return Err(CharPropertyParseError::FileTooSmall);
        }

        let category_count = U32::ref_from_prefix(bytes)
            .ok_or(CharPropertyParseError::FileTooSmall)?
            .get() as usize;
        let category_bytes_len = category_count * CATEGORY_NAME_SLOT_LEN;
        let info_bytes_len = CHAR_INFO_TABLE_LEN * std::mem::size_of::<U32>();
        let expected = std::mem::size_of::<U32>() + category_bytes_len + info_bytes_len;
        if bytes.len() != expected {
            return Err(CharPropertyParseError::InvalidFileSize {
                expected,
                actual: bytes.len(),
            });
        }

        let category_start = std::mem::size_of::<U32>();
        let info_start = category_start + category_bytes_len;
        let category_bytes = &bytes[category_start..info_start];
        let info_words = U32::slice_from(&bytes[info_start..])
            .ok_or(CharPropertyParseError::InvalidInfoLayout)?;

        Ok(Self {
            category_count,
            category_bytes,
            info_words,
        })
    }

    pub fn category_count(&self) -> usize {
        self.category_count
    }

    pub fn category_name(&self, index: usize) -> Result<&'a str, CharPropertyParseError> {
        if index >= self.category_count {
            return Err(CharPropertyParseError::InvalidCategoryIndex {
                index,
                category_count: self.category_count,
            });
        }

        let start = index * CATEGORY_NAME_SLOT_LEN;
        let slot = &self.category_bytes[start..start + CATEGORY_NAME_SLOT_LEN];
        let end = slot
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(slot.len());
        str::from_utf8(&slot[..end])
            .map_err(|source| CharPropertyParseError::InvalidCategoryNameUtf8 { index, source })
    }

    pub fn char_info_for_codepoint(
        &self,
        codepoint: u32,
    ) -> Result<DecodedCharInfo, CharPropertyParseError> {
        let index = usize::try_from(codepoint)
            .map_err(|_| CharPropertyParseError::CodepointOutOfRange { codepoint })?;
        let raw = self
            .info_words
            .get(index)
            .ok_or(CharPropertyParseError::CodepointOutOfRange { codepoint })?
            .get();
        Ok(DecodedCharInfo::decode(raw))
    }

    pub fn char_info_for_utf8_prefix(
        &self,
        input: &str,
    ) -> Result<Option<CharPropertyLookup>, CharPropertyParseError> {
        let bytes = input.as_bytes();
        if bytes.is_empty() {
            return Ok(None);
        }

        let (codepoint, byte_len) = utf8_to_mecab_ucs2(bytes);
        let info = self.char_info_for_codepoint(codepoint as u32)?;
        Ok(Some(CharPropertyLookup {
            codepoint,
            byte_len,
            info,
        }))
    }

    pub fn seek_to_other_type(
        &self,
        input: &str,
        kind: DecodedCharInfo,
    ) -> Result<CharTypeBoundary, CharPropertyParseError> {
        let mut byte_offset = 0;
        let mut char_count = 0;
        let mut current_kind = kind;

        while byte_offset < input.len() {
            let lookup = self
                .char_info_for_utf8_prefix(&input[byte_offset..])?
                .expect("non-empty suffix should decode to a char property lookup");
            if !current_kind.is_kind_of(lookup.info()) {
                return Ok(CharTypeBoundary {
                    byte_offset,
                    char_count,
                    next: Some(lookup),
                });
            }

            byte_offset += lookup.byte_len();
            char_count += 1;
            current_kind = lookup.info();
        }

        Ok(CharTypeBoundary {
            byte_offset,
            char_count,
            next: None,
        })
    }
}

fn utf8_to_mecab_ucs2(bytes: &[u8]) -> (u16, usize) {
    let first = bytes[0];
    if first < 0x80 {
        return (first as u16, 1);
    }

    if bytes.len() >= 2 && (first & 0xe0) == 0xc0 {
        let codepoint = (((first & 0x1f) as u16) << 6) | ((bytes[1] & 0x3f) as u16);
        return (codepoint, 2);
    }

    if bytes.len() >= 3 && (first & 0xf0) == 0xe0 {
        let codepoint = (((first & 0x0f) as u16) << 12)
            | (((bytes[1] & 0x3f) as u16) << 6)
            | ((bytes[2] & 0x3f) as u16);
        return (codepoint, 3);
    }

    if bytes.len() >= 4 && (first & 0xf8) == 0xf0 {
        return (0, 4);
    }
    if bytes.len() >= 5 && (first & 0xfc) == 0xf8 {
        return (0, 5);
    }
    if bytes.len() >= 6 && (first & 0xfe) == 0xfc {
        return (0, 6);
    }

    (0, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_checked_in_char_property_when_available() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512")
            .join(CHAR_PROPERTY_FILE_NAME);
        if !path.exists() {
            return;
        }

        let file = CharPropertyFile::open(&path).expect("char.bin should open");
        let view = file.parse().expect("char.bin should parse");

        assert_eq!(view.category_count(), 11);
        assert_eq!(view.category_name(0).expect("DEFAULT"), "DEFAULT");
        assert_eq!(view.category_name(1).expect("SPACE"), "SPACE");
        assert_eq!(view.category_name(4).expect("NUMERIC"), "NUMERIC");

        let zero_lookup = view
            .char_info_for_utf8_prefix("0")
            .expect("lookup for '0' should parse")
            .expect("lookup for '0' should exist");
        assert_eq!(zero_lookup.byte_len(), 1);
        assert_eq!(zero_lookup.info().default_type(), 4);
        assert!(zero_lookup.info().group());
        assert!(zero_lookup.info().invoke());

        let space_lookup = view
            .char_info_for_utf8_prefix(" ")
            .expect("lookup for space should parse")
            .expect("lookup for space should exist");
        assert_eq!(space_lookup.info().default_type(), 1);

        let boundary = view
            .seek_to_other_type("  あ", space_lookup.info())
            .expect("space scan should succeed");
        assert_eq!(boundary.byte_offset(), 2);
        assert_eq!(boundary.char_count(), 2);
        assert_eq!(
            boundary
                .next()
                .expect("scan should stop at hiragana")
                .info()
                .default_type(),
            6
        );
    }
}
